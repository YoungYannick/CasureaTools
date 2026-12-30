use super::edit::{
    full_edit_range, hinted_edit_range, line_starts, selection, snap_grapheme_boundary,
    updated_line_starts,
};
use super::highlight::highlight;
use crate::{EditorLine, EditorWindow};
use slint::{Color, Model, ModelNotify, ModelTracker, SharedString, StyledText};
use std::cell::RefCell;
use std::collections::HashMap;

pub(super) const LARGE_TEXT_BYTES: usize = 64 * 1024;
pub(super) const LARGE_TEXT_LINES: usize = 4096;
pub(super) const LARGE_LINE_BYTES: usize = 8 * 1024;
pub(super) const EDIT_WINDOW_BYTES: usize = 64 * 1024;

pub(super) struct LinesState {
    pub(super) text: SharedString,
    pub(super) starts: Vec<usize>,
    ink: Option<Color>,
    pub(super) characters: usize,
    selection: Option<(usize, usize)>,
    force_full_update: bool,
    // 高亮文本按行缓存，避免滚动、重绘或布局测量时重复解析同一行
    styled: HashMap<usize, StyledText>,
}

pub(super) struct Lines {
    pub(super) state: RefCell<LinesState>,
    notify: ModelNotify,
}

impl Lines {
    pub(super) fn new(text: SharedString, ink: Option<Color>) -> Self {
        let characters = text.chars().count();
        let starts = line_starts(&text);
        Self {
            state: RefCell::new(LinesState {
                starts,
                text,
                ink,
                characters,
                selection: None,
                force_full_update: false,
                styled: HashMap::new(),
            }),
            notify: ModelNotify::default(),
        }
    }

    pub(super) fn reset_hint(&self) {
        self.state.borrow_mut().force_full_update = true;
    }

    pub(super) fn characters(&self) -> i32 {
        self.state.borrow().characters.min(i32::MAX as usize) as i32
    }

    pub(super) fn count_for(&self, text: SharedString, anchor: i32, cursor: i32) -> i32 {
        let ink = self.state.borrow().ink;
        self.update(text, ink, selection(anchor, cursor));
        self.characters()
    }

    pub(super) fn ensure(&self, text: SharedString, current_selection: Option<(usize, usize)>) {
        let (ink, selection) = {
            let state = self.state.borrow();
            (state.ink, state.selection)
        };
        self.update(text, ink, current_selection.or(selection));
    }

    pub(super) fn line_at(&self, offset: i32) -> i32 {
        let state = self.state.borrow();
        let offset = usize::try_from(offset)
            .unwrap_or_default()
            .min(state.text.len());
        state
            .starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
            .min(i32::MAX as usize) as i32
    }

    pub(super) fn window(&self, first_line: i32, visible_lines: i32, cursor: i32) -> EditorWindow {
        let state = self.state.borrow();
        text_window(
            &state.text,
            &state.starts,
            first_line,
            visible_lines,
            cursor,
        )
    }

    pub(super) fn update(
        &self,
        text: SharedString,
        ink: Option<Color>,
        current_selection: Option<(usize, usize)>,
    ) {
        let mut state = self.state.borrow_mut();
        let same_text = state.text.as_str().as_ptr() == text.as_str().as_ptr();
        if same_text && state.ink == ink {
            state.selection = current_selection;
            return;
        }
        let old_count = state.starts.len();
        let style_changed = state.ink != ink;
        if same_text {
            state.ink = ink;
            state.selection = current_selection;
            state.styled.clear();
            drop(state);
            for row in 0..old_count {
                self.notify.row_changed(row);
            }
            return;
        }
        let old_starts = std::mem::take(&mut state.starts);
        let old_characters = state.characters;
        let old_text = std::mem::replace(&mut state.text, text.clone());
        let old_len = old_text.len();
        let new_len = text.len();
        let (prefix, old_end_byte, new_end_byte) = if state.force_full_update {
            state.force_full_update = false;
            full_edit_range(&old_text, &text)
        } else {
            hinted_edit_range(&old_text, &text, state.selection, current_selection)
                .unwrap_or_else(|| full_edit_range(&old_text, &text))
        };
        let characters = old_characters - old_text[prefix..old_end_byte].chars().count()
            + text[prefix..new_end_byte].chars().count();
        let first = old_starts
            .partition_point(|start| *start <= prefix)
            .saturating_sub(1)
            .min(old_count.saturating_sub(1));
        let old_end = old_starts
            .partition_point(|start| *start <= old_end_byte)
            .saturating_sub(1)
            .min(old_count.saturating_sub(1));
        let mut starts = updated_line_starts(
            old_starts,
            &text,
            prefix,
            old_len,
            old_end_byte,
            new_end_byte,
            new_len as isize - old_len as isize,
        );
        // 大文本显著缩短后释放可重建的行索引，不在日常逐字编辑时反复收缩
        if starts.capacity() > LARGE_TEXT_LINES
            && starts.capacity() > starts.len().saturating_mul(4)
        {
            starts.shrink_to_fit();
        }
        let new_end = starts
            .partition_point(|start| *start <= new_end_byte)
            .saturating_sub(1)
            .min(if style_changed {
                0
            } else {
                starts.len().saturating_sub(1)
            });
        let line_shift = new_end as isize - old_end as isize;
        let old_styled = std::mem::take(&mut state.styled);
        let cache_capacity = if style_changed {
            0
        } else {
            old_styled.len().min(starts.len())
        };
        let mut styled = HashMap::with_capacity(cache_capacity);
        if !style_changed {
            for (index, value) in old_styled {
                if index < first {
                    styled.insert(index, value);
                } else if index > old_end
                    && let Some(shifted) = index.checked_add_signed(line_shift)
                    && shifted < starts.len()
                {
                    styled.insert(shifted, value);
                }
            }
        }
        let new_count = starts.len();
        state.starts = starts;
        state.ink = ink;
        state.characters = characters;
        state.selection = current_selection;
        state.styled = styled;
        drop(state);
        if style_changed {
            self.notify.reset();
        } else {
            let old_region = old_end - first + 1;
            let new_region = new_end - first + 1;
            let common = old_region.min(new_region);
            for row in first..first + common {
                self.notify.row_changed(row);
            }
            if new_region > old_region {
                self.notify
                    .row_added(first + old_region, new_region - old_region);
            } else if old_region > new_region {
                self.notify
                    .row_removed(first + new_region, old_region - new_region);
            }
            if old_count == new_count && old_region == new_region && common == 0 {
                self.notify
                    .row_changed(first.min(new_count.saturating_sub(1)));
            }
        }
    }
}

fn text_is_large(text: &str, starts: &[usize]) -> bool {
    if text.len() > LARGE_TEXT_BYTES || starts.len() > LARGE_TEXT_LINES {
        return true;
    }
    starts.iter().enumerate().any(|(index, start)| {
        let end = starts.get(index + 1).copied().unwrap_or(text.len());
        end.saturating_sub(*start) > LARGE_LINE_BYTES
    })
}

pub(super) fn is_large_text(text: &str) -> bool {
    if text.len() > LARGE_TEXT_BYTES {
        return true;
    }
    text_is_large(text, &line_starts(text))
}

fn line_end(text: &str, starts: &[usize], index: usize) -> usize {
    starts.get(index + 1).copied().unwrap_or(text.len())
}

fn clamped_line(first_line: i32, total: usize) -> usize {
    usize::try_from(first_line.max(0))
        .unwrap_or_default()
        .min(total.saturating_sub(1))
}

pub(super) fn clamp_char_start(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

pub(super) fn clamp_char_end(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset < text.len() && !text.is_char_boundary(offset) {
        offset += 1;
    }
    offset
}

fn avoid_crlf_split(text: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    if start > 0 && start < bytes.len() && bytes[start - 1] == b'\r' && bytes[start] == b'\n' {
        start = start.saturating_sub(1);
    }
    if end > 0 && end < bytes.len() && bytes[end - 1] == b'\r' && bytes[end] == b'\n' {
        end = end.saturating_add(1).min(bytes.len());
    }
    (start, end)
}

fn line_containing(starts: &[usize], offset: usize) -> usize {
    starts
        .partition_point(|start| *start <= offset)
        .saturating_sub(1)
}

pub(super) fn text_window(
    text: &str,
    starts: &[usize],
    first_line: i32,
    visible_lines: i32,
    cursor: i32,
) -> EditorWindow {
    let total = starts.len().max(1);
    let visible = usize::try_from(visible_lines.max(1)).unwrap_or(1);
    let mut view_first = clamped_line(first_line, total);
    let mut view_last = view_first.saturating_add(visible).min(total);
    if cursor >= 0 {
        let cursor = clamp_char_start(text, usize::try_from(cursor).unwrap_or_default());
        let cursor_line = line_containing(starts, cursor);
        if cursor_line < view_first || cursor_line >= view_last {
            view_first = cursor_line.saturating_sub(visible / 3);
            view_last = view_first.saturating_add(visible).min(total);
        }
    }
    let view_start = starts[view_first];
    let view_end = line_end(text, starts, view_last.saturating_sub(1)).min(text.len());
    let (start, end, first, last) = if view_end.saturating_sub(view_start) <= EDIT_WINDOW_BYTES {
        let mut first = view_first;
        let mut last = view_last.max(view_first + 1).min(total);
        loop {
            let mut expanded = false;
            if first > 0
                && line_end(text, starts, last.saturating_sub(1)) - starts[first - 1]
                    <= EDIT_WINDOW_BYTES
            {
                first -= 1;
                expanded = true;
            }
            if last < total && line_end(text, starts, last) - starts[first] <= EDIT_WINDOW_BYTES {
                last += 1;
                expanded = true;
            }
            if !expanded {
                break;
            }
        }
        (starts[first], line_end(text, starts, last - 1), first, last)
    } else {
        let focus = cursor
            .try_into()
            .ok()
            .filter(|offset: &usize| *offset >= view_start && *offset <= view_end)
            .unwrap_or(view_start);
        let mut start = focus.saturating_sub(EDIT_WINDOW_BYTES / 2).max(view_start);
        let mut end = start.saturating_add(EDIT_WINDOW_BYTES).min(view_end);
        if end == view_end && end.saturating_sub(start) < EDIT_WINDOW_BYTES {
            start = end.saturating_sub(EDIT_WINDOW_BYTES).max(view_start);
        }
        start = snap_grapheme_boundary(text, start, false);
        end = snap_grapheme_boundary(text, end, true);
        let range = avoid_crlf_split(text, start, end);
        let mut start = range.0;
        let mut end = range.1;
        if end.saturating_sub(start) > EDIT_WINDOW_BYTES {
            end = snap_grapheme_boundary(text, start.saturating_add(EDIT_WINDOW_BYTES), false);
            if end > start
                && end < text.len()
                && text.as_bytes()[end - 1] == b'\r'
                && text.as_bytes()[end] == b'\n'
            {
                end -= 1;
            }
        }
        start = start.min(end);
        let first = line_containing(starts, start);
        let last = starts
            .partition_point(|value| *value < end.max(start + 1))
            .clamp(first + 1, total);
        (start, end, first, last)
    };
    EditorWindow {
        text: text[start..end].into(),
        blocked: start == end && view_start < view_end,
        start: start.min(i32::MAX as usize) as i32,
        end: end.min(i32::MAX as usize) as i32,
        first_line: first.min(i32::MAX as usize) as i32,
        last_line: last.min(i32::MAX as usize) as i32,
    }
}

impl Model for Lines {
    type Data = EditorLine;
    fn row_count(&self) -> usize {
        self.state.borrow().starts.len()
    }
    fn row_data(&self, index: usize) -> Option<EditorLine> {
        let mut state = self.state.borrow_mut();
        let start = *state.starts.get(index)?;
        let end = state
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(state.text.len());
        let line = state.text[start..end]
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        let styled = if let Some(cached) = state.styled.get(&index) {
            cached.clone()
        } else {
            let value = state
                .ink
                .map(|ink| highlight(&line, ink))
                .unwrap_or_default();
            if state.styled.len() >= 512 {
                state.styled.clear();
            }
            state.styled.insert(index, value.clone());
            value
        };
        Some(EditorLine {
            text: if state.starts.len() == 1 {
                state.text.clone()
            } else {
                line.into()
            },
            styled,
        })
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortening_large_text_releases_derived_line_and_style_capacity() {
        let lines = Lines::new("\n".repeat(LARGE_TEXT_LINES * 4).into(), None);
        for row in 0..512 {
            assert!(lines.row_data(row).is_some());
        }
        {
            let state = lines.state.borrow();
            assert!(state.starts.capacity() > LARGE_TEXT_LINES);
            assert!(state.styled.capacity() > 1);
        }
        lines.update("只剩一行".into(), None, None);
        assert_eq!(lines.row_count(), 1);
        assert_eq!(lines.row_data(0).unwrap().text, "只剩一行");
        let state = lines.state.borrow();
        assert_eq!(state.starts, [0]);
        assert!(state.starts.capacity() <= LARGE_TEXT_LINES);
        assert!(state.styled.capacity() <= 3);
    }
}
