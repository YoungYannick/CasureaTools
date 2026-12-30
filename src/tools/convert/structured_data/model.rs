use crate::tools::Issue;

pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_NODES: usize = 32_768;
pub const MAX_DEPTH: usize = 48;
pub const MAX_STRING_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Yaml,
    Toml,
}

impl Format {
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Json),
            1 => Some(Self::Yaml),
            2 => Some(Self::Toml),
            _ => None,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Json => 0,
            Self::Yaml => 1,
            Self::Toml => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Convert,
    Validate,
    Format,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i128),
    Float(String),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
    DateTime(String),
}

#[derive(Default)]
pub struct Budget {
    nodes: usize,
    strings: usize,
}

impl Budget {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn node(&mut self) -> Result<(), Issue> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            Err(Issue::new("document.limit"))
        } else {
            Ok(())
        }
    }

    pub fn string(&mut self, text: &str) -> Result<(), Issue> {
        self.strings = self.strings.saturating_add(text.len());
        if self.strings > MAX_STRING_BYTES {
            Err(Issue::new("document.limit"))
        } else {
            Ok(())
        }
    }

    pub fn depth(depth: usize) -> Result<(), Issue> {
        if depth > MAX_DEPTH {
            Err(Issue::new("document.limit"))
        } else {
            Ok(())
        }
    }
}

pub(super) fn decimal(raw: &str) -> Option<(String, i32)> {
    let raw = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((s, e)) => (s, e.parse::<i32>().ok()?),
        None => (raw, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_end_matches('0');
    if significant.is_empty() {
        return Some((String::new(), 0));
    }
    let scale = whole.len() as i32 - significant.len() as i32;
    Some((
        significant.trim_start_matches('0').into(),
        exponent.checked_add(scale)?,
    ))
}

pub fn child_path(parent: &str, key: &str) -> String {
    let simple = !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
    if simple {
        format!("{parent}.{key}")
    } else {
        format!("{parent}[{key:?}]")
    }
}

pub fn index_path(parent: &str, index: usize) -> String {
    format!("{parent}[{index}]")
}

pub fn at(key: &'static str, line: usize, column: usize) -> Issue {
    Issue::new(key)
        .with("line", line.max(1))
        .with("column", column.max(1))
}

pub fn parse_issue(
    key: &'static str,
    source: Format,
    target: Format,
    line: usize,
    column: usize,
) -> Issue {
    at(key, line, column)
        .with("source", source.name())
        .with("target", target.name())
}

pub fn issue(key: &'static str, source: Format, target: Format, path: &str) -> Issue {
    Issue::new(key)
        .with("source", source.name())
        .with("target", target.name())
        .with("path", path)
}

pub fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map(|part| part.chars().count())
        .unwrap_or(0)
        + 1;
    (line, column)
}
