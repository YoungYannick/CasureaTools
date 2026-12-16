use super::{Issue, TEXT_LIMIT};
use crate::EditorSnapshot;
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;

// 所有用户编辑与程序替换共用一份历史，替换事务不丢弃先前的输入记录
#[derive(Default)]
pub(super) struct History {
    current: EditorSnapshot,
    undo: VecDeque<EditorSnapshot>,
    redo: Vec<EditorSnapshot>,
    bytes: usize,
}

impl History {
    pub fn observe(&mut self, state: EditorSnapshot) {
        if self.current.text == state.text {
            self.current = state;
        }
    }

    pub fn record(&mut self, state: EditorSnapshot) {
        if self.current.text != state.text {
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
        let text = state.text.as_str();
        let boundary =
            |offset| offset == text.len() || text.grapheme_indices(true).any(|(i, _)| i == offset);
        if start > end || end > text.len() || !boundary(start) || !boundary(end) {
            return Err(Issue::new("tool.invalid"));
        }
        if text.len() - (end - start) + replacement.len() > TEXT_LIMIT {
            return Err(Issue::new("tool.limit"));
        }
        self.record(state.clone());
        let mut text = text.to_owned();
        text.replace_range(start..end, replacement);
        let next = EditorSnapshot {
            text: text.into(),
            anchor: start as i32,
            cursor: (start + replacement.len()) as i32,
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
