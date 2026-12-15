use crate::tools::Issue;
use noyalib::{
    DuplicateKeyPolicy, ErrorKind, Location, MergeKeyPolicy, NonScalarKeyPolicy, ParserConfig,
    SerializerConfig, Value,
    cst::{self, GreenChild, GreenNode, SyntaxKind},
};
use serde::Serialize;
use serde_json::ser::{PrettyFormatter, Serializer};

const MAX_BYTES: usize = 1024 * 1024;
const MAX_NODES: usize = 32_768;

fn parser() -> ParserConfig {
    let mut options = ParserConfig::new()
        .duplicate_key_policy(DuplicateKeyPolicy::Error)
        .merge_key_policy(MergeKeyPolicy::AsOrdinary)
        .lossless_u64_integers(true)
        .max_depth(48)
        .max_nodes(MAX_NODES)
        .max_total_scalar_bytes(MAX_BYTES * 2)
        .max_alias_expansions(64);
    options.non_scalar_key_policy = NonScalarKeyPolicy::Error;
    options.integer_overflow_errors = true;
    options
}

fn at(key: &'static str, location: Location) -> Issue {
    Issue::new(key)
        .with("line", location.line().max(1))
        .with("column", location.column().max(1))
}

fn parse_error(error: noyalib::Error) -> Issue {
    if matches!(error, noyalib::Error::MoreThanOneDocument) {
        return Issue::new("document.multiple");
    }
    let key = match error.kind() {
        ErrorKind::DuplicateKey => "document.duplicate",
        ErrorKind::NonScalarKey | ErrorKind::KeyCollision => "document.key",
        ErrorKind::IntegerOverflow => "document.number",
        ErrorKind::Budget => return Issue::new("document.limit"),
        _ => "document.syntax",
    };
    at(key, error.location().unwrap_or_default())
}

// 把小数和科学计数法化为有效数字与十进制指数，避免用已舍入的浮点数互相比较
fn decimal(raw: &str) -> Option<(String, i32)> {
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

fn check_number(raw: &str) -> Result<bool, &'static str> {
    let magnitude = raw.strip_prefix(['-', '+']).unwrap_or(raw);
    if magnitude.is_empty() {
        return Ok(false);
    }
    if magnitude.eq_ignore_ascii_case(".inf") || magnitude.eq_ignore_ascii_case(".nan") {
        return Err("document.number");
    }
    if !matches!(magnitude.as_bytes()[0], b'0'..=b'9' | b'.') {
        return Ok(false);
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8)] {
        if let Some(digits) = raw.strip_prefix(prefix)
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_digit(radix))
        {
            return u64::from_str_radix(digits, radix)
                .map(|_| true)
                .map_err(|_| "document.number");
        }
    }
    if magnitude.bytes().all(|b| b.is_ascii_digit()) {
        return if raw.parse::<i64>().is_ok() || raw.parse::<u64>().is_ok() {
            Ok(true)
        } else {
            Err("document.number")
        };
    }
    let Ok(n) = magnitude.parse::<f64>() else {
        return Ok(false);
    };
    if !n.is_finite() || decimal(magnitude) != decimal(&n.to_string()) {
        return Err("document.number");
    }
    Ok(true)
}

// YAML 的有序映射会把布尔、数字等标量键转成字符串，须在原语法树上确认键的类型
#[derive(Default)]
struct Scalars {
    non_string: Option<usize>,
    explicit_string: bool,
}

impl Scalars {
    fn check(&mut self, node: &GreenNode, text: &str, mut offset: usize) -> Result<(), Issue> {
        use SyntaxKind::*;
        for child in node.children() {
            let end = offset + child.text_len();
            match child {
                GreenChild::Node(inner) => self.check(inner, text, offset)?,
                GreenChild::Token { kind, .. } => {
                    let raw = text[offset..end].trim_end_matches([' ', '\t', '\r', '\n']);
                    match kind {
                        Whitespace | Newline | Comment | AnchorMark => (),
                        TagMark if matches!(raw, "!!str" | "!<tag:yaml.org,2002:str>") => {
                            self.explicit_string = true;
                        }
                        TagMark => {
                            return Err(at("document.tag", Location::from_index(text, offset)));
                        }
                        ColonIndicator => {
                            if let Some(pos) = self.non_string.take() {
                                return Err(at("document.key", Location::from_index(text, pos)));
                            }
                            self.explicit_string = false;
                        }
                        _ => {
                            let typed = if *kind == PlainScalar && !self.explicit_string {
                                matches!(
                                    raw,
                                    "~" | "null"
                                        | "NULL"
                                        | "Null"
                                        | "true"
                                        | "True"
                                        | "TRUE"
                                        | "false"
                                        | "False"
                                        | "FALSE"
                                ) || check_number(raw)
                                    .map_err(|key| at(key, Location::from_index(text, offset)))?
                            } else {
                                *kind == AliasMark
                            };
                            self.non_string = typed.then_some(offset);
                            self.explicit_string = false;
                        }
                    }
                }
            }
            offset = end;
        }
        Ok(())
    }
}

pub fn process(
    text: &str,
    yaml_input: bool,
    format_only: bool,
    indent: usize,
    compact: bool,
) -> Result<String, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("document.limit"));
    }
    if !matches!(indent, 2 | 4 | 8) || text.trim().is_empty() {
        return Err(Issue::new("tool.invalid"));
    }
    // 先按 JSON 严格检查语法，再利用 YAML 1.2 对 JSON 的兼容性共用保序、查重和精度检查
    if !yaml_input {
        serde_json::from_str::<&serde_json::value::RawValue>(text)
            .map_err(|err| at("document.json", Location::new(err.line(), err.column(), 0)))?;
    }
    let options = parser();
    let doc = cst::parse_document_with_config(text, &options).map_err(parse_error)?;
    Scalars::default().check(doc.syntax(), text, 0)?;
    let value = doc.as_value();
    let refused = || Issue::new("document.loss");
    let output = if yaml_input && format_only {
        cst::format_with_parser_config(
            text,
            &cst::FormatConfig {
                indent_size: indent,
            },
            &options,
        )
        .map_err(|_| refused())?
    } else if !yaml_input && !format_only {
        let config = SerializerConfig::new().indent(indent).block_scalars(false);
        noyalib::to_string_with_config(&*value, &config).map_err(|_| refused())?
    } else if compact {
        serde_json::to_string(&*value).map_err(|_| refused())?
    } else {
        let mut bytes = Vec::new();
        let format = PrettyFormatter::with_indent(&b"        "[..indent]);
        value
            .serialize(&mut Serializer::with_formatter(&mut bytes, format))
            .map_err(|_| refused())?;
        String::from_utf8(bytes).map_err(|_| refused())?
    };
    if output.len() > MAX_BYTES * 4 {
        return Err(Issue::new("document.limit"));
    }
    let back: Value = noyalib::from_str_with_config(&output, &options).map_err(|_| refused())?;
    if *value != back {
        return Err(refused());
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
