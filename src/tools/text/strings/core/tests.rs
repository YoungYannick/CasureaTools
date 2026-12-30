use super::*;

#[test]
fn dense_lines_and_distinct_words_fail_without_partial_results() {
    let dense = "\r\n".repeat(MAX_SORT_LINES + 1);
    assert_eq!(
        sort(&dense, 0, false, &|| Ok(())).unwrap_err().key(),
        "strings.sort_limit"
    );
    assert_eq!(lines(&dense).count(), MAX_SORT_LINES + 1);
    let words: String = (0..=MAX_DISTINCT)
        .map(|index| format!("w{index} "))
        .collect();
    assert_eq!(
        distribution(&words, true, false, || Ok(()))
            .unwrap_err()
            .key(),
        "strings.distinct_limit"
    );
}

fn converted(text: &str, index: usize) -> String {
    preview(text, None, Operation::Transform(index), true, || Ok(()))
        .unwrap()
        .replacement
}

fn sorted(text: &str, index: usize, ignore_case: bool) -> String {
    preview(text, None, Operation::Sort(index), ignore_case, || Ok(()))
        .unwrap()
        .replacement
}

#[test]
fn thirteen_transforms_match_the_contract() {
    assert_eq!(
        converted("hELLO NASA. nEXT API!", 0),
        "Hello nasa. Next api!"
    );
    assert_eq!(converted("ÄßAb 中文", 1), "äßab 中文");
    assert_eq!(converted("ÄßAb 中文", 2), "ÄSSAB 中文");
    assert_eq!(
        converted("hELLO NASA  中文 WORLD", 3),
        "Hello Nasa  中文 World"
    );
    for (index, expected) in [
        (4, "xmlHttpRequest"),
        (5, "XmlHttpRequest"),
        (6, "xml_http_request"),
        (7, "XML_HTTP_REQUEST"),
        (8, "xml-http-request"),
    ] {
        assert_eq!(converted("XMLHttpRequest", index), expected);
    }
    assert_eq!(converted("version2Value", 6), "version2_value");
    assert_eq!(converted("aB cD", 9), "Ab Cd");
    assert_eq!(converted("hello WORLD", 10), "Hello WORLD");
    assert_eq!(converted("Ab中2 C!d\r\nEF", 11), "aB中2 c!D\r\neF");
    assert_eq!(converted("Ab中2 C!d\r\nEF", 12), "Ab中2 C!d\r\nEf");
}

#[test]
fn naming_is_per_line_and_preserves_unicode_and_newline_sequences() {
    assert_eq!(
        converted("你好 XML HTTP2\r\nversion2Value\rABC\nX", 6),
        "你好_xml_http2\r\nversion2_value\rabc\nx"
    );
    assert_eq!(converted("Cafe\u{301}Value", 6), "cafe\u{301}_value");
    assert_eq!(
        converted("rock-and.roll snake_case", 5),
        "RockAndRollSnakeCase"
    );
    assert_eq!(
        converted("HTTPServer URLValue XML", 6),
        "http_server_url_value_xml"
    );
}

#[test]
fn non_naming_transforms_preserve_separators_and_do_not_normalize() {
    let text = "  e\u{301}, WORD!\t中文\r\n";
    assert_eq!(converted(text, 1), "  e\u{301}, word!\t中文\r\n");
    assert_eq!(converted(text, 2), "  E\u{301}, WORD!\t中文\r\n");
    assert_eq!(converted(text, 3), "  E\u{301}, Word!\t中文\r\n");
    assert_eq!(converted("123 中文! ßa", 10), "123 中文! SSa");
}

#[test]
fn unicode_titlecase_letters_participate_in_case_operations() {
    assert_eq!(converted("ǅabc", 10), "Ǆabc");
    assert_eq!(converted("ǅabc", 9), "ǆABC");
    assert_eq!(converted("ǅ中AB", 11), "ǆ中Ab");
    assert_eq!(converted("ǅ中AB", 12), "Ǆ中aB");
    assert_eq!(converted("aǅbc", 6), "a_ǆbc");
}

#[test]
fn selection_replaces_only_selected_bytes_and_expands_length_safely() {
    let text = "前ß后";
    let result = preview(text, Some(3..5), Operation::Transform(2), true, || Ok(())).unwrap();
    assert_eq!(result.range, 3..5);
    assert_eq!(result.replacement, "SS");
    let mut applied = text.to_owned();
    applied.replace_range(result.range, &result.replacement);
    assert_eq!(applied, "前SS后");
    assert!(preview(text, Some(3..3), Operation::Transform(2), true, || Ok(())).is_err());
}

#[test]
fn partial_line_selection_includes_touched_lines_but_not_next_line_start() {
    let text = "zebra\r\napple\nKEEP\rtail";
    let result = preview(text, Some(2..13), Operation::Sort(0), true, || Ok(())).unwrap();
    assert_eq!(result.range, 0..13);
    assert_eq!(result.replacement, "apple\r\nzebra\n");
    let next = preview(text, Some(8..14), Operation::Sort(4), true, || Ok(())).unwrap();
    assert_eq!(next.range, 7..18);
    assert_eq!(next.replacement, "KEEP\napple\r");
}

#[test]
fn all_sorts_are_stable_and_put_blank_lines_last() {
    let text = "b\nA\na\n \n\t\nB";
    assert_eq!(sorted(text, 0, true), "A\na\nb\nB\n \n\t");
    assert_eq!(sorted(text, 1, true), "b\nB\nA\na\n \n\t");
    assert_eq!(
        sorted("one Z!\ntwo a?\nthree A.\n  \n!!!", 2, true),
        "!!!\ntwo a?\nthree A.\none Z!\n  "
    );
    assert_eq!(
        sorted("one Z!\ntwo a?\nthree A.\n  \n!!!", 3, true),
        "one Z!\ntwo a?\nthree A.\n!!!\n  "
    );
    assert_eq!(sorted("a\nB\nA", 0, false), "A\nB\na");
}

#[test]
fn separators_and_trailing_newline_are_unchanged_by_sorting() {
    let text = "c\r\nb\ra\n";
    assert_eq!(sorted(text, 0, true), "a\r\nb\rc\n");
    assert_eq!(sorted(text, 4, true), "a\r\nb\rc\n");
    for text in ["", "\r\n", "a\r\n\n b\r", "a\n\n", "c\r\nb\ra"] {
        assert_eq!(sorted(&sorted(text, 4, false), 4, false), text);
    }
}

#[test]
fn grapheme_positions_match_crlf_and_complex_emoji() {
    let text = "A\r\n😀";
    assert_eq!(
        position(text, 0),
        Position {
            line: 1,
            column: 1,
            position: 1
        }
    );
    assert_eq!(
        position(text, 2),
        Position {
            line: 1,
            column: 2,
            position: 2
        }
    );
    assert_eq!(
        position(text, 3),
        Position {
            line: 2,
            column: 1,
            position: 3
        }
    );
    assert_eq!(
        position(text, 7),
        Position {
            line: 2,
            column: 2,
            position: 4
        }
    );
    let complex = "e\u{301}👩🏽‍💻\t";
    assert_eq!(statistics(complex, || Ok(())).unwrap().characters, 3);
    assert_eq!(position(complex, complex.len()).column, 4);
    assert_eq!(snap_range(complex, 1..4), 0..18);
    assert_eq!(snap_range(text, 2..3), 1..3);
    assert_eq!(
        snap_range(text, text.len()..text.len()),
        text.len()..text.len()
    );
    assert_eq!(snap_range(text, Range { start: 7, end: 0 }), 0..7);
}

#[test]
fn statistics_share_unicode_boundaries_with_distributions() {
    let empty = statistics("", || Ok(())).unwrap();
    assert_eq!(
        empty,
        Statistics {
            lines: 1,
            ..Default::default()
        }
    );
    let small = statistics("A\r\n😀", || Ok(())).unwrap();
    assert_eq!(small.characters, 3);
    assert_eq!(small.bytes, 7);
    assert_eq!(small.lines, 2);
    assert_eq!(small.non_whitespace, 2);
    let text = "Hello world! 你好。\r\n\t\rTail\n";
    let stats = statistics(text, || Ok(())).unwrap();
    assert_eq!(stats.sentences, 3);
    assert_eq!(stats.paragraphs, 2);
    assert_eq!(stats.lines, 4);
    assert_eq!(
        distribution(text, true, false, || Ok(()))
            .unwrap()
            .iter()
            .map(|v| v.count)
            .sum::<usize>(),
        stats.words
    );
    assert_eq!(
        distribution(text, false, false, || Ok(()))
            .unwrap()
            .iter()
            .map(|v| v.count)
            .sum::<usize>(),
        stats.characters
    );
}

#[test]
fn unicode_words_and_sentences_are_not_estimated_from_ascii_separators() {
    let text = "can't 32.3 汉字。下一句！尾段";
    let words = distribution(text, true, false, || Ok(())).unwrap();
    let stats = statistics(text, || Ok(())).unwrap();
    assert_eq!(stats.words, 9);
    assert_eq!(stats.sentences, 3);
    assert_eq!(words.iter().map(|row| row.count).sum::<usize>(), 9);
    assert!(words.iter().any(|row| row.content == "can't"));
    assert!(words.iter().any(|row| row.content == "32.3"));
    assert!(words.iter().any(|row| row.content == "汉"));
    assert!(words.iter().any(|row| row.content == "字"));
}

#[test]
fn distribution_merging_keeps_correct_denominator_and_deterministic_order() {
    let words = distribution("A a B b C", true, true, || Ok(())).unwrap();
    assert_eq!(
        words[0],
        Frequency {
            content: "a".into(),
            count: 2,
            share: 0.4
        }
    );
    assert_eq!(
        words[1],
        Frequency {
            content: "b".into(),
            count: 2,
            share: 0.4
        }
    );
    assert_eq!(
        words[2],
        Frequency {
            content: "c".into(),
            count: 1,
            share: 0.2
        }
    );
    let characters = distribution("A a\r\n", false, true, || Ok(())).unwrap();
    assert_eq!(
        characters[0],
        Frequency {
            content: "a".into(),
            count: 2,
            share: 0.5
        }
    );
    assert!(
        characters
            .iter()
            .any(|v| v.content == "\r\n" && v.count == 1)
    );
    assert!(
        distribution("", false, false, || Ok(()))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn cancellation_invalid_operation_and_output_limits_are_checked() {
    assert!(preview("hello", None, Operation::Transform(13), false, || Ok(())).is_err());
    assert!(preview("hello", None, Operation::Sort(5), false, || Ok(())).is_err());
    assert!(
        preview("hello", None, Operation::Transform(2), false, || Err(
            Issue::new("tool.cancelled")
        ))
        .is_err()
    );
    assert!(distribution("hello", true, false, || Err(Issue::new("tool.cancelled"))).is_err());
    assert!(statistics("hello", || Err(Issue::new("tool.cancelled"))).is_err());
    let too_long = "a".repeat(TEXT_LIMIT + 1);
    assert!(preview(&too_long, None, Operation::Transform(2), false, || Ok(())).is_err());
    let expands = "ﬃ".repeat(TEXT_LIMIT / 3);
    assert!(preview(&expands, None, Operation::Transform(2), false, || Ok(())).is_ok());
    let expands = "ΐ".repeat(TEXT_LIMIT / 2);
    assert!(preview(&expands, None, Operation::Transform(2), false, || Ok(())).is_err());
}
