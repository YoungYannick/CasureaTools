use crate::{
    AppWindow, Timestamp, TimestampAction, Tools, services::config::LogLevel, tools::Jobs,
};
use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use slint::ComponentHandle;
use std::cell::Cell;

const DATE_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f";

fn parse_offset(text: &str) -> Result<FixedOffset, &'static str> {
    let [sign @ (b'+' | b'-'), h, hh, b':', m, mm] = *text.as_bytes() else {
        return Err("timestamp.invalid_offset");
    };
    if ![h, hh, m, mm].iter().all(u8::is_ascii_digit) || m >= b'6' {
        return Err("timestamp.invalid_offset");
    }
    let hours = i32::from((h - b'0') * 10 + hh - b'0');
    let minutes = i32::from((m - b'0') * 10 + mm - b'0');
    let direction = if sign == b'-' { -1 } else { 1 };
    FixedOffset::east_opt(direction * (hours * 3600 + minutes * 60))
        .ok_or("timestamp.invalid_offset")
}

fn parse_stamp(text: &str, millis: bool) -> Result<DateTime<Utc>, &'static str> {
    let number = text
        .trim()
        .parse::<i64>()
        .map_err(|_| "timestamp.invalid_stamp")?;
    if millis {
        DateTime::from_timestamp_millis(number)
    } else {
        DateTime::from_timestamp_secs(number)
    }
    .ok_or("timestamp.invalid_stamp")
}

fn parse_date(text: &str, zone: i32, custom: FixedOffset) -> Result<DateTime<Utc>, &'static str> {
    let text = text.trim();
    let date = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
        .map_err(|_| "timestamp.invalid_date")?;
    if text
        .split_once('.')
        .is_some_and(|(_, digits)| digits.len() > 3)
        || date.nanosecond() >= 1_000_000_000
    {
        return Err("timestamp.invalid_date");
    }
    match zone {
        0 => Local
            .from_local_datetime(&date)
            .single()
            .map(|t| t.to_utc())
            .ok_or("timestamp.invalid_local"),
        1 => Ok(date.and_utc()),
        _ => custom
            .from_local_datetime(&date)
            .single()
            .map(|t| t.to_utc())
            .ok_or("timestamp.invalid_date"),
    }
}

#[derive(Clone, Copy)]
enum Source {
    Stamp,
    Date,
    Instant(DateTime<Utc>),
    Empty,
}

fn render(ui: &Timestamp<'_>, source: Source) -> Result<Source, &'static str> {
    let zone = ui.get_zone();
    let millis = ui.get_millis();
    let custom = parse_offset(&ui.get_offset());
    if zone == 2 {
        custom?;
    }
    let instant = match source {
        Source::Stamp if !ui.get_stamp().is_empty() => parse_stamp(&ui.get_stamp(), millis)?,
        Source::Date if !ui.get_date().is_empty() => {
            parse_date(&ui.get_date(), zone, custom.unwrap_or_else(|_| Utc.fix()))?
        }
        Source::Instant(value) => value,
        _ => return Ok(Source::Empty),
    };
    let seconds = instant.timestamp().to_string();
    let milliseconds = instant.timestamp_millis().to_string();
    let local = instant.with_timezone(&Local);
    let local_text = local.format(DATE_FORMAT).to_string();
    let utc_text = instant.format(DATE_FORMAT).to_string();
    let custom_text = custom
        .map(|o| instant.with_timezone(&o).format(DATE_FORMAT).to_string())
        .unwrap_or_default();
    if !matches!(source, Source::Stamp) {
        ui.set_stamp(
            if millis { &milliseconds } else { &seconds }
                .as_str()
                .into(),
        );
    }
    if !matches!(source, Source::Date) {
        ui.set_date(
            match zone {
                0 => &local_text,
                1 => &utc_text,
                _ => &custom_text,
            }
            .as_str()
            .into(),
        );
    }
    ui.set_local_offset(local.offset().to_string().into());
    ui.set_seconds(seconds.into());
    ui.set_milliseconds(milliseconds.into());
    ui.set_local_date(local_text.into());
    ui.set_utc_date(utc_text.into());
    ui.set_custom_date(custom_text.into());
    Ok(Source::Instant(instant))
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Timestamp>();
    let weak = app.as_weak();
    // 保存完整时刻，避免切回秒或临时输入不完整时差时丢失毫秒
    let last = Cell::new(Source::Empty);
    let logger = jobs.clone();
    ui.on_update(move |action| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Timestamp>();
        let source = match action {
            TimestampAction::Stamp => Source::Stamp,
            TimestampAction::Date => Source::Date,
            TimestampAction::Options => last.get(),
            TimestampAction::Now => Source::Instant(Utc::now()),
            TimestampAction::Clear => Source::Empty,
        };
        let result = if action == TimestampAction::Clear {
            Ok(Source::Empty)
        } else {
            render(&ui, source)
        };
        logger.log(
            if action == TimestampAction::Now {
                LogLevel::Info
            } else {
                LogLevel::Debug
            },
            "timestamp.updated",
            &[
                (
                    "action",
                    match action {
                        TimestampAction::Stamp => "stamp",
                        TimestampAction::Date => "date",
                        TimestampAction::Options => "options",
                        TimestampAction::Now => "now",
                        TimestampAction::Clear => "clear",
                    },
                ),
                (
                    "status",
                    match result {
                        Ok(Source::Empty) => "empty",
                        Ok(_) => "completed",
                        Err(_) => "invalid",
                    },
                ),
                ("reason", result.err().unwrap_or_default()),
            ],
        );
        last.set(result.unwrap_or(source));
        ui.set_issue(result.err().unwrap_or_default().into());
        if !matches!(result, Ok(Source::Instant(_))) {
            if !matches!(source, Source::Stamp) {
                ui.set_stamp("".into());
            }
            if !matches!(source, Source::Date) {
                ui.set_date("".into());
            }
            ui.set_seconds("".into());
            ui.set_milliseconds("".into());
            ui.set_local_date("".into());
            ui.set_utc_date("".into());
            ui.set_custom_date("".into());
        }
    });
    ui.set_offset(Local::now().offset().to_string().into());
    ui.invoke_update(TimestampAction::Now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_millis_use_floor_seconds_and_survive_offset_changes() {
        let instant = parse_stamp("-1", true).unwrap();
        assert_eq!(instant.timestamp(), -1);
        assert_eq!(parse_stamp("-1", false).unwrap().timestamp_millis(), -1000);
        for zone in ["+00:00", "+05:30", "-03:45"] {
            let custom = parse_offset(zone).unwrap();
            let date = instant
                .with_timezone(&custom)
                .format(DATE_FORMAT)
                .to_string();
            assert_eq!(parse_date(&date, 2, custom), Ok(instant));
        }
        assert_eq!(
            instant.format(DATE_FORMAT).to_string(),
            "1969-12-31 23:59:59.999"
        );
    }

    #[test]
    fn invalid_inputs_are_never_normalized_into_other_instants() {
        for offset in ["+24:00", "+00:60", "-1:00", "--1:20", "12:00"] {
            assert!(parse_offset(offset).is_err());
        }
        for date in [
            "2026-02-29 00:00:00",
            "2024-01-01 23:59:60",
            "2024-01-01 00:00:00.0001",
        ] {
            assert!(parse_date(date, 1, Utc.fix()).is_err());
        }
        for millis in [true, false] {
            assert!(parse_stamp(&i64::MAX.to_string(), millis).is_err());
        }
    }
}
