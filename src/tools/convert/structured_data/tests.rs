use super::*;

fn convert(text: &str, output: Format) -> Result<String, Issue> {
    process(text, output, Action::Convert, 2, false).map(|outcome| outcome.output)
}

#[test]
fn rejects_ambiguous_documents_before_any_overwrite() {
    for text in [
        "a: 1\na: 2",
        "nest: {a: 1, 'a': false}",
        "---\na: 1\n---\na: 2",
        "nested:\n  21: hi",
        "true: x",
        "[a, b]: 10",
        "x: .nan",
        "x: -.Inf",
        "x: !private yes",
        "{date: null, value: 1.00000000000000001}",
        "n: 1111111111111111111111111111111111111111111111111111111111",
    ] {
        assert!(convert(text, Format::Json).is_err(), "{text}");
    }
    for text in [
        r#"{"a":true,"\u0061":false}"#,
        "[1,]",
        "{} {}",
        "18446744073709551616",
        "-9223372036854775809",
        "1e-555",
    ] {
        assert!(convert(text, Format::Yaml).is_err(), "{text}");
    }
}

#[test]
fn preserves_key_order_strings_and_integer_ranges() {
    let original = r#"{"z":18446744073709551615,"a":-9223372036854775808,"种类":[true,"true",null,"null","a\nb","\ud83d\udc36"],"1":"0xFF"}"#;
    let yaml = process(original, Format::Yaml, Action::Convert, 4, false).unwrap();
    let json = process(&yaml.output, Format::Json, Action::Convert, 4, true).unwrap();
    assert_eq!(json.output, original.replace("\\ud83d\\udc36", "🐶"));
    assert_eq!(
        process(
            "'true': 0.00025\n'false': -5.30e-1",
            Format::Json,
            Action::Convert,
            2,
            true
        )
        .unwrap()
        .output,
        r#"{"true":0.00025,"false":-0.53}"#
    );
}

#[test]
fn formats_in_place_and_keeps_yaml_comments() {
    for indent in [2, 4, 8] {
        let json = process("{\"a\":1}", Format::Json, Action::Format, indent, false).unwrap();
        assert_eq!(
            json.output,
            format!("{{\n{}\"a\": 1\n}}", " ".repeat(indent))
        );
        let yaml = process(
            "a:\n  b:  42 # keep\n",
            Format::Yaml,
            Action::Format,
            indent,
            true,
        )
        .unwrap();
        assert!(
            yaml.output
                .contains(&format!("\n{}b: 42", " ".repeat(indent)))
        );
        assert!(yaml.output.contains("# keep"));
    }
    let compact = process("{ \"a\": [1, 2] }", Format::Json, Action::Format, 2, true).unwrap();
    assert_eq!(compact.output, r#"{"a":[1,2]}"#);
    let error = process("a = 1", Format::Json, Action::Format, 2, false).unwrap_err();
    assert_eq!(error.key(), "document.format_unsupported");
    assert_eq!(error.arg("source"), Some("TOML"));
}

#[test]
fn validates_without_converting_and_reports_positions() {
    assert_eq!(
        process(r#"{"a":1}"#, Format::Yaml, Action::Validate, 2, false)
            .unwrap()
            .output,
        ""
    );
    let duplicate = process(
        "{\n  \"a\": 1,\n  \"a\": 2\n}",
        Format::Yaml,
        Action::Validate,
        2,
        false,
    )
    .unwrap_err();
    assert_eq!(duplicate.key(), "document.duplicate");
    assert_eq!(duplicate.arg("line"), Some("3"));
    let json = process("{\n  \"a\": \n}", Format::Yaml, Action::Validate, 2, false).unwrap_err();
    assert_eq!(json.key(), "document.json");
    assert_eq!(json.arg("line"), Some("3"));
    let toml = process("a = 1\nb = [\n", Format::Json, Action::Validate, 2, false).unwrap_err();
    assert_eq!(toml.key(), "document.toml_syntax");
    assert!(toml.arg("line").is_some());
}

#[test]
fn toml_readback_ignores_only_key_order() {
    let source = r#"{"nested":{"b":1,"a":[1,2]},"name":"test"}"#;
    let value = parse(source, Format::Json, Format::Toml).unwrap();
    for (array, valid) in [("1,2", true), ("2,1", false), ("1,2.0", false)] {
        let toml = format!("name='test'\n[nested]\na=[{array}]\nb=1");
        assert_eq!(check_output(&toml, &value, Format::Toml).is_ok(), valid);
    }
}

#[test]
fn detects_input_format() {
    assert_eq!(
        process(r#"{"a":1}"#, Format::Yaml, Action::Convert, 2, false)
            .unwrap()
            .detected,
        Format::Json
    );
    assert_eq!(
        process("a: 1\n", Format::Json, Action::Convert, 2, false)
            .unwrap()
            .detected,
        Format::Yaml
    );
    assert_eq!(
        process("a = 1\n", Format::Json, Action::Convert, 2, false)
            .unwrap()
            .detected,
        Format::Toml
    );
    assert_eq!(
        process("[1,2]", Format::Yaml, Action::Convert, 2, false)
            .unwrap()
            .detected,
        Format::Json
    );
    assert_eq!(
        process("{a: 1}", Format::Json, Action::Convert, 2, false)
            .unwrap()
            .detected,
        Format::Yaml
    );
    assert_eq!(
        process("{\"a\": }", Format::Yaml, Action::Validate, 2, false)
            .unwrap_err()
            .key(),
        "document.json"
    );
    assert_eq!(
        process("a = ", Format::Json, Action::Validate, 2, false)
            .unwrap_err()
            .key(),
        "document.toml_syntax"
    );
}

#[test]
fn keeps_yaml_flow_sequences_out_of_json_errors() {
    for input in ["[foo, bar]", "[1, foo]", "[{a: 1}]", "{\"a\": foo}"] {
        let outcome = process(input, Format::Json, Action::Convert, 2, false).unwrap();
        assert_eq!(outcome.detected, Format::Yaml, "{input}");
    }
    assert_eq!(
        process("[1, foo]", Format::Json, Action::Validate, 2, false)
            .unwrap()
            .output,
        ""
    );
    assert_eq!(
        process("[1, 2", Format::Yaml, Action::Validate, 2, false)
            .unwrap_err()
            .key(),
        "document.json"
    );
}

#[test]
fn converts_between_all_formats() {
    let json = r#"{"name":"Casurea","count":2,"ratio":1.5,"enabled":true,"tags":["a","b"],"nested":{"empty":"","text":"a & <b>"}}"#;
    let toml = convert(json, Format::Toml).unwrap();
    assert!(toml.contains("name = \"Casurea\""));
    assert!(toml.contains("count = 2"));
    assert!(toml.contains("ratio = 1.5"));
    assert_eq!(
        convert(&toml, Format::Json).unwrap(),
        r#"{
  "name": "Casurea",
  "count": 2,
  "ratio": 1.5,
  "enabled": true,
  "tags": [
    "a",
    "b"
  ],
  "nested": {
    "empty": "",
    "text": "a & <b>"
  }
}"#
    );
    let yaml = convert(json, Format::Yaml).unwrap();
    assert!(yaml.contains("name: Casurea"));
    assert!(convert(&yaml, Format::Toml).unwrap().contains("count = 2"));
    let nested_first = r#"{"nested":{"a":1},"name":"Casurea"}"#;
    let toml = convert(nested_first, Format::Toml).unwrap();
    assert!(toml.contains("name = \"Casurea\""));
    assert!(toml.contains("[nested]"));
    let yaml = "nested:\n  a: 1\nname: Casurea\n";
    let toml = convert(yaml, Format::Toml).unwrap();
    assert!(toml.contains("name = \"Casurea\""));
    assert!(toml.contains("[nested]"));
}

#[test]
fn rejects_lossy_toml_conversions_with_location() {
    let null = convert(r#"{"a":{"b":null}}"#, Format::Toml).unwrap_err();
    assert_eq!(null.key(), "document.null");
    assert_eq!(null.arg("source"), Some("JSON"));
    assert_eq!(null.arg("target"), Some("TOML"));
    assert_eq!(null.arg("path"), Some("root.a.b"));
    let big = convert(r#"{"a":18446744073709551615}"#, Format::Toml).unwrap_err();
    assert_eq!(big.key(), "document.integer");
    assert_eq!(big.arg("path"), Some("root.a"));
    let root = convert("[1,2]", Format::Toml).unwrap_err();
    assert_eq!(root.key(), "document.toml_root");
    let datetime = convert("when = 2026-01-02T03:04:05Z", Format::Json).unwrap_err();
    assert_eq!(datetime.key(), "document.datetime");
    assert_eq!(datetime.arg("source"), Some("TOML"));
    assert_eq!(datetime.arg("target"), Some("JSON"));
    assert_eq!(datetime.arg("path"), Some("root.when"));
}

#[test]
fn toml_keeps_mixed_arrays_and_nested_tables() {
    let text = "mixed = [1, \"two\", true]\n[server]\nport = 8080\n[[users]]\nname = \"a\"\n[[users]]\nname = \"b\"\n";
    let json = convert(text, Format::Json).unwrap();
    assert!(json.contains("\"mixed\": ["));
    assert!(json.contains("\"port\": 8080"));
    assert!(json.contains("\"users\": ["));
    let back = convert(&json, Format::Toml).unwrap();
    assert!(back.contains("mixed = ["));
    assert!(back.contains("\"two\""));
    assert!(back.contains("port = 8080"));
    assert!(back.contains("users"));
    assert_eq!(convert(&back, Format::Json).unwrap(), json);
}

#[test]
fn validates_decimal_spelling_before_rounding_and_separates_output_budget() {
    for input in [
        "[table]\nx = [1.00000000000000001]",
        "x = -1e-555",
        "x = 9223372036854775808",
    ] {
        assert_eq!(
            convert(input, Format::Json).unwrap_err().key(),
            "document.number"
        );
    }
    let json = convert("x = [+1_000.5, -0.025, 0xFF]", Format::Json).unwrap();
    assert!(json.contains("1000.5") && json.contains("-0.025") && json.contains("255"));
    let compact = format!("[\"{}\",0]", "a".repeat(MAX_BYTES - 6));
    let formatted = process(&compact, Format::Json, Action::Format, 8, false)
        .unwrap()
        .output;
    assert!(formatted.len() > MAX_BYTES);
    assert_eq!(
        convert(&formatted, Format::Yaml).unwrap_err().key(),
        "document.limit"
    );
}

#[test]
fn enforces_limits_and_rejects_empty_input() {
    let long = "a".repeat(MAX_BYTES + 1);
    assert_eq!(
        convert(&long, Format::Yaml).unwrap_err().key(),
        "document.limit"
    );
    let deep = format!("{}1{}", "[".repeat(60), "]".repeat(60));
    assert_eq!(
        convert(&deep, Format::Yaml).unwrap_err().key(),
        "document.limit"
    );
    assert_eq!(
        convert("   ", Format::Yaml).unwrap_err().key(),
        "tool.invalid"
    );
    assert_eq!(
        process("a = 1", Format::Json, Action::Convert, 3, false)
            .unwrap_err()
            .key(),
        "tool.invalid"
    );
}
