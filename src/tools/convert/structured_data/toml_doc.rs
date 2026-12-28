use super::model::{
    Budget, Format, MAX_BYTES, MAX_OUTPUT_BYTES, Value, child_path, index_path, issue, line_col,
    parse_issue,
};
use crate::tools::Issue;
use toml::Value as TomlValue;

fn convert_value(
    value: &TomlValue,
    depth: usize,
    budget: &mut Budget,
    source: Format,
    target: Format,
    path: &str,
) -> Result<Value, Issue> {
    Budget::depth(depth)?;
    budget.node()?;
    match value {
        TomlValue::String(value) => {
            budget.string(value)?;
            Ok(Value::String(value.clone()))
        }
        TomlValue::Integer(value) => Ok(Value::Int(i128::from(*value))),
        TomlValue::Float(value) => {
            if !value.is_finite() {
                return Err(issue("document.number", source, target, path));
            }
            Ok(Value::Float(format!("{value:?}")))
        }
        TomlValue::Boolean(value) => Ok(Value::Bool(*value)),
        TomlValue::Datetime(value) => Ok(Value::DateTime(value.to_string())),
        TomlValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(convert_value(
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
        TomlValue::Table(table) => {
            let mut entries = Vec::with_capacity(table.len());
            for (key, item) in table.iter() {
                budget.string(key)?;
                entries.push((
                    key.clone(),
                    convert_value(
                        item,
                        depth + 1,
                        budget,
                        source,
                        target,
                        &child_path(path, key),
                    )?,
                ));
            }
            Ok(Value::Object(entries))
        }
    }
}

pub fn parse(text: &str, source: Format, target: Format) -> Result<Value, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("document.limit"));
    }
    let table: toml::Table = toml::from_str(text).map_err(|error| {
        let (line, column) = error
            .span()
            .map(|span| line_col(text, span.start))
            .unwrap_or((1, 1));
        parse_issue("document.toml_syntax", source, target, line, column)
    })?;
    let mut budget = Budget::new();
    let mut entries = Vec::with_capacity(table.len());
    budget.node()?;
    for (key, value) in table.iter() {
        budget.string(key)?;
        entries.push((
            key.clone(),
            convert_value(
                value,
                1,
                &mut budget,
                source,
                target,
                &child_path("root", key),
            )?,
        ));
    }
    Ok(Value::Object(entries))
}

fn to_toml(value: &Value, source: Format, target: Format, path: &str) -> Result<TomlValue, Issue> {
    match value {
        Value::Null => Err(issue("document.null", source, target, path)),
        Value::Bool(value) => Ok(TomlValue::Boolean(*value)),
        Value::Int(value) => i64::try_from(*value)
            .map(TomlValue::Integer)
            .map_err(|_| issue("document.integer", source, target, path)),
        Value::Float(value) => {
            let parsed = value
                .parse::<f64>()
                .map_err(|_| issue("document.number", source, target, path))?;
            if !parsed.is_finite() {
                return Err(issue("document.number", source, target, path));
            }
            Ok(TomlValue::Float(parsed))
        }
        Value::String(value) => Ok(TomlValue::String(value.clone())),
        Value::DateTime(value) => value
            .parse::<toml::value::Datetime>()
            .map(TomlValue::Datetime)
            .map_err(|_| issue("document.datetime", source, target, path)),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                out.push(to_toml(item, source, target, &index_path(path, index))?);
            }
            Ok(TomlValue::Array(out))
        }
        Value::Object(entries) => {
            let mut table = toml::Table::new();
            for (key, item) in entries {
                table.insert(
                    key.clone(),
                    to_toml(item, source, target, &child_path(path, key))?,
                );
            }
            Ok(TomlValue::Table(table))
        }
    }
}

pub fn serialize(value: &Value, source: Format, target: Format) -> Result<String, Issue> {
    let Value::Object(entries) = value else {
        return Err(issue("document.toml_root", source, target, "root"));
    };
    let mut table = toml::Table::new();
    for (key, item) in entries {
        table.insert(
            key.clone(),
            to_toml(item, source, target, &child_path("root", key))?,
        );
    }
    let output = toml::to_string_pretty(&table).map_err(|_| Issue::new("document.loss"))?;
    if output.len() > MAX_OUTPUT_BYTES {
        return Err(Issue::new("document.limit"));
    }
    Ok(output)
}
