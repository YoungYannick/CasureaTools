use super::edit::{
    hinted_edit_range, line_starts, snap_grapheme_boundary, splice_text, text_slice,
};
use super::find::find;
use super::highlight::{inline_keys, key_prefix};
use super::lines::{
    EDIT_WINDOW_BYTES, LARGE_LINE_BYTES, LARGE_TEXT_BYTES, LARGE_TEXT_LINES, Lines, is_large_text,
    text_window,
};
use slint::{Color, Model};

#[test]
fn search_uses_utf8_offsets_and_wraps() {
    let text = "汉🐶A🐶";
    assert_eq!(find(text, "🐶", 0, false).start, 3);
    assert_eq!(find(text, "🐶", 7, false).start, 8);
    assert_eq!(find(text, "🐶", 12, false).start, 3);
    assert_eq!(find(text, "🐶", 3, true).start, 8);
    assert_eq!(find(text, "dog", 0, false).start, -1);
}

#[test]
fn slices_keep_the_final_grapheme_when_start_is_inside_it() {
    for ending in ["e\u{301}", "🐶", "👨‍👩‍👧‍👦", "\r\n"] {
        let text = format!("前{ending}");
        let start = "前".len();
        for offset in start + 1..text.len() {
            assert_eq!(snap_grapheme_boundary(&text, offset, false), start);
            assert_eq!(snap_grapheme_boundary(&text, offset, true), text.len());
            assert_eq!(text_slice(&text, offset as i32, text.len() as i32), ending);
        }
    }
}

#[test]
fn numbering_and_quoted_keys_keep_the_input() {
    let lines = Lines::new(
        "  \"a:b\": 1\r\n\n\rname: ok\n".into(),
        Some(Color::default()),
    );
    assert_eq!(lines.row_count(), 5);
    assert_eq!(key_prefix(&lines.row_data(0).unwrap().text), "  \"a:b\"");
    assert_eq!(key_prefix(&lines.row_data(3).unwrap().text), "name");
    assert_eq!(lines.row_data(4).unwrap().text, "");
    assert_eq!(key_prefix("https://sample"), "");
}

#[test]
fn line_model_updates_changed_rows_and_line_count_in_place() {
    let model = Lines::new("甲\n乙".into(), None);
    assert_eq!(model.row_count(), 2);
    assert_eq!(model.characters(), 3);
    assert_eq!(model.row_data(0).unwrap().text, "甲");
    model.update("丙\n乙".into(), None, None);
    assert_eq!(model.row_count(), 2);
    assert_eq!(model.characters(), 3);
    assert_eq!(model.row_data(0).unwrap().text, "丙");
    model.update("丙\n乙\n丁".into(), None, None);
    assert_eq!(model.row_count(), 3);
    assert_eq!(model.characters(), 5);
    assert_eq!(model.row_data(2).unwrap().text, "丁");
    model.update("甲🐶\n乙".into(), None, None);
    assert_eq!(model.characters(), 4);
    let state = model.state.borrow();
    assert_eq!(state.starts, line_starts(&state.text));
}

#[test]
fn hinted_edits_cover_insert_delete_replace_and_reject_unrelated_changes() {
    let old = "甲\r\n🐶乙";
    let start = "甲\r\n".len();
    let inserted = "甲\r\n🐶🐶乙".to_owned();
    assert_eq!(
        hinted_edit_range(
            old,
            &inserted,
            Some((start, start)),
            Some((start + "🐶".len(), start + "🐶".len()))
        ),
        Some((start, start, start + "🐶".len()))
    );

    let cursor = start + "🐶".len();
    let deleted = "甲\r\n乙";
    assert_eq!(
        hinted_edit_range(old, deleted, Some((cursor, cursor)), Some((start, start))),
        Some((start, cursor, start))
    );

    let replaced = "甲\r\n狗乙";
    assert_eq!(
        hinted_edit_range(
            old,
            replaced,
            Some((start, cursor)),
            Some((start + "狗".len(), start + "狗".len()))
        ),
        Some((start, cursor, start + "狗".len()))
    );

    let prior = format!("{}cursor", "a".repeat(300));
    let unrelated = format!("Z{}cursor", "a".repeat(300));
    assert!(hinted_edit_range(&prior, &unrelated, Some((300, 300)), Some((301, 301))).is_none());
}

#[test]
fn long_text_updates_keep_line_starts_and_character_count_exact() {
    let old = format!("head\r\n{}尾", "line\n".repeat(2_000));
    let end = old.len();
    let model = Lines::new(old.clone().into(), None);
    model.update(old.clone().into(), None, Some((end as usize, end as usize)));
    let next = format!("{old}🐶");
    model.update(next.clone().into(), None, Some((next.len(), next.len())));
    let state = model.state.borrow();
    assert_eq!(state.starts, line_starts(&next));
    assert_eq!(state.characters, next.chars().count());
    assert_eq!(state.text.as_str(), next);
}

#[test]
fn inserting_and_deleting_lf_after_cr_keeps_line_starts_exact() {
    let model = Lines::new("甲\r乙".into(), None);
    model.update("甲\r\n乙".into(), None, None);
    assert_eq!(model.state.borrow().starts, vec![0, 5]);

    model.update("甲\r乙".into(), None, None);
    assert_eq!(model.state.borrow().starts, vec![0, 4]);
}

#[test]
fn large_text_thresholds_are_disabled_by_any_single_limit() {
    let mut exact_total = String::new();
    for _ in 0..LARGE_TEXT_BYTES / LARGE_LINE_BYTES {
        exact_total.push_str(&"a".repeat(LARGE_LINE_BYTES - 1));
        exact_total.push('\n');
    }
    assert_eq!(exact_total.len(), LARGE_TEXT_BYTES);
    assert!(!is_large_text(&exact_total));
    assert!(is_large_text(&format!("{exact_total}a")));

    let lines = "a\n".repeat(LARGE_TEXT_LINES - 1);
    assert!(!is_large_text(&lines));
    assert!(is_large_text(&"a\n".repeat(LARGE_TEXT_LINES)));

    assert!(!is_large_text(&"a".repeat(LARGE_LINE_BYTES)));
    assert!(is_large_text(&"a".repeat(LARGE_LINE_BYTES + 1)));
}

#[test]
fn windows_stay_on_utf8_grapheme_and_crlf_boundaries() {
    let text = format!(
        "{}🐶e\u{301}\r\n{}",
        "甲".repeat(25_000),
        "乙".repeat(25_000)
    );
    let starts = line_starts(&text);
    let window = text_window(&text, &starts, 0, 10, -1);
    assert!(window.text.len() <= EDIT_WINDOW_BYTES);
    assert!(window.start <= window.end);
    assert!(text.is_char_boundary(window.start as usize));
    assert!(text.is_char_boundary(window.end as usize));
    assert!(!window.text.starts_with('\n'));
    assert!(!window.text.ends_with('\r'));
    assert_eq!(
        window.text.as_str(),
        &text[window.start as usize..window.end as usize]
    );
}

#[test]
fn editing_a_window_and_merging_preserves_every_byte_outside_it() {
    let text = format!(
        "开头\r\n{}中间{}结尾\r\n末尾",
        "甲".repeat(20_000),
        "🐶".repeat(20_000)
    );
    let starts = line_starts(&text);
    let window = text_window(&text, &starts, 0, 10, -1);
    let replacement = window.text.replace("甲", "狗");
    let merged = splice_text(
        &text,
        window.start,
        window.end - window.start,
        replacement.as_str(),
    );
    assert!(merged.starts_with(&text[..window.start as usize]));
    assert!(merged.ends_with(&text[window.end as usize..]));
    assert!(merged.contains("狗"));
}

#[test]
fn window_never_exceeds_limit_for_a_single_long_line() {
    let text = "🐶".repeat(40_000);
    let starts = line_starts(&text);
    let window = text_window(&text, &starts, 0, 10, 6);
    assert!(window.text.len() <= EDIT_WINDOW_BYTES);
    assert_eq!(window.start, 0);
    assert!(window.end < text.len() as i32);
    assert!(text.is_char_boundary(window.end as usize));
}

#[test]
fn multi_line_windows_keep_the_byte_budget_at_every_scroll_position() {
    let text = format!("{}\r\n", "甲".repeat(99)).repeat(2_000);
    let starts = line_starts(&text);
    for first in [0, 1, 100, 1_000, 1_990] {
        let window = text_window(&text, &starts, first, 10, -1);
        assert!(!window.text.is_empty());
        assert!(window.text.len() <= EDIT_WINDOW_BYTES);
        assert!(window.first_line <= first);
        assert!(window.last_line >= first + 10);
        assert_eq!(
            window.text.as_str(),
            &text[window.start as usize..window.end as usize]
        );
    }
}

#[test]
fn oversized_grapheme_is_explicitly_blocked_without_splitting_or_hiding_empty_documents() {
    let text = format!("a{}", "\u{301}".repeat(EDIT_WINDOW_BYTES / 2));
    let window = text_window(&text, &line_starts(&text), 0, 10, -1);
    assert!(window.blocked);
    assert!(window.text.is_empty());
    assert_eq!((window.start, window.end), (0, 0));

    let text = format!("a{}", "\u{301}".repeat((EDIT_WINDOW_BYTES - 1) / 2));
    let window = text_window(&text, &line_starts(&text), 0, 10, -1);
    assert!(!window.blocked);
    assert_eq!(window.text.as_str(), text);
    assert!(window.text.len() <= EDIT_WINDOW_BYTES);

    let window = text_window("", &[0], 0, 10, -1);
    assert!(!window.blocked);
    assert!(window.text.is_empty());
    assert_eq!((window.start, window.end), (0, 0));
}

#[test]
fn compact_keys_ignore_quoted_punctuation_and_comments() {
    let text = r#"{"汉字":"🐶,{\"x\":1}","b":[{"c:d":true}]}"#;
    let keys: Vec<_> = inline_keys(text).into_iter().map(|r| &text[r]).collect();
    assert_eq!(keys, ["\"汉字\"", "\"b\"", "\"c:d\""]);
    let text = "map: {one: 'it''s, two: a', 二: true} # {comment: 1}";
    let keys: Vec<_> = inline_keys(text).into_iter().map(|r| &text[r]).collect();
    assert_eq!(keys, ["map", "one", "二"]);
}
