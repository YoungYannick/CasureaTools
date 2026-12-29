mod json;
mod model;
mod toml_doc;
mod yaml;

pub use model::{Action, Format};

use crate::tools::Issue;
use model::{MAX_BYTES, MAX_DEPTH, MAX_OUTPUT_BYTES, Value};

#[derive(Debug)]
pub struct Outcome {
    pub output: String,
    pub detected: Format,
}

fn parse(text: &str, input: Format, output: Format) -> Result<Value, Issue> {
    match input {
        Format::Json => json::parse(text, input, output),
        Format::Yaml => yaml::parse(text, input, output),
        Format::Toml => toml_doc::parse(text, input, output),
    }
}

fn serialize(
    value: &Value,
    output: Format,
    indent: usize,
    compact: bool,
    input: Format,
) -> Result<String, Issue> {
    match output {
        Format::Json => json::serialize(value, indent, compact, input, output),
        Format::Yaml => yaml::serialize(value, indent, input, output),
        Format::Toml => toml_doc::serialize(value, input, output),
    }
}

fn same_value(left: &Value, right: &Value, ordered: bool) -> bool {
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            if left.len() != right.len() {
                return false;
            }
            if ordered {
                left.iter()
                    .zip(right)
                    .all(|((left_key, left_value), (right_key, right_value))| {
                        left_key == right_key && same_value(left_value, right_value, ordered)
                    })
            } else {
                left.iter().all(|(left_key, left_value)| {
                    right.iter().any(|(right_key, right_value)| {
                        left_key == right_key && same_value(left_value, right_value, ordered)
                    })
                })
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same_value(left, right, ordered))
        }
        _ => left == right,
    }
}

fn check_output(text: &str, expected: &Value, format: Format) -> Result<(), Issue> {
    if text.len() > MAX_OUTPUT_BYTES {
        return Err(Issue::new("document.limit"));
    }
    let back = parse(text, format, format)?;
    if !same_value(&back, expected, format != Format::Toml) {
        return Err(Issue::new("document.loss"));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JsonShape {
    Json,
    Yaml,
}

struct JsonShapeScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl JsonShapeScanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }

    fn at_token_end(&self) -> bool {
        self.peek()
            .is_none_or(|byte| byte.is_ascii_whitespace() || matches!(byte, b',' | b']' | b'}'))
    }

    fn value(&mut self, depth: usize) -> JsonShape {
        if depth > MAX_DEPTH {
            return JsonShape::Json;
        }
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => {
                self.string();
                JsonShape::Json
            }
            Some(b't') => self.literal(b"true"),
            Some(b'f') => self.literal(b"false"),
            Some(b'n') => self.literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => JsonShape::Json,
        }
    }

    fn literal(&mut self, literal: &[u8]) -> JsonShape {
        if !self.bytes[self.pos..].starts_with(literal) {
            return JsonShape::Yaml;
        }
        self.pos += literal.len();
        if self.at_token_end() {
            JsonShape::Json
        } else {
            JsonShape::Yaml
        }
    }

    fn string(&mut self) {
        self.pos += 1;
        let mut escaped = false;
        while let Some(byte) = self.peek() {
            self.pos += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                return;
            }
        }
    }

    fn number(&mut self) -> JsonShape {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return JsonShape::Yaml,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return JsonShape::Yaml;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return JsonShape::Yaml;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.at_token_end() {
            JsonShape::Json
        } else {
            JsonShape::Yaml
        }
    }

    fn object(&mut self, depth: usize) -> JsonShape {
        self.pos += 1;
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return JsonShape::Json;
        }
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some(b'"') => self.string(),
                Some(_) => return JsonShape::Yaml,
                None => return JsonShape::Json,
            }
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return JsonShape::Json;
            }
            self.pos += 1;
            if self.value(depth) == JsonShape::Yaml {
                return JsonShape::Yaml;
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        return JsonShape::Json;
                    }
                }
                Some(b'}') => {
                    self.pos += 1;
                    return JsonShape::Json;
                }
                _ => return JsonShape::Json,
            }
        }
    }

    fn array(&mut self, depth: usize) -> JsonShape {
        self.pos += 1;
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return JsonShape::Json;
        }
        loop {
            if self.value(depth) == JsonShape::Yaml {
                return JsonShape::Yaml;
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        return JsonShape::Json;
                    }
                }
                Some(b']') => {
                    self.pos += 1;
                    return JsonShape::Json;
                }
                _ => return JsonShape::Json,
            }
        }
    }
}

fn looks_like_json(text: &str) -> bool {
    let text = text.trim_start();
    if !matches!(text.as_bytes().first().copied(), Some(b'{' | b'[')) {
        return false;
    }
    let mut scanner = JsonShapeScanner {
        bytes: text.as_bytes(),
        pos: 0,
    };
    if scanner.value(0) == JsonShape::Yaml {
        return false;
    }
    scanner.skip_whitespace();
    scanner.peek() != Some(b'#')
}

fn looks_like_toml(text: &str) -> bool {
    let Some(line) = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
    else {
        return false;
    };
    if line.starts_with('[')
        && line.ends_with(']')
        && !line.contains(',')
        && !line.contains('{')
        && !line.contains('}')
        && !line.contains(':')
    {
        return true;
    }
    if let Some((key, _)) = line.split_once('=') {
        let key = key.trim();
        return !key.is_empty() && !key.contains(':');
    }
    false
}

fn detect(text: &str, target: Format) -> Result<Format, Issue> {
    let json_error = json::parse(text, Format::Json, target).err();
    if json_error.is_none() {
        return Ok(Format::Json);
    }
    let toml_error = toml_doc::parse(text, Format::Toml, target).err();
    if toml_error.is_none() {
        return Ok(Format::Toml);
    }
    let yaml_error = yaml::parse(text, Format::Yaml, target).err();
    if yaml_error.is_none() {
        let trimmed = text.trim_start();
        if looks_like_json(trimmed) {
            return Err(json_error.unwrap_or_else(|| Issue::new("document.json")));
        }
        if looks_like_toml(trimmed) {
            return Err(toml_error.unwrap_or_else(|| Issue::new("document.toml_syntax")));
        }
        return Ok(Format::Yaml);
    }
    let trimmed = text.trim_start();
    if looks_like_json(trimmed) {
        Err(json_error.unwrap_or_else(|| Issue::new("document.json")))
    } else if looks_like_toml(trimmed) {
        Err(toml_error.unwrap_or_else(|| Issue::new("document.toml_syntax")))
    } else {
        Err(yaml_error.unwrap_or_else(|| Issue::new("document.syntax")))
    }
}

pub fn process(
    text: &str,
    output: Format,
    action: Action,
    indent: usize,
    compact: bool,
) -> Result<Outcome, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("document.limit"));
    }
    if !matches!(indent, 2 | 4 | 8) || text.trim().is_empty() {
        return Err(Issue::new("tool.invalid"));
    }
    let input = detect(text, output)?;
    let output_text = match action {
        Action::Validate => {
            parse(text, input, output)?;
            String::new()
        }
        Action::Format => match input {
            Format::Json => {
                let value = parse(text, input, output)?;
                let result = json::serialize(&value, indent, compact, input, output)?;
                check_output(&result, &value, Format::Json)?;
                result
            }
            Format::Yaml => {
                let value = parse(text, input, output)?;
                let result = yaml::format(text, indent)?;
                check_output(&result, &value, Format::Yaml)?;
                result
            }
            Format::Toml => {
                return Err(Issue::new("document.format_unsupported").with("source", input.name()));
            }
        },
        Action::Convert => {
            let value = parse(text, input, output)?;
            if input == output {
                return Ok(Outcome {
                    output: text.to_string(),
                    detected: input,
                });
            }
            let result = serialize(&value, output, indent, compact, input)?;
            check_output(&result, &value, output)?;
            result
        }
    };
    Ok(Outcome {
        output: output_text,
        detected: input,
    })
}

#[cfg(test)]
mod tests;
