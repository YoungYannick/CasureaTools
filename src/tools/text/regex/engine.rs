use regex::RegexBuilder;
use regex_syntax::ast::ErrorKind;
use regex_syntax::ast::parse::ParserBuilder;
use regex_syntax::ast::{self, Ast, GroupKind};
use std::time::{Duration, Instant};

pub const MAX_PATTERN_BYTES: usize = 64 * 1024;
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;
pub const MAX_MATCHES: usize = 10_000;
pub const MAX_GROUPS: usize = 128;
pub const MAX_TOTAL_GROUPS: usize = 100_000;
pub const MAX_GROUP_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_TIME: Duration = Duration::from_secs(5);
const SIZE_LIMIT: usize = 10 * 1024 * 1024;
const NEST_LIMIT: u32 = 250;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub case_insensitive: bool,
    pub multi_line: bool,
    pub dot_matches_new_line: bool,
    pub ignore_whitespace: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub index: usize,
    pub name: Option<String>,
    pub value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchItem {
    pub index: usize,
    pub value: String,
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub matches: Vec<MatchItem>,
    pub truncated: bool,
    pub empty_matches: usize,
}

impl Outcome {
    pub fn group_count(&self) -> usize {
        self.matches.iter().map(|item| item.groups.len()).sum()
    }

    pub fn group_bytes(&self) -> usize {
        self.matches
            .iter()
            .flat_map(|item| item.groups.iter())
            .map(|group| {
                group.name.as_ref().map_or(0, String::len)
                    + group.value.as_ref().map_or(0, String::len)
            })
            .sum()
    }

    pub fn within_group_limits(&self) -> bool {
        self.group_count() <= MAX_TOTAL_GROUPS && self.group_bytes() <= MAX_GROUP_BYTES
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegexError {
    Empty,
    PatternTooLong,
    TextTooLong,
    Syntax {
        line: usize,
        column: usize,
        reason: &'static str,
    },
    TooBig,
    TooManyGroups,
    Timeout,
    Cancelled,
}

impl RegexError {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Empty => "regex.empty",
            Self::PatternTooLong => "regex.pattern_too_long",
            Self::TextTooLong => "regex.text_too_long",
            Self::Syntax { .. } => "regex.syntax",
            Self::TooBig => "regex.too_big",
            Self::TooManyGroups => "regex.too_many_groups",
            Self::Timeout => "regex.timeout",
            Self::Cancelled => "tool.cancelled",
        }
    }
}

struct CaptureCounter {
    count: usize,
}

impl ast::Visitor for CaptureCounter {
    type Output = usize;
    type Err = ();

    fn finish(self) -> Result<usize, ()> {
        Ok(self.count)
    }

    fn visit_pre(&mut self, ast: &Ast) -> Result<(), ()> {
        if let Ast::Group(group) = ast
            && !matches!(group.kind, GroupKind::NonCapturing(_))
        {
            self.count += 1;
        }
        Ok(())
    }
}

fn reason_key(kind: &ErrorKind) -> &'static str {
    use ErrorKind::*;
    match kind {
        UnsupportedBackreference => "regex.reason_backreference",
        UnsupportedLookAround => "regex.reason_lookaround",
        ClassUnclosed => "regex.reason_class_unclosed",
        ClassRangeInvalid | ClassRangeLiteral => "regex.reason_class_range",
        ClassEscapeInvalid
        | EscapeUnrecognized
        | EscapeHexEmpty
        | EscapeHexInvalid
        | EscapeHexInvalidDigit
        | SpecialWordBoundaryUnclosed
        | SpecialWordBoundaryUnrecognized
        | SpecialWordOrRepetitionUnexpectedEof => "regex.reason_escape",
        EscapeUnexpectedEof => "regex.reason_escape_eof",
        GroupUnclosed => "regex.reason_group_unclosed",
        GroupUnopened => "regex.reason_group_unopened",
        GroupNameEmpty | GroupNameInvalid | GroupNameDuplicate { .. } | GroupNameUnexpectedEof => {
            "regex.reason_group_name"
        }
        RepetitionMissing
        | RepetitionCountInvalid
        | RepetitionCountUnclosed
        | RepetitionCountDecimalEmpty
        | DecimalEmpty
        | DecimalInvalid => "regex.reason_repetition",
        FlagUnrecognized
        | FlagUnexpectedEof
        | FlagDanglingNegation
        | FlagDuplicate { .. }
        | FlagRepeatedNegation { .. } => "regex.reason_flag",
        UnicodeClassInvalid => "regex.reason_unicode",
        NestLimitExceeded(_) => "regex.reason_nest",
        CaptureLimitExceeded => "regex.reason_capture",
        _ => "regex.reason_generic",
    }
}

fn advance((line, column): (usize, usize), text: &str) -> (usize, usize) {
    match text.rsplit_once('\n') {
        Some((before, tail)) => (
            line + 1 + before.bytes().filter(|&byte| byte == b'\n').count(),
            tail.chars().count() + 1,
        ),
        None => (line, column + text.chars().count()),
    }
}

pub fn find_matches(
    pattern: &str,
    flags: Flags,
    text: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Outcome, RegexError> {
    if pattern.is_empty() {
        return Err(RegexError::Empty);
    }
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(RegexError::PatternTooLong);
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(RegexError::TextTooLong);
    }
    let started = Instant::now();
    let check = || {
        if cancelled() {
            Err(RegexError::Cancelled)
        } else if started.elapsed() > MAX_TIME {
            Err(RegexError::Timeout)
        } else {
            Ok(())
        }
    };
    check()?;
    let mut parser = ParserBuilder::new()
        .ignore_whitespace(flags.ignore_whitespace)
        .nest_limit(NEST_LIMIT)
        .build();
    let ast = match parser.parse(pattern) {
        Ok(ast) => ast,
        Err(error) => {
            let offset = error.span().start.offset;
            let (line, column) = advance((1, 1), &pattern[..offset]);
            return Err(RegexError::Syntax {
                line,
                column,
                reason: reason_key(error.kind()),
            });
        }
    };
    let groups = ast::visit(&ast, CaptureCounter { count: 0 }).unwrap_or(0);
    if groups > MAX_GROUPS {
        return Err(RegexError::TooManyGroups);
    }
    check()?;
    let mut builder = RegexBuilder::new(pattern);
    builder
        .case_insensitive(flags.case_insensitive)
        .multi_line(flags.multi_line)
        .dot_matches_new_line(flags.dot_matches_new_line)
        .ignore_whitespace(flags.ignore_whitespace)
        // 默认启用 CRLF 模式，多行锚点同时兼容 \n 与 \r\n
        .crlf(true)
        .size_limit(SIZE_LIMIT)
        .dfa_size_limit(SIZE_LIMIT)
        .nest_limit(NEST_LIMIT);
    let regex = match builder.build() {
        Ok(regex) => regex,
        Err(regex::Error::CompiledTooBig(_)) => return Err(RegexError::TooBig),
        Err(regex::Error::Syntax(message)) => {
            let reason = if message.contains("Unicode") {
                "regex.reason_unicode"
            } else {
                "regex.reason_generic"
            };
            return Err(RegexError::Syntax {
                line: 1,
                column: 1,
                reason,
            });
        }
        Err(_) => {
            return Err(RegexError::Syntax {
                line: 1,
                column: 1,
                reason: "regex.reason_generic",
            });
        }
    };
    if regex.captures_len().saturating_sub(1) > MAX_GROUPS {
        return Err(RegexError::TooManyGroups);
    }
    check()?;
    let names = regex
        .capture_names()
        .map(|name| name.map(str::to_owned))
        .collect::<Vec<_>>();
    let mut previous = 0;
    let mut position = (1, 1);
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut empty_matches = 0;
    let mut total_groups = 0usize;
    let mut total_group_bytes = 0usize;
    for captures in regex.captures_iter(text) {
        check()?;
        if matches.len() >= MAX_MATCHES {
            truncated = true;
            break;
        }
        let Some(full) = captures.get(0) else {
            continue;
        };
        let start = full.start();
        let end = full.end();
        position = advance(position, &text[previous..start]);
        previous = start;
        let (line, column) = position;
        if start == end {
            empty_matches += 1;
        }
        let capture_len = captures.len();
        let group_count = capture_len.saturating_sub(1);
        let mut group_bytes = 0usize;
        for index in 1..capture_len {
            if let Some(name) = names.get(index).and_then(|name| name.as_ref()) {
                group_bytes = group_bytes.saturating_add(name.len());
            }
            if let Some(value) = captures.get(index) {
                group_bytes = group_bytes.saturating_add(value.as_str().len());
            }
        }
        if total_groups.saturating_add(group_count) > MAX_TOTAL_GROUPS
            || total_group_bytes.saturating_add(group_bytes) > MAX_GROUP_BYTES
        {
            return Err(RegexError::TooManyGroups);
        }
        total_groups += group_count;
        total_group_bytes += group_bytes;
        let mut groups = Vec::with_capacity(group_count);
        for index in 1..capture_len {
            groups.push(Group {
                index,
                name: names.get(index).cloned().flatten(),
                value: captures.get(index).map(|group| group.as_str().to_owned()),
            });
        }
        matches.push(MatchItem {
            index: matches.len() + 1,
            value: full.as_str().to_owned(),
            start,
            end,
            line,
            column,
            groups,
        });
    }
    check()?;
    Ok(Outcome {
        matches,
        truncated,
        empty_matches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pattern: &str, flags: Flags, text: &str) -> Result<Outcome, RegexError> {
        find_matches(pattern, flags, text, &|| false)
    }

    #[test]
    fn reports_byte_offsets_char_columns_and_groups() {
        let text = "联系人: dev@example.com\n第二行: release@casurea.dev";
        let outcome = run(
            r"([A-Za-z0-9._%+-]+)@([A-Za-z0-9.-]+\.[A-Za-z]{2,})",
            Flags::default(),
            text,
        )
        .unwrap();
        assert_eq!(outcome.matches.len(), 2);
        let first = &outcome.matches[0];
        assert_eq!(first.value, "dev@example.com");
        assert_eq!(first.start, 11);
        assert_eq!(first.end, 26);
        assert_eq!((first.line, first.column), (1, 6));
        assert_eq!(first.groups.len(), 2);
        assert_eq!(first.groups[0].value.as_deref(), Some("dev"));
        assert_eq!(first.groups[1].value.as_deref(), Some("example.com"));
        let second = &outcome.matches[1];
        assert_eq!(second.value, "release@casurea.dev");
        assert_eq!((second.line, second.column), (2, 6));
        assert_eq!(second.start, text.find("release").unwrap());
    }

    #[test]
    fn supports_flags_and_named_groups() {
        let flags = Flags {
            case_insensitive: true,
            multi_line: true,
            dot_matches_new_line: false,
            ignore_whitespace: false,
        };
        let outcome = run(r"(?P<word>hello)", flags, "HELLO\nhello").unwrap();
        assert_eq!(outcome.matches.len(), 2);
        assert_eq!(outcome.matches[0].groups[0].name.as_deref(), Some("word"));
        let dot = run(
            "a.b",
            Flags {
                dot_matches_new_line: true,
                ..Flags::default()
            },
            "a\nb",
        )
        .unwrap();
        assert_eq!(dot.matches.len(), 1);
        let spaced = run(
            "a b # comment",
            Flags {
                ignore_whitespace: true,
                ..Flags::default()
            },
            "ab",
        )
        .unwrap();
        assert_eq!(spaced.matches.len(), 1);
        let multiline = run(
            "^b$",
            Flags {
                multi_line: true,
                ..Flags::default()
            },
            "a\nb\nc",
        )
        .unwrap();
        assert_eq!(multiline.matches.len(), 1);
        assert_eq!(
            (multiline.matches[0].line, multiline.matches[0].column),
            (2, 1)
        );
    }

    #[test]
    fn handles_empty_matches_without_looping() {
        let outcome = run("a*", Flags::default(), "ba").unwrap();
        assert_eq!(outcome.matches.len(), 2);
        assert_eq!(outcome.empty_matches, 1);
        assert_eq!(outcome.matches[0].value, "");
        assert_eq!((outcome.matches[0].start, outcome.matches[0].end), (0, 0));
        assert_eq!(outcome.matches[1].value, "a");
        assert_eq!((outcome.matches[1].start, outcome.matches[1].end), (1, 2));
        let none = run("z+", Flags::default(), "abc").unwrap();
        assert!(none.matches.is_empty());
        assert_eq!(none.empty_matches, 0);
    }

    #[test]
    fn reports_syntax_errors_with_position_and_reason() {
        let error = run("(abc", Flags::default(), "abc").unwrap_err();
        assert!(matches!(
            error,
            RegexError::Syntax {
                line: 1,
                reason: "regex.reason_group_unclosed",
                ..
            }
        ));
        let look = run("(?=abc)", Flags::default(), "abc").unwrap_err();
        assert!(matches!(
            look,
            RegexError::Syntax {
                reason: "regex.reason_lookaround",
                ..
            }
        ));
        let backref = run(r"(a)\1", Flags::default(), "aa").unwrap_err();
        assert!(matches!(
            backref,
            RegexError::Syntax {
                reason: "regex.reason_backreference",
                ..
            }
        ));
        let class = run("[a-", Flags::default(), "a").unwrap_err();
        assert!(matches!(
            class,
            RegexError::Syntax {
                reason: "regex.reason_class_unclosed",
                ..
            }
        ));
        let multiline = run("a\n(", Flags::default(), "a").unwrap_err();
        assert!(matches!(
            multiline,
            RegexError::Syntax {
                line: 2,
                column: 1,
                reason: "regex.reason_group_unclosed",
            }
        ));
    }

    #[test]
    fn enforces_limits_and_cancellation() {
        assert_eq!(run("", Flags::default(), "a"), Err(RegexError::Empty));
        assert_eq!(
            run(&"a".repeat(MAX_PATTERN_BYTES + 1), Flags::default(), "a"),
            Err(RegexError::PatternTooLong)
        );
        assert_eq!(
            run("a", Flags::default(), &"a".repeat(MAX_TEXT_BYTES + 1)),
            Err(RegexError::TextTooLong)
        );
        let outcome = run("a", Flags::default(), &"a".repeat(MAX_MATCHES + 5)).unwrap();
        assert_eq!(outcome.matches.len(), MAX_MATCHES);
        assert!(outcome.truncated);
        let cancelled = find_matches("a", Flags::default(), "aaaa", &|| true).unwrap_err();
        assert_eq!(cancelled, RegexError::Cancelled);
    }

    #[test]
    fn comments_positions_and_no_match_cancellation_follow_search_flags() {
        let flags = Flags {
            ignore_whitespace: true,
            ..Flags::default()
        };
        let result = run("a # (ignored\n", flags, "中aa\r\n\n🙂a").unwrap();
        let positions: Vec<_> = result
            .matches
            .iter()
            .map(|item| (item.line, item.column))
            .collect();
        assert_eq!(positions, [(1, 2), (1, 3), (3, 2)]);
        assert_eq!(
            find_matches("z", flags, "aaa", &|| true),
            Err(RegexError::Cancelled)
        );
    }

    #[test]
    fn rejects_excessive_capture_groups() {
        let allowed = format!("{}a", "()".repeat(MAX_GROUPS));
        assert!(run(&allowed, Flags::default(), "a").is_ok());
        let rejected = format!("{}a", "()".repeat(MAX_GROUPS + 1));
        assert_eq!(
            run(&rejected, Flags::default(), "a"),
            Err(RegexError::TooManyGroups)
        );
    }

    #[test]
    fn rejects_excessive_total_groups() {
        let pattern = format!("{}a", "()".repeat(11));
        let text = "a".repeat(10_000);
        assert_eq!(
            run(&pattern, Flags::default(), &text),
            Err(RegexError::TooManyGroups)
        );
    }

    #[test]
    fn rejects_excessive_group_bytes() {
        let pattern = format!("{}a+{}", "(".repeat(9), ")".repeat(9));
        let text = "a".repeat(MAX_TEXT_BYTES);
        assert_eq!(
            run(&pattern, Flags::default(), &text),
            Err(RegexError::TooManyGroups)
        );
    }

    #[test]
    fn outcome_group_limits_accept_normal_results() {
        let outcome = run("(a)(b)", Flags::default(), "ab").unwrap();
        assert_eq!(outcome.group_count(), 2);
        assert_eq!(outcome.group_bytes(), 2);
        assert!(outcome.within_group_limits());
    }

    #[test]
    fn matches_multiline_lines_with_crlf_and_lf() {
        let flags = Flags {
            case_insensitive: true,
            multi_line: true,
            dot_matches_new_line: true,
            ignore_whitespace: true,
        };
        let pattern = r"^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}$";
        let lines = [
            "user@example.com",
            "first.last+tag@sub.example.co.uk",
            "a_b-c%123@domain.io",
            "USER@EXAMPLE.COM",
            "test123@my-domain.org",
        ];
        for separator in ["\n", "\r\n"] {
            let text = lines.join(separator);
            let outcome = run(pattern, flags, &text).unwrap();
            assert_eq!(outcome.matches.len(), lines.len(), "{separator:?}");
            let values = outcome
                .matches
                .iter()
                .map(|item| item.value.as_str())
                .collect::<Vec<_>>();
            assert_eq!(values, lines);
            let trailing = format!("{text}{separator}");
            let outcome = run(pattern, flags, &trailing).unwrap();
            assert_eq!(outcome.matches.len(), lines.len(), "{separator:?}");
        }
    }
}
