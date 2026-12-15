use crate::{
    AppWindow, Radix, Tools,
    tools::{Issue, Jobs, model},
};
use num_bigint::BigInt;
use slint::{ComponentHandle, SharedString};

const MAX_DIGITS: usize = 16_384;
const BASES: std::ops::RangeInclusive<u32> = 2..=36;

#[derive(Debug, PartialEq)]
enum InputError {
    TooLong,
    MissingDigits,
    InvalidDigit(usize),
    InvalidBase,
}

impl InputError {
    fn issue(self, radix: u32) -> Issue {
        match self {
            Self::TooLong => Issue::new("radix.limit").with("max", MAX_DIGITS),
            Self::MissingDigits => Issue::new("radix.missing"),
            Self::InvalidDigit(position) => Issue::new("radix.digit")
                .with("position", position)
                .with("base", radix),
            Self::InvalidBase => Issue::new("radix.base"),
        }
    }
}

fn convert(input: &str, from: u32, custom: u32, upper: bool) -> Result<[String; 5], InputError> {
    if !BASES.contains(&from) || !BASES.contains(&custom) {
        return Err(InputError::InvalidBase);
    }
    let digits = input.strip_prefix(['+', '-']).unwrap_or(input);
    if digits.is_empty() {
        return Err(InputError::MissingDigits);
    }
    if digits.len() > MAX_DIGITS {
        return Err(InputError::TooLong);
    }
    // BigInt 接受分隔下划线，这里只接受所选进制中的数字和字母
    if let Some(index) = digits.chars().position(|ch| !ch.is_digit(from)) {
        return Err(InputError::InvalidDigit(
            input.len() - digits.len() + index + 1,
        ));
    }
    let number = BigInt::parse_bytes(input.as_bytes(), from).ok_or(InputError::MissingDigits)?;
    Ok([2, 8, 10, 16, custom].map(|base| {
        let mut text = number.to_str_radix(base);
        if upper {
            text.make_ascii_uppercase();
        }
        text
    }))
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Radix>();
    ui.set_bases(model(
        BASES.map(|n| SharedString::from(n.to_string())).collect(),
    ));
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_convert(move || {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Radix>();
        jobs.cancel("radix");
        let input = ui.get_input();
        let from = ui.get_from_base() as u32;
        let custom = ui.get_to_base() as u32;
        let upper = ui.get_upper();
        if input.is_empty() || input.len() > MAX_DIGITS + 1 {
            ui.set_busy(false);
            ui.set_values(Default::default());
            ui.set_issue(if input.is_empty() {
                SharedString::default()
            } else {
                InputError::TooLong.issue(from).text(&app)
            });
            return;
        }
        let input = input.to_string();
        ui.set_busy(true);
        jobs.run(
            "radix",
            move |token| {
                token.check()?;
                convert(&input, from, custom, upper).map_err(|e| e.issue(from))
            },
            |app, result| {
                let ui = app.global::<Radix>();
                ui.set_busy(false);
                match result {
                    Ok(rows) => {
                        ui.set_issue("".into());
                        ui.set_values(model(rows.into_iter().map(SharedString::from).collect()))
                    }
                    Err(err) => {
                        ui.set_values(Default::default());
                        ui.set_issue(err.text(app));
                    }
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_integers_round_trip_across_all_bases() {
        let number = "-123456789012345678901234567890123456789012345678901234567890";
        for radix in BASES {
            let rows = convert(number, 10, radix, true).unwrap();
            assert_eq!(convert(&rows[4], radix, 2, false).unwrap()[2], number);
        }
        assert_eq!(
            convert("+00Ff", 16, 36, false).unwrap(),
            ["11111111", "377", "255", "ff", "73"]
        );
        assert_eq!(convert("-0", 2, 36, true).unwrap()[2], "0");
    }

    #[test]
    fn misplaced_digits_signs_and_oversized_inputs_are_rejected() {
        for bad in ["-12", "+1_0", "11.0", "00中"] {
            assert_eq!(convert(bad, 2, 10, true), Err(InputError::InvalidDigit(3)));
        }
        assert_eq!(convert("-", 2, 10, true), Err(InputError::MissingDigits));
        assert_eq!(
            convert(&"0".repeat(MAX_DIGITS + 1), 2, 10, true),
            Err(InputError::TooLong)
        );
        assert_eq!(convert("1234", 0, 10, true), Err(InputError::InvalidBase));
    }
}
