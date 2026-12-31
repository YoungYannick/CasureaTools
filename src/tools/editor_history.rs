use super::Issue;
#[cfg(test)]
use super::TEXT_LIMIT;
use crate::EditorSnapshot;
use slint::SharedString;
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;

fn same_text(current: &SharedString, next: &SharedString) -> bool {
    let current = current.as_str();
    let next = next.as_str();
    if current.len() != next.len() {
        return false;
    }
    // 共享分配直接确认；业务回写可能重新分配同文，仍须比较内容以免生成空撤销。
    current.as_ptr() == next.as_ptr() || current == next
}

// 所有用户编辑与程序替换共用一份历史，替换事务不丢弃先前的输入记录
#[derive(Default)]
pub(super) struct History {
    current: EditorSnapshot,
    undo: VecDeque<EditorSnapshot>,
    redo: Vec<EditorSnapshot>,
    bytes: usize,
}

impl History {
    pub fn observe_selection(&mut self, anchor: i32, cursor: i32) {
        self.current.anchor = anchor;
        self.current.cursor = cursor;
    }

    pub fn record(&mut self, state: EditorSnapshot) {
        if !same_text(&self.current.text, &state.text) {
            self.bytes += self.current.text.len();
            self.undo.push_back(self.current.clone());
            self.redo.clear();
            while self.undo.len() > 128 || self.bytes > 32 * 1024 * 1024 {
                if let Some(old) = self.undo.pop_front() {
                    self.bytes -= old.text.len();
                } else {
                    break;
                }
            }
        }
        self.current = state;
    }

    pub fn replace(
        &mut self,
        state: EditorSnapshot,
        start: i32,
        end: i32,
        replacement: &str,
        limit: usize,
    ) -> Result<EditorSnapshot, Issue> {
        let start = usize::try_from(start).map_err(|_| Issue::new("tool.invalid"))?;
        let end = usize::try_from(end).map_err(|_| Issue::new("tool.invalid"))?;
        let anchor = i32::try_from(start).map_err(|_| Issue::new("tool.limit"))?;
        let cursor = start
            .checked_add(replacement.len())
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| Issue::new("tool.limit"))?;
        self.replace_range(state, start, end, replacement, (anchor, cursor), limit)
    }

    pub fn replace_with_selection(
        &mut self,
        state: EditorSnapshot,
        start: i32,
        end: i32,
        replacement: &str,
        selection: (i32, i32),
        limit: usize,
    ) -> Result<EditorSnapshot, Issue> {
        let start = usize::try_from(start).map_err(|_| Issue::new("tool.invalid"))?;
        let end = usize::try_from(end).map_err(|_| Issue::new("tool.invalid"))?;
        self.replace_range(state, start, end, replacement, selection, limit)
    }

    fn replace_range(
        &mut self,
        state: EditorSnapshot,
        start: usize,
        end: usize,
        replacement: &str,
        selection: (i32, i32),
        limit: usize,
    ) -> Result<EditorSnapshot, Issue> {
        let text = state.text.as_str();
        let boundary =
            |offset| offset == text.len() || text.grapheme_indices(true).any(|(i, _)| i == offset);
        if start > end || end > text.len() || !boundary(start) || !boundary(end) {
            return Err(Issue::new("tool.invalid"));
        }
        if text.len() - (end - start) + replacement.len() > limit {
            return Err(Issue::new("tool.limit"));
        }
        // 同文替换复用原分配，只更新选区，不占用撤销预算或清掉重做
        let text = if &text[start..end] == replacement {
            state.text.clone()
        } else {
            let mut text = text.to_owned();
            text.replace_range(start..end, replacement);
            text.into()
        };
        let (anchor, cursor) = selection;
        let anchor = usize::try_from(anchor).map_err(|_| Issue::new("tool.invalid"))?;
        let cursor = usize::try_from(cursor).map_err(|_| Issue::new("tool.invalid"))?;
        if anchor > text.len() || cursor > text.len() {
            return Err(Issue::new("tool.invalid"));
        }
        // 插入组合符或连接符可能与两侧形成新字素，新选区向外归整并保留方向
        let low = anchor.min(cursor);
        let high = anchor.max(cursor);
        let mut first = 0;
        let mut last = text.len();
        for (offset, _) in text.grapheme_indices(true) {
            if offset <= low {
                first = offset;
            }
            if offset >= high {
                last = offset;
                break;
            }
        }
        let (anchor, cursor) = if anchor == cursor {
            (last, last)
        } else if anchor < cursor {
            (first, last)
        } else {
            (last, first)
        };
        self.record(state);
        let next = EditorSnapshot {
            text,
            anchor: anchor as i32,
            cursor: cursor as i32,
        };
        self.record(next.clone());
        Ok(next)
    }

    pub fn travel(&mut self, state: EditorSnapshot, redo: bool) -> Option<EditorSnapshot> {
        self.record(state);
        let next = if redo {
            let next = self.redo.pop()?;
            self.bytes += self.current.text.len();
            self.undo.push_back(self.current.clone());
            next
        } else {
            let next = self.undo.pop_back()?;
            self.bytes -= next.text.len();
            self.redo.push(self.current.clone());
            next
        };
        self.current = next.clone();
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str, anchor: i32, cursor: i32) -> EditorSnapshot {
        EditorSnapshot {
            text: text.into(),
            anchor,
            cursor,
        }
    }

    #[test]
    fn replacement_is_one_transaction_and_keeps_typing_history() {
        let mut history = History::default();
        history.record(state("aß\r\n😀", 1, 3));
        let after = history
            .replace(state("aß\r\n😀", 1, 3), 1, 3, "SS", TEXT_LIMIT)
            .unwrap();
        assert_eq!(after.text, "aSS\r\n😀");
        assert_eq!((after.anchor, after.cursor), (1, 3));
        let before = history.travel(after, false).unwrap();
        assert_eq!(before.text, "aß\r\n😀");
        assert_eq!((before.anchor, before.cursor), (1, 3));
        let after = history.travel(before, true).unwrap();
        assert_eq!(after.text, "aSS\r\n😀");
        let before = history.travel(after, false).unwrap();
        assert_eq!(history.travel(before, false).unwrap().text, "");
    }

    #[test]
    fn cursor_updates_and_unchanged_large_snapshots_do_not_scan_or_record_full_text() {
        let text = SharedString::from("长文本".repeat(4096));
        let snapshot = EditorSnapshot {
            text: text.clone(),
            anchor: 0,
            cursor: 0,
        };
        let mut history = History::default();
        history.record(snapshot);
        history.undo.clear();
        history.bytes = 0;
        history.observe_selection(12, 24);
        assert_eq!((history.current.anchor, history.current.cursor), (12, 24));
        history.record(EditorSnapshot {
            text: text.clone(),
            anchor: 30,
            cursor: 30,
        });
        assert!(history.undo.is_empty());
        assert_eq!(
            history.current.text.as_str().as_ptr(),
            text.as_str().as_ptr()
        );
    }

    #[test]
    fn reallocated_large_snapshots_keep_undo_redo_and_budget() {
        let original = "original".repeat(1024);
        let edited = format!("{original}Z");
        let mut history = History::default();
        history.record(state(&original, 0, 0));
        let last = state(&edited, edited.len() as i32, edited.len() as i32);
        history.record(last.clone());
        let reallocated = state(&edited, last.anchor, last.cursor);
        assert_ne!(
            last.text.as_str().as_ptr(),
            reallocated.text.as_str().as_ptr()
        );
        let budget = history.bytes;
        history.record(reallocated.clone());
        assert_eq!(history.undo.len(), 2);
        assert_eq!(history.bytes, budget);
        let before = history.travel(reallocated, false).unwrap();
        assert_eq!(before.text.as_str(), original.as_str());
        let budget = history.bytes;
        history.record(state(&original, before.anchor, before.cursor));
        assert_eq!(history.redo.len(), 1);
        assert_eq!(history.bytes, budget);
        let after = history
            .travel(state(&original, before.anchor, before.cursor), true)
            .unwrap();
        assert_eq!(after.text.as_str(), edited.as_str());
    }

    #[test]
    fn unchanged_large_replacement_keeps_redo_and_undo_budget() {
        let original = EditorSnapshot {
            text: "line ".repeat(256).into(),
            anchor: 0,
            cursor: 4,
        };
        let mut history = History::default();
        let changed = history
            .replace(original.clone(), 0, 4, "LINE", TEXT_LIMIT)
            .unwrap();
        let before = history.travel(changed.clone(), false).unwrap();
        let undo_len = history.undo.len();
        let bytes = history.bytes;
        let after = history.replace(before, 0, 4, "line", TEXT_LIMIT).unwrap();
        assert_eq!(after, original);
        assert_eq!(history.undo.len(), undo_len);
        assert_eq!(history.bytes, bytes);
        assert_eq!(history.travel(after, true).unwrap(), changed);
    }

    #[test]
    fn explicit_selection_can_stay_inside_a_wider_replacement() {
        let mut history = History::default();
        let original = state(":::: tabs\n::: tab-item\n\n:::\n::::", 0, 0);
        let replacement = ":::::: tabs\n::::: tab-item\n:::: tabs\n新内容\n::::\n:::::\n::::::";
        let anchor = replacement.find("新内容").unwrap() as i32;
        let cursor = anchor + "新内容".len() as i32;
        let after = history
            .replace_with_selection(
                original.clone(),
                0,
                original.text.len() as i32,
                replacement,
                (anchor, cursor),
                TEXT_LIMIT,
            )
            .unwrap();
        assert_eq!(after.text.as_str(), replacement);
        assert_eq!((after.anchor, after.cursor), (anchor, cursor));
        assert_eq!(history.travel(after.clone(), false).unwrap(), original);
        assert_eq!(history.travel(original, true).unwrap(), after);
        assert!(
            history
                .replace_with_selection(after.clone(), 0, 4, "x", (1, 999), TEXT_LIMIT)
                .is_err()
        );
    }

    #[test]
    fn rejects_splitting_a_grapheme_or_crlf() {
        let mut history = History::default();
        let original = state("e\u{301}\r\n😀", 0, 0);
        for (start, end) in [(1, 3), (3, 4), (6, 8)] {
            assert!(
                history
                    .replace(original.clone(), start, end, "x", TEXT_LIMIT)
                    .is_err()
            );
        }
    }

    #[test]
    fn replacement_allows_new_graphemes_to_join_adjacent_text() {
        for (original, at, replacement, expected) in [
            ("a", 1, "\u{301}", "a\u{301}"),
            ("👩", 0, "👨\u{200d}", "👨‍👩"),
            ("👨", 4, "\u{200d}👩", "👨‍👩"),
            ("\n", 0, "\r", "\r\n"),
        ] {
            let mut history = History::default();
            let before = state(original, at, at);
            let after = history
                .replace(before.clone(), at, at, replacement, TEXT_LIMIT)
                .unwrap();
            assert_eq!(after.text, expected);
            assert_eq!((after.anchor, after.cursor), (0, expected.len() as i32));
            assert_eq!(history.travel(after.clone(), false).unwrap(), before);
            assert_eq!(history.travel(before, true).unwrap(), after);
        }
    }

    #[test]
    fn explicit_new_selection_snaps_outward_and_preserves_its_direction() {
        for (original, at, replacement, anchor, cursor, expected) in [
            ("a", 1, "\u{301}", 1, 2, "a\u{301}"),
            ("👩", 0, "👨\u{200d}", 4, 7, "👨‍👩"),
            ("👨", 4, "\u{200d}👩", 4, 7, "👨‍👩"),
            ("\n", 0, "\r", 0, 1, "\r\n"),
        ] {
            for (anchor, cursor, expected_selection) in [
                (anchor, cursor, (0, expected.len() as i32)),
                (cursor, anchor, (expected.len() as i32, 0)),
                (
                    cursor,
                    cursor,
                    (expected.len() as i32, expected.len() as i32),
                ),
            ] {
                let mut history = History::default();
                let after = history
                    .replace_with_selection(
                        state(original, at, at),
                        at,
                        at,
                        replacement,
                        (anchor, cursor),
                        TEXT_LIMIT,
                    )
                    .unwrap();
                assert_eq!(after.text, expected);
                assert_eq!((after.anchor, after.cursor), expected_selection);
            }
        }
        let mut history = History::default();
        for (anchor, cursor) in [(-1, 0), (0, -1), (0, 4), (4, 0)] {
            assert!(
                history
                    .replace_with_selection(
                        state("a", 1, 1),
                        1,
                        1,
                        "\u{301}",
                        (anchor, cursor),
                        TEXT_LIMIT
                    )
                    .is_err()
            );
            assert!(history.undo.is_empty());
            assert!(history.redo.is_empty());
            assert_eq!(history.current.text, "");
        }
    }

    #[test]
    fn undo_preserves_backward_selection_and_mixed_line_endings() {
        let original = state("one\rtwo\n三\r\n", 11, 0);
        let mut history = History::default();
        let after = history
            .replace(original.clone(), 0, 11, "ONE\rTWO\n三", TEXT_LIMIT)
            .unwrap();
        let before = history.travel(after.clone(), false).unwrap();
        assert_eq!(before, original);
        assert_eq!(history.travel(before, true).unwrap(), after);
    }

    #[test]
    fn replacement_budget_uses_caller_limit() {
        let mut history = History::default();
        let initial = state("", 0, 0);
        assert_eq!(
            history
                .replace(initial.clone(), 0, 0, "12345678", 8)
                .unwrap()
                .text,
            "12345678"
        );
        assert!(history.replace(initial, 0, 0, "123456789", 8).is_err());
    }

    #[test]
    fn replacement_budget_can_exceed_default_text_limit() {
        let replacement = "a".repeat(TEXT_LIMIT + 1);
        let mut history = History::default();
        let after = history
            .replace(state("", 0, 0), 0, 0, &replacement, 8 * 1024 * 1024)
            .unwrap();
        assert_eq!(after.text.len(), replacement.len());
    }
}
