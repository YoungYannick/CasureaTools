use super::model::{
    Budget, Format, MAX_BYTES, MAX_DEPTH, MAX_OUTPUT_BYTES, Value, at, child_path, index_path,
    issue,
};
use crate::tools::Issue;
use std::collections::HashSet;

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

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    starts: Vec<usize>,
    budget: Budget,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
            starts,
            budget: Budget::new(),
        }
    }

    fn line_col(&self, offset: usize) -> (usize, usize) {
        let index = self
            .starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let column = self.text[self.starts[index]..offset].chars().count() + 1;
        (index + 1, column)
    }

    fn error(&self, key: &'static str, offset: usize) -> Issue {
        let (line, column) = self.line_col(offset);
        at(key, line, column)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, Issue> {
        if depth > MAX_DEPTH {
            return Err(Issue::new("document.limit"));
        }
        self.budget.node()?;
        self.skip_ws();
        let start = self.pos;
        let Some(&byte) = self.bytes.get(self.pos) else {
            return Err(self.error("document.json", start));
        };
        match byte {
            b'{' => self.parse_object(depth),
            b'[' => self.parse_array(depth),
            b'"' => {
                let value = self.parse_string()?;
                self.budget.string(&value)?;
                Ok(Value::String(value))
            }
            b't' if self.text[self.pos..].starts_with("true") => {
                self.pos += 4;
                Ok(Value::Bool(true))
            }
            b'f' if self.text[self.pos..].starts_with("false") => {
                self.pos += 5;
                Ok(Value::Bool(false))
            }
            b'n' if self.text[self.pos..].starts_with("null") => {
                self.pos += 4;
                Ok(Value::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(start),
            _ => Err(self.error("document.json", start)),
        }
    }

    fn parse_string(&mut self) -> Result<String, Issue> {
        let start = self.pos;
        self.pos += 1;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'\\' => self.pos += 2,
                b'"' => {
                    self.pos += 1;
                    let raw = &self.text[start..self.pos];
                    return serde_json::from_str::<String>(raw)
                        .map_err(|_| self.error("document.json", start));
                }
                _ => self.pos += 1,
            }
        }
        Err(self.error("document.json", start))
    }

    fn parse_number(&mut self, start: usize) -> Result<Value, Issue> {
        while self.pos < self.bytes.len()
            && matches!(
                self.bytes[self.pos],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.pos += 1;
        }
        let raw = &self.text[start..self.pos];
        if raw.contains(['.', 'e', 'E']) {
            let value = raw
                .parse::<f64>()
                .map_err(|_| self.error("document.number", start))?;
            if !value.is_finite() || decimal(raw) != decimal(&value.to_string()) {
                return Err(self.error("document.number", start));
            }
            Ok(Value::Float(format!("{value:?}")))
        } else {
            let value = if raw.starts_with('-') {
                raw.parse::<i64>().map(i128::from)
            } else {
                raw.parse::<u64>().map(i128::from)
            }
            .map_err(|_| self.error("document.number", start))?;
            Ok(Value::Int(value))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, Issue> {
        self.pos += 1;
        self.skip_ws();
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            self.skip_ws();
            let key_start = self.pos;
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err(self.error("document.json", key_start));
            }
            let key = self.parse_string()?;
            self.budget.string(&key)?;
            if !seen.insert(key.clone()) {
                return Err(self.error("document.duplicate", key_start));
            }
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(self.error("document.json", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            entries.push((key, value));
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.error("document.json", self.pos)),
            }
        }
        Ok(Value::Object(entries))
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, Issue> {
        self.pos += 1;
        self.skip_ws();
        let mut items = Vec::new();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            let value = self.parse_value(depth + 1)?;
            items.push(value);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.error("document.json", self.pos)),
            }
        }
        Ok(Value::Array(items))
    }
}

pub fn parse(text: &str, _source: Format, _target: Format) -> Result<Value, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("document.limit"));
    }
    serde_json::from_str::<&serde_json::value::RawValue>(text)
        .map_err(|err| at("document.json", err.line(), err.column()))?;
    let mut parser = Parser::new(text);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != text.len() {
        return Err(parser.error("document.json", parser.pos));
    }
    Ok(value)
}

fn push_indent(out: &mut String, indent: usize, depth: usize) {
    out.push_str(&" ".repeat(indent * depth));
}

struct Writer<'a> {
    out: &'a mut String,
    indent: usize,
    compact: bool,
    source: Format,
    target: Format,
}

impl Writer<'_> {
    fn write_value(&mut self, value: &Value, depth: usize, path: &str) -> Result<(), Issue> {
        match value {
            Value::Null => self.out.push_str("null"),
            Value::Bool(value) => self.out.push_str(if *value { "true" } else { "false" }),
            Value::Int(value) => self.out.push_str(&value.to_string()),
            Value::Float(value) => self.out.push_str(value),
            Value::String(value) => self
                .out
                .push_str(&serde_json::to_string(value).map_err(|_| Issue::new("document.loss"))?),
            Value::DateTime(_) => {
                return Err(issue("document.datetime", self.source, self.target, path));
            }
            Value::Array(items) => {
                if items.is_empty() {
                    self.out.push_str("[]");
                    return Ok(());
                }
                self.out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        self.out.push(',');
                    }
                    if !self.compact {
                        self.out.push('\n');
                        push_indent(self.out, self.indent, depth + 1);
                    }
                    self.write_value(item, depth + 1, &index_path(path, index))?;
                }
                if !self.compact {
                    self.out.push('\n');
                    push_indent(self.out, self.indent, depth);
                }
                self.out.push(']');
            }
            Value::Object(entries) => {
                if entries.is_empty() {
                    self.out.push_str("{}");
                    return Ok(());
                }
                self.out.push('{');
                for (index, (key, item)) in entries.iter().enumerate() {
                    if index > 0 {
                        self.out.push(',');
                    }
                    if !self.compact {
                        self.out.push('\n');
                        push_indent(self.out, self.indent, depth + 1);
                    }
                    self.out.push_str(
                        &serde_json::to_string(key).map_err(|_| Issue::new("document.loss"))?,
                    );
                    self.out.push(':');
                    if !self.compact {
                        self.out.push(' ');
                    }
                    self.write_value(item, depth + 1, &child_path(path, key))?;
                }
                if !self.compact {
                    self.out.push('\n');
                    push_indent(self.out, self.indent, depth);
                }
                self.out.push('}');
            }
        }
        Ok(())
    }
}

pub fn serialize(
    value: &Value,
    indent: usize,
    compact: bool,
    source: Format,
    target: Format,
) -> Result<String, Issue> {
    let mut out = String::new();
    Writer {
        out: &mut out,
        indent,
        compact,
        source,
        target,
    }
    .write_value(value, 0, "root")?;
    if out.len() > MAX_OUTPUT_BYTES {
        return Err(Issue::new("document.limit"));
    }
    Ok(out)
}
