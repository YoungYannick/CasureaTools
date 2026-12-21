use super::{Issue, TEXT_LIMIT};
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
    // 文本在编辑时写时复制，复用同一分配即可确认全文未变，避免逐字节比较大
    if current.len() > 128 {
        current.as_ptr() == next.as_ptr()
    } else {
        current == next
    }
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
    ) -> Result<EditorSnapshot, Issue> {
        let start = usize::try_from(start).map_err(|_| Issue::new("tool.invalid"))?;
        let end = usize::try_from(end).map_err(|_| Issue::new("tool.invalid"))?;
        let anchor = i32::try_from(start).map_err(|_| Issue::new("tool.limit"))?;
        let cursor = start
            .checked_add(replacement.len())
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| Issue::new("tool.limit"))?;
        self.replace_range(state, start, end, replacement, anchor, cursor)
    }

    pub fn replace_with_selection(
        &mut self,
        state: EditorSnapshot,
        start: i32,
        end: i32,
        replacement: &str,
        anchor: i32,
        cursor: i32,
    ) -> Result<EditorSnapshot, Issue> {
        let start = usize::try_from(start).map_err(|_| Issue::new("tool.invalid"))?;
        let end = usize::try_from(end).map_err(|_| Issue::new("tool.invalid"))?;
        self.replace_range(state, start, end, replacement, anchor, cursor)
    }

    fn replace_range(
        &mut self,
        state: EditorSnapshot,
        start: usize,
        end: usize,
        replacement: &str,
        anchor: i32,
        cursor: i32,
    ) -> Result<EditorSnapshot, Issue> {
        let text = state.text.as_str();
        let boundary =
            |offset| offset == text.len() || text.grapheme_indices(true).any(|(i, _)| i == offset);
        if start > end || end > text.len() || !boundary(start) || !boundary(end) {
            return Err(Issue::new("tool.invalid"));
        }
        if text.len() - (end - start) + replacement.len() > TEXT_LIMIT {
            return Err(Issue::new("tool.limit"));
        }
        let mut text = text.to_owned();
        text.replace_range(start..end, replacement);
        let boundary = |offset: i32| {
            usize::try_from(offset).ok().is_some_and(|offset| {
                offset <= text.len()
                    && (offset == text.len()
                        || text.grapheme_indices(true).any(|(i, _)| i == offset))
            })
        };
        if !boundary(anchor) || !boundary(cursor) {
            return Err(Issue::new("tool.invalid"));
        }
        self.record(state);
        let next = EditorSnapshot {
            text: text.into(),
            anchor,
            cursor,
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
            .replace(state("aß\r\n😀", 1, 3), 1, 3, "SS")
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
                anchor,
                cursor,
            )
            .unwrap();
        assert_eq!(after.text.as_str(), replacement);
        assert_eq!((after.anchor, after.cursor), (anchor, cursor));
        assert_eq!(history.travel(after.clone(), false).unwrap(), original);
        assert_eq!(history.travel(original, true).unwrap(), after);
        assert!(
            history
                .replace_with_selection(after.clone(), 0, 4, "x", 1, 999)
                .is_err()
        );
    }

    #[test]
    fn rejects_splitting_a_grapheme_or_crlf() {
        let mut history = History::default();
        let original = state("e\u{301}\r\n😀", 0, 0);
        for (start, end) in [(1, 3), (3, 4), (6, 8)] {
            assert!(history.replace(original.clone(), start, end, "x").is_err());
        }
    }

    #[test]
    fn undo_preserves_backward_selection_and_mixed_line_endings() {
        let original = state("one\rtwo\n三\r\n", 11, 0);
        let mut history = History::default();
        let after = history
            .replace(original.clone(), 0, 11, "ONE\rTWO\n三")
            .unwrap();
        let before = history.travel(after.clone(), false).unwrap();
        assert_eq!(before, original);
        assert_eq!(history.travel(before, true).unwrap(), after);
    }
}
