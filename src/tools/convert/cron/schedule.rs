use croner::{Cron, parser::CronParser};

pub(super) const MAX_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    Unix,
    WithSeconds,
    Quartz,
    QuartzYear,
}

impl From<i32> for Dialect {
    fn from(index: i32) -> Self {
        match index {
            1 => Self::WithSeconds,
            2 => Self::Quartz,
            3 => Self::QuartzYear,
            _ => Self::Unix,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Weekday,
    Year,
}

use Field::*;
const FIELDS: [Field; 7] = [Second, Minute, Hour, Day, Month, Weekday, Year];

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Second => "cron.second",
            Minute => "cron.minute",
            Hour => "cron.hour",
            Day => "cron.day",
            Month => "cron.month",
            Weekday => "cron.weekday",
            Year => "cron.year",
        }
    }

    pub fn bounds(self, quartz: bool) -> (u16, u16) {
        match self {
            Second | Minute => (0, 59),
            Hour => (0, 23),
            Day => (1, 31),
            Month => (1, 12),
            Weekday => (u16::from(quartz), 7),
            Year => (1970, 2099),
        }
    }

    // 库允许多个方言混写，此处只开放当前字段在所选方言中有效的扩展
    fn allows(self, value: &str, quartz: bool) -> bool {
        if value.is_empty()
            || !value.is_ascii()
            || value.contains(['@', '+'])
            || value.bytes().any(|c| c.is_ascii_whitespace())
            || value.split(',').any(|part| part.starts_with('/'))
        {
            return false;
        }
        if value.contains('?') {
            return quartz && matches!(self, Day | Weekday) && value == "?";
        }
        match self {
            Day if value.contains(['W', 'L']) => {
                quartz
                    && (matches!(value, "LW" | "L")
                        || value
                            .strip_suffix('W')
                            .is_some_and(|s| s.parse::<u8>().is_ok()))
            }
            Weekday => {
                if value.contains(['#', 'L']) && (!quartz || value.contains([',', '-', '/'])) {
                    return false;
                }
                if let Some((_, nth)) = value.split_once('#')
                    && !matches!(nth, "1" | "2" | "3" | "4" | "5")
                {
                    return false;
                }
                let (min, max) = self.bounds(quartz);
                value.split(',').all(|part| {
                    let range = part.split('/').next().unwrap_or_default();
                    range.split('-').all(|item| {
                        let n = item.split(['#', 'L']).next().unwrap_or_default();
                        n.parse::<u16>()
                            .ok()
                            .is_none_or(|n| (min..=max).contains(&n))
                    })
                })
            }
            Year => {
                let (min, max) = self.bounds(quartz);
                value.split(',').all(|part| {
                    part.split('/')
                        .next()
                        .unwrap_or_default()
                        .split('-')
                        .all(|n| n == "*" || n.parse().is_ok_and(|n| (min..=max).contains(&n)))
                })
            }
            _ => true,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Failure {
    Invalid(Field),
    QuestionMark,
    Count,
}

impl Dialect {
    pub fn fields(self) -> &'static [Field] {
        match self {
            Self::Unix => &FIELDS[1..6],
            Self::WithSeconds | Self::Quartz => &FIELDS[..6],
            Self::QuartzYear => &FIELDS,
        }
    }

    pub fn quartz(self) -> bool {
        matches!(self, Self::Quartz | Self::QuartzYear)
    }

    pub fn example(self) -> &'static str {
        match self {
            Self::Unix => "30 9 * * 1-5",
            Self::WithSeconds => "0 30 9 * * 1-5",
            Self::Quartz => "0 30 9 ? * MON-FRI",
            Self::QuartzYear => "0 30 9 ? * MON-FRI *",
        }
    }

    pub fn parse(self, fields: &[String]) -> Result<Cron, Failure> {
        let order = self.fields();
        if order.len() != fields.len() {
            return Err(Failure::Count);
        }
        let quartz = self.quartz();
        let parser = CronParser::builder()
            .alternative_weekdays(quartz)
            .sloppy_ranges(quartz)
            .build();
        let mut normalized = Vec::with_capacity(7);
        for (index, (&field, text)) in order.iter().zip(fields).enumerate() {
            let mut value = text.to_ascii_uppercase();
            if !field.allows(&value, quartz) {
                return Err(Failure::Invalid(field));
            }
            if field == Weekday && value == "L" {
                value = "7".into();
            }
            if field == Year {
                let (min, max) = Year.bounds(true);
                value = value.replace('*', &format!("{min}-{max}"));
            }
            // 逐字段交给同一个解析器校验，错误位置不依赖第三方英文错误信息
            let mut probe = vec!["*"; order.len()];
            probe[index] = &value;
            if parser.parse(&probe.join(" ")).is_err() {
                return Err(Failure::Invalid(field));
            }
            normalized.push(value);
        }
        if quartz {
            if (normalized[3] == "?") == (normalized[5] == "?") {
                return Err(Failure::QuestionMark);
            }
            if self == Self::Quartz {
                let (min, max) = Year.bounds(true);
                normalized.push(format!("{min}-{max}"));
            }
        }
        parser
            .parse(&normalized.join(" "))
            .map_err(|_| Failure::Count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::*;
    use chrono::{TimeZone, Utc};

    fn parse(dialect: Dialect, text: &str) -> Result<Cron, Failure> {
        dialect.parse(
            &text
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn dialect_count_weekday_and_modifiers_are_validated_separately() {
        for style in [Unix, WithSeconds, Quartz, QuartzYear] {
            assert!(parse(style, style.example()).is_ok());
        }
        assert_eq!(parse(Unix, "0 0 * * * *").unwrap_err(), Failure::Count);
        assert!(parse(WithSeconds, "0 0 0 * * 0").is_ok());
        assert!(parse(WithSeconds, "0 0 0 * * 7").is_ok());
        assert!(parse(Quartz, "0 0 0 ? * 7").is_ok());
        assert_eq!(
            parse(Quartz, "0 0 0 ? * 0").unwrap_err(),
            Failure::Invalid(Weekday)
        );
        assert_eq!(
            parse(Quartz, "0 0 0 ? * 8").unwrap_err(),
            Failure::Invalid(Weekday)
        );
        assert_eq!(
            parse(Quartz, "0 0 0 * * 2").unwrap_err(),
            Failure::QuestionMark
        );
        assert_eq!(
            parse(WithSeconds, "0 0 0 ? * 2").unwrap_err(),
            Failure::Invalid(Day)
        );
        assert_eq!(
            parse(Unix, "0 0 * * MON#2").unwrap_err(),
            Failure::Invalid(Weekday)
        );
        assert_eq!(parse(Unix, "0 0 L * *").unwrap_err(), Failure::Invalid(Day));
        assert_eq!(
            parse(Unix, "0 24 * * *").unwrap_err(),
            Failure::Invalid(Hour)
        );
        assert_eq!(
            parse(Quartz, "0 /2 0 * * ?").unwrap_err(),
            Failure::Invalid(Minute)
        );
        assert_eq!(
            parse(Quartz, "0 0 0 20W1 * ?").unwrap_err(),
            Failure::Invalid(Day)
        );
    }

    #[test]
    fn preview_finds_future_runs_and_handles_expired_schedules() {
        let now = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).unwrap();
        for (dialect, text, expected) in [
            (Unix, "*/5 * * * *", "2025-01-01 00:05:00"),
            (WithSeconds, "0 0 0 * * 1", "2025-01-06 00:00:00"),
            (Quartz, "0 0 0 ? * 1", "2025-01-05 00:00:00"),
            (Quartz, "0 0/15 0 ? * MON#2", "2025-01-13 00:00:00"),
            (Quartz, "0 0 12 L * ?", "2025-01-31 12:00:00"),
        ] {
            let rows = parse(dialect, text)
                .unwrap()
                .iter_after(now)
                .take(5)
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), 5);
            assert_eq!(rows[0].naive_utc().to_string(), expected);
            assert!(rows.windows(2).all(|w| w[0] < w[1]));
        }
        assert_eq!(
            parse(QuartzYear, "0 0 0 1 JAN ? 2024")
                .unwrap()
                .iter_after(now)
                .next(),
            None
        );
    }
}
