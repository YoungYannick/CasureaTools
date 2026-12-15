use super::*;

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
        assert!(process(text, true, false, 2, false).is_err(), "{text}");
    }
    for text in [
        r#"{"a":true,"\u0061":false}"#,
        "[1,]",
        "{a: 1}",
        "{} {}",
        "18446744073709551616",
        "-9223372036854775809",
        "1e-555",
    ] {
        assert!(process(text, false, false, 2, false).is_err(), "{text}");
    }
}

#[test]
fn preserves_key_order_strings_and_integer_ranges() {
    let original = r#"{"z":18446744073709551615,"a":-9223372036854775808,"种类":[true,"true",null,"null","a\nb","\ud83d\udc36"],"1":"0xFF"}"#;
    let yaml = process(original, false, false, 4, false).unwrap();
    let json = process(&yaml, true, false, 4, true).unwrap();
    assert_eq!(json, original.replace("\\ud83d\\udc36", "🐶"));
    assert_eq!(
        process("'true': 0.00025\n'false': -5.30e-1", true, false, 2, true).unwrap(),
        r#"{"true":0.00025,"false":-0.53}"#
    );
}

#[test]
fn formats_in_place_and_keeps_yaml_comments() {
    for indent in [2, 4, 8] {
        let json = process("{\"a\":1}", false, true, indent, false).unwrap();
        assert_eq!(json, format!("{{\n{}\"a\": 1\n}}", " ".repeat(indent)));
        let yaml = process("a:\n  b:  42 # keep\n", true, true, indent, true).unwrap();
        assert!(yaml.contains(&format!("\n{}b: 42", " ".repeat(indent))));
        assert!(yaml.contains("# keep"));
    }
}
