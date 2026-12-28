use super::model::{
    Budget, Format, MAX_BYTES, MAX_DEPTH, MAX_OUTPUT_BYTES, Value, at, child_path, index_path,
    issue,
};
use crate::tools::Issue;
use noyalib::{
    DuplicateKeyPolicy, ErrorKind, Location, Mapping, MergeKeyPolicy, NonScalarKeyPolicy, Number,
    ParserConfig, SerializerConfig, Value as YamlValue,
    cst::{self, GreenChild, GreenNode, SyntaxKind},
};

fn parser() -> ParserConfig {
    let mut options = ParserConfig::new()
        .duplicate_key_policy(DuplicateKeyPolicy::Error)
        .merge_key_policy(MergeKeyPolicy::AsOrdinary)
        .lossless_u64_integers(true)
        .max_depth(MAX_DEPTH)
        .max_nodes(super::model::MAX_NODES)
        .max_total_scalar_bytes(MAX_BYTES * 2)
        .max_alias_expansions(64);
    options.non_scalar_key_policy = NonScalarKeyPolicy::Error;
    options.integer_overflow_errors = true;
    options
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
    let location = error.location().unwrap_or_default();
    at(key, location.line(), location.column())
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
                            let location = Location::from_index(text, offset);
                            return Err(at("document.tag", location.line(), location.column()));
                        }
                        ColonIndicator => {
                            if let Some(pos) = self.non_string.take() {
                                let location = Location::from_index(text, pos);
                                return Err(at("document.key", location.line(), location.column()));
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
                                ) || check_number(raw).map_err(|key| {
                                    let location = Location::from_index(text, offset);
                                    at(key, location.line(), location.column())
                                })?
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

fn convert(
    value: &YamlValue,
    depth: usize,
    budget: &mut Budget,
    source: Format,
    target: Format,
    path: &str,
) -> Result<Value, Issue> {
    Budget::depth(depth)?;
    if let YamlValue::Tagged(tagged) = value {
        let tag = tagged.tag().as_str();
        if matches!(
            tag,
            "!!str" | "!<tag:yaml.org,2002:str>" | "tag:yaml.org,2002:str"
        ) {
            return convert(tagged.value(), depth, budget, source, target, path);
        }
        return Err(at("document.tag", 1, 1));
    }
    budget.node()?;
    match value {
        YamlValue::Null => Ok(Value::Null),
        YamlValue::Bool(value) => Ok(Value::Bool(*value)),
        YamlValue::Number(Number::Integer(value)) => Ok(Value::Int(i128::from(*value))),
        YamlValue::Number(Number::Unsigned(value)) => Ok(Value::Int(i128::from(*value))),
        YamlValue::Number(Number::Float(value)) => {
            if !value.is_finite() {
                return Err(issue("document.number", source, target, path));
            }
            Ok(Value::Float(format!("{value:?}")))
        }
        YamlValue::String(value) => {
            budget.string(value)?;
            Ok(Value::String(value.clone()))
        }
        YamlValue::Sequence(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(convert(
                    item,
                    depth + 1,
                    budget,
                    source,
                    target,
                    &index_path(path, index),
                )?);
            }
            Ok(Value::Array(out))
        }
        YamlValue::Mapping(mapping) => {
            let mut out = Vec::with_capacity(mapping.len());
            for (key, item) in mapping.iter() {
                budget.string(key)?;
                out.push((
                    key.clone(),
                    convert(
                        item,
                        depth + 1,
                        budget,
                        source,
                        target,
                        &child_path(path, key),
                    )?,
                ));
            }
            Ok(Value::Object(out))
        }
        YamlValue::Tagged(_) => Err(at("document.tag", 1, 1)),
        YamlValue::Number(_) => Err(at("document.number", 1, 1)),
    }
}

pub fn parse(text: &str, source: Format, target: Format) -> Result<Value, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("document.limit"));
    }
    let options = parser();
    let doc = cst::parse_document_with_config(text, &options).map_err(parse_error)?;
    Scalars::default().check(doc.syntax(), text, 0)?;
    let value = doc.as_value();
    let mut budget = Budget::new();
    convert(&value, 0, &mut budget, source, target, "root")
}

fn to_yaml(value: &Value, source: Format, target: Format, path: &str) -> Result<YamlValue, Issue> {
    match value {
        Value::Null => Ok(YamlValue::Null),
        Value::Bool(value) => Ok(YamlValue::Bool(*value)),
        Value::Int(value) => {
            if let Ok(value) = i64::try_from(*value) {
                Ok(YamlValue::Number(Number::Integer(value)))
            } else if let Ok(value) = u64::try_from(*value) {
                Ok(YamlValue::Number(Number::Unsigned(value)))
            } else {
                Err(issue("document.integer", source, target, path))
            }
        }
        Value::Float(value) => {
            let parsed = value
                .parse::<f64>()
                .map_err(|_| issue("document.number", source, target, path))?;
            if !parsed.is_finite() {
                return Err(issue("document.number", source, target, path));
            }
            Ok(YamlValue::Number(Number::Float(parsed)))
        }
        Value::String(value) => Ok(YamlValue::String(value.clone())),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(to_yaml(item, source, target, &index_path(path, index))?);
            }
            Ok(YamlValue::Sequence(out))
        }
        Value::Object(entries) => {
            let mut mapping = Mapping::new();
            for (key, item) in entries {
                mapping.insert(
                    key.clone(),
                    to_yaml(item, source, target, &child_path(path, key))?,
                );
            }
            Ok(YamlValue::Mapping(mapping))
        }
        Value::DateTime(_) => Err(issue("document.datetime", source, target, path)),
    }
}

pub fn serialize(
    value: &Value,
    indent: usize,
    source: Format,
    target: Format,
) -> Result<String, Issue> {
    let yaml = to_yaml(value, source, target, "root")?;
    let config = SerializerConfig::new().indent(indent).block_scalars(false);
    let output =
        noyalib::to_string_with_config(&yaml, &config).map_err(|_| Issue::new("document.loss"))?;
    if output.len() > MAX_OUTPUT_BYTES {
        return Err(Issue::new("document.limit"));
    }
    Ok(output)
}

pub fn format(text: &str, indent: usize) -> Result<String, Issue> {
    let options = parser();
    let output = cst::format_with_parser_config(
        text,
        &cst::FormatConfig {
            indent_size: indent,
        },
        &options,
    )
    .map_err(|_| Issue::new("document.loss"))?;
    if output.len() > MAX_OUTPUT_BYTES {
        return Err(Issue::new("document.limit"));
    }
    Ok(output)
}
