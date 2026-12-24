use super::{Issue, Jobs, TEXT_LIMIT, decode, encode, model, read, save};
use crate::{AppWindow, EditorBus, EditorLine, EditorMatch, EditorWindow, Tools};
use slint::{
    Color, ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, SharedString, StyledText,
};
use std::{cell::RefCell, collections::HashMap, fmt::Write, ops::Range, path::PathBuf, rc::Rc};

const LARGE_TEXT_BYTES: usize = 64 * 1024;
const LARGE_TEXT_LINES: usize = 4096;
const LARGE_LINE_BYTES: usize = 8 * 1024;
const EDIT_WINDOW_BYTES: usize = 64 * 1024;

struct LinesState {
    text: SharedString,
    starts: Vec<usize>,
    ink: Option<Color>,
    characters: usize,
    selection: Option<(usize, usize)>,
    force_full_update: bool,
    // 高亮文本按行缓存，避免滚动、重绘或布局测量时重复解析同一行
    styled: HashMap<usize, StyledText>,
}

struct Lines {
    state: RefCell<LinesState>,
    notify: ModelNotify,
}

impl Lines {
    fn new(text: SharedString, ink: Option<Color>) -> Self {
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

    fn reset_hint(&self) {
        self.state.borrow_mut().force_full_update = true;
    }

    fn characters(&self) -> i32 {
        self.state.borrow().characters.min(i32::MAX as usize) as i32
    }

    fn count_for(&self, text: SharedString, anchor: i32, cursor: i32) -> i32 {
        let ink = self.state.borrow().ink;
        self.update(text, ink, selection(anchor, cursor));
        self.characters()
    }

    fn ensure(&self, text: SharedString, current_selection: Option<(usize, usize)>) {
        let (ink, selection) = {
            let state = self.state.borrow();
            (state.ink, state.selection)
        };
        self.update(text, ink, current_selection.or(selection));
    }

    fn line_at(&self, offset: i32) -> i32 {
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

    fn window(&self, first_line: i32, visible_lines: i32, cursor: i32) -> EditorWindow {
        let state = self.state.borrow();
        text_window(
            &state.text,
            &state.starts,
            first_line,
            visible_lines,
            cursor,
        )
    }

    fn update(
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
        let starts = updated_line_starts(
            old_starts,
            &text,
            prefix,
            old_len,
            old_end_byte,
            new_end_byte,
            new_len as isize - old_len as isize,
        );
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
        let mut styled = HashMap::with_capacity(old_styled.len());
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

fn is_large_text(text: &str) -> bool {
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

fn clamp_char_start(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn clamp_char_end(text: &str, offset: usize) -> usize {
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

fn text_window(
    text: &str,
    starts: &[usize],
    first_line: i32,
    visible_lines: i32,
    cursor: i32,
) -> EditorWindow {
    let total = starts.len().max(1);
    let visible = usize::try_from(visible_lines.max(1)).unwrap_or(1);
    let mut view_first = clamped_line(first_line, total);
    let mut view_end = view_first.saturating_add(visible).min(total);
    if cursor >= 0 {
        let cursor = clamp_char_start(text, usize::try_from(cursor).unwrap_or_default());
        let cursor_line = line_containing(starts, cursor);
        if cursor_line < view_first || cursor_line >= view_end {
            view_first = cursor_line.saturating_sub(visible / 3);
            view_end = view_first.saturating_add(visible).min(total);
        }
    }
    let view_start = starts[view_first];
    let view_end = line_end(text, starts, view_end.saturating_sub(1)).min(text.len());
    let (start, end, first, last) = if view_end.saturating_sub(view_start) <= EDIT_WINDOW_BYTES {
        let mut first = view_first;
        let mut last = view_end.max(view_first + 1).min(total);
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
        start: start.min(i32::MAX as usize) as i32,
        end: end.min(i32::MAX as usize) as i32,
        first_line: first.min(i32::MAX as usize) as i32,
        last_line: last.min(i32::MAX as usize) as i32,
    }
}

fn byte_length(text: &str) -> i32 {
    text.len().min(i32::MAX as usize) as i32
}

fn text_slice(text: &str, start: i32, end: i32) -> SharedString {
    let start = snap_grapheme_boundary(
        text,
        usize::try_from(start.max(0)).unwrap_or_default(),
        false,
    );
    let end = snap_grapheme_boundary(
        text,
        usize::try_from(end.max(0)).unwrap_or(text.len()).max(start),
        true,
    );
    text[start..end].into()
}

fn splice_text(text: &str, start: i32, old_length: i32, replacement: &str) -> SharedString {
    let start = clamp_char_start(text, usize::try_from(start.max(0)).unwrap_or_default());
    let end = clamp_char_end(text, start.saturating_add(old_length.max(0) as usize));
    let mut output = String::with_capacity(
        text.len()
            .saturating_sub(end.saturating_sub(start))
            .saturating_add(replacement.len()),
    );
    output.push_str(&text[..start]);
    output.push_str(replacement);
    output.push_str(&text[end..]);
    output.into()
}

fn lines_for(
    models: &mut HashMap<SharedString, (Rc<Lines>, ModelRc<EditorLine>)>,
    slot: &SharedString,
    text: SharedString,
) -> Rc<Lines> {
    let lines = models
        .entry(slot.clone())
        .or_insert_with(|| {
            let lines = Rc::new(Lines::new(text.clone(), None));
            let model = ModelRc::new(lines.clone());
            (lines, model)
        })
        .0
        .clone();
    lines.ensure(text, None);
    lines
}

fn lines_for_selection(
    models: &mut HashMap<SharedString, (Rc<Lines>, ModelRc<EditorLine>)>,
    slot: &SharedString,
    text: SharedString,
    anchor: i32,
    cursor: i32,
) -> Rc<Lines> {
    let lines = models
        .entry(slot.clone())
        .or_insert_with(|| {
            let lines = Rc::new(Lines::new(text.clone(), None));
            let model = ModelRc::new(lines.clone());
            (lines, model)
        })
        .0
        .clone();
    lines.ensure(text, selection(anchor, cursor));
    lines
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' || (byte == b'\r' && text.as_bytes().get(i + 1) != Some(&b'\n')) {
            starts.push(i + 1);
        }
    }
    starts
}

fn snap_grapheme_boundary(text: &str, offset: usize, forward: bool) -> usize {
    use unicode_segmentation::UnicodeSegmentation;

    let offset = offset.min(text.len());
    if offset == 0 || offset == text.len() {
        return offset;
    }
    let mut previous = 0;
    for (index, _) in text.grapheme_indices(true) {
        if index == offset {
            return index;
        }
        if index > offset {
            return if forward { index } else { previous };
        }
        previous = index;
    }
    text.len()
}

fn updated_line_starts(
    mut old: Vec<usize>,
    text: &str,
    prefix: usize,
    old_len: usize,
    old_end: usize,
    new_end: usize,
    shift: isize,
) -> Vec<usize> {
    let mut changed = Vec::new();
    let bytes = text.as_bytes();
    let scan_start = prefix.saturating_sub(1);
    let scan_end = new_end.saturating_add(2).min(bytes.len());
    let old_scan_end = old_end.saturating_add(2).min(old_len);
    let keep = old.partition_point(|start| *start <= scan_start);
    let retained = old.partition_point(|start| *start <= old_scan_end);
    for (offset, byte) in bytes[scan_start..scan_end].iter().enumerate() {
        let index = scan_start + offset;
        if *byte == b'\n' || (*byte == b'\r' && bytes.get(index + 1) != Some(&b'\n')) {
            changed.push(index + 1);
        }
    }
    let changed_len = changed.len();
    old.splice(keep..retained, changed);
    for start in &mut old[keep + changed_len..] {
        if let Some(shifted) = start.checked_add_signed(shift) {
            *start = shifted;
        }
    }
    old.dedup();
    old
}

fn selection(anchor: i32, cursor: i32) -> Option<(usize, usize)> {
    Some((usize::try_from(anchor).ok()?, usize::try_from(cursor).ok()?))
}

fn full_edit_range(old: &str, new: &str) -> (usize, usize, usize) {
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let mut prefix = old_bytes
        .iter()
        .zip(new_bytes)
        .take_while(|(left, right)| left == right)
        .count();
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = old_bytes[prefix..]
        .iter()
        .rev()
        .zip(new_bytes[prefix..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    while suffix > 0
        && (!old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix))
    {
        suffix -= 1;
    }
    (prefix, old.len() - suffix, new.len() - suffix)
}

fn hinted_edit_range(
    old: &str,
    new: &str,
    previous: Option<(usize, usize)>,
    current: Option<(usize, usize)>,
) -> Option<(usize, usize, usize)> {
    let (old_anchor, old_cursor) = previous?;
    let (new_anchor, new_cursor) = current?;
    if old_anchor > old.len()
        || old_cursor > old.len()
        || new_anchor > new.len()
        || new_cursor > new.len()
        || !old.is_char_boundary(old_anchor)
        || !old.is_char_boundary(old_cursor)
        || !new.is_char_boundary(new_anchor)
        || !new.is_char_boundary(new_cursor)
    {
        return None;
    }
    let old_start = old_anchor.min(old_cursor);
    let old_end = old_anchor.max(old_cursor);
    if new_anchor != new_cursor {
        return None;
    }
    let (prefix, old_end, new_end) = if old_start != old_end {
        let inserted = new.len().checked_sub(old.len() - (old_end - old_start))?;
        let new_end = old_start.checked_add(inserted)?;
        if new_cursor != new_end {
            return None;
        }
        (old_start, old_end, new_end)
    } else if old_start == old_end {
        let changed = old.len().abs_diff(new.len());
        if new.len() >= old.len() {
            let new_end = old_start.checked_add(changed)?;
            if new_cursor != new_end {
                return None;
            }
            (old_start, old_start, new_end)
        } else if new_cursor.checked_add(changed) == Some(old_start) {
            (new_cursor, old_start, new_cursor)
        } else if new_cursor == old_start {
            (old_start, old_start.checked_add(changed)?, old_start)
        } else {
            return None;
        }
    } else {
        return None;
    };
    if old_end > old.len() || new_end > new.len() || old_end < prefix || new_end < prefix {
        return None;
    }
    if !old.is_char_boundary(prefix)
        || !old.is_char_boundary(old_end)
        || !new.is_char_boundary(prefix)
        || !new.is_char_boundary(new_end)
    {
        return None;
    }
    let old_tail = old.len() - old_end;
    let new_tail = new.len() - new_end;
    if old_tail != new_tail {
        return None;
    }
    // 字符串切片比较使用优化过的字节比较，同时准确排除批量替换等非局部改动
    if old[..prefix] != new[..prefix] || old[old_end..] != new[new_end..] {
        return None;
    }
    Some((prefix, old_end, new_end))
}

// 识别当前映射项的键，字符串内部与网址里的冒号不应被识别为分隔符
fn key_prefix(line: &str) -> &str {
    let body = line.trim_start_matches([' ', '\t', '{', '[', '-']);
    let rest = if let Some(delimiter @ ('"' | '\'')) = body.chars().next() {
        let mut escaped = false;
        let mut closing = None;
        for (i, ch) in body.char_indices().skip(1) {
            if !escaped && ch == delimiter {
                closing = Some(i + 1);
                break;
            }
            escaped = !escaped && ch == '\\';
        }
        let Some(end) = closing else { return "" };
        body[end..].trim_start()
    } else {
        if body.starts_with('#') {
            return "";
        }
        let Some(colon) = body.find(':') else {
            return "";
        };
        if colon == 0
            || body[..colon].contains(['{', '}', '[', ']', ','])
            || body[colon + 1..].starts_with(|ch: char| !ch.is_whitespace())
        {
            return "";
        }
        &body[colon..]
    };
    if !rest.starts_with(':') {
        return "";
    }
    &line[..line.len() - rest.len()]
}

// 只记录键在原文中的字节范围，不为每个键复制前面所有内容
fn inline_keys(line: &str) -> Vec<Range<usize>> {
    const MAX_INLINE_BYTES: usize = 1024;
    const MAX_KEYS: usize = 24;
    if line.len() > MAX_INLINE_BYTES || !line.contains([',', '{']) {
        return Vec::new();
    }
    let mut keys = Vec::new();
    let mut quote = None;
    let mut chars = line.char_indices().peekable();
    let mut start = Some(0);
    while let Some((offset, ch)) = chars.next() {
        if let Some(pos) = start.take() {
            let body = line[pos..].trim_start_matches([' ', '\t', '-']);
            if !body.starts_with(['{', '[']) {
                let key = key_prefix(body).trim_end();
                if !key.is_empty() {
                    let begin = line.len() - body.len();
                    keys.push(begin..begin + key.len());
                    if keys.len() == MAX_KEYS {
                        break;
                    }
                }
            }
        }
        match (quote, ch) {
            (Some('"'), '\\') => {
                chars.next();
            }
            (Some('\''), '\'') if chars.next_if(|(_, c)| *c == '\'').is_some() => (),
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '{' | ',') => start = Some(offset + 1),
            (None, '#') if offset == 0 || line[..offset].ends_with(char::is_whitespace) => break,
            _ => (),
        }
    }
    keys
}

// 将用户输入作为字面值处理，保留首尾空白，避免把文档中的标记解释为样式或链接
fn literal(markup: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_ascii_punctuation() || c.is_ascii_whitespace() {
            let _ = write!(markup, "&#{};", c as u32);
        } else {
            markup.push(c);
        }
    }
}

fn highlight(line: &str, ink: Color) -> StyledText {
    let plain = || StyledText::from_plain_text(line);
    if line.len() > 4096 {
        return plain();
    }
    let mut keys = inline_keys(line);
    if keys.is_empty() {
        let key = key_prefix(line);
        if key.is_empty() {
            return plain();
        }
        keys.push(0..key.len());
    }
    let mut markup = String::new();
    let mut start = 0;
    for key in keys {
        literal(&mut markup, &line[start..key.start]);
        let _ = write!(
            markup,
            "<font color=\"#{:06x}\">**",
            ink.as_argb_encoded() & 0xffffff
        );
        literal(&mut markup, &line[key.clone()]);
        markup.push_str("**</font>");
        start = key.end;
    }
    literal(&mut markup, &line[start..]);
    StyledText::from_markdown(&markup).unwrap_or_else(|_| plain())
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

fn find(text: &str, needle: &str, offset: i32, backwards: bool) -> EditorMatch {
    let start = text.floor_char_boundary((offset.max(0) as usize).min(text.len()));
    let found = if needle.is_empty() {
        None
    } else if backwards {
        text[..start].rfind(needle).or_else(|| text.rfind(needle))
    } else {
        text[start..]
            .find(needle)
            .map(|i| start + i)
            .or_else(|| text.find(needle))
    };
    match found {
        Some(i) => EditorMatch {
            start: i as i32,
            end: (i + needle.len()) as i32,
        },
        None => EditorMatch { start: -1, end: -1 },
    }
}

pub(super) fn drop_file(app: &AppWindow, jobs: &Jobs, slot: &str, path: PathBuf) {
    let encoding = app.global::<EditorBus>().invoke_encoding(slot.into());
    let slot = slot.to_owned();
    jobs.run(
        &format!("editor-open:{slot}"),
        move |_| {
            let bytes = read(&path, TEXT_LIMIT)?;
            let data = if encoding == 0 {
                bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)
            } else {
                &bytes
            };
            let text = decode(data, encoding)?;
            if text.len() > TEXT_LIMIT {
                return Err(Issue::new("tool.limit"));
            }
            Ok(text)
        },
        move |app, result| match result {
            Ok(text) => app
                .global::<EditorBus>()
                .invoke_deliver(slot.into(), text.into()),
            Err(issue) => issue.show(app),
        },
    );
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let bus = app.global::<EditorBus>();
    let large_models = Rc::new(RefCell::new(
        HashMap::<SharedString, (SharedString, bool)>::new(),
    ));
    let line_models = Rc::new(RefCell::new(HashMap::<
        SharedString,
        (Rc<Lines>, ModelRc<EditorLine>),
    >::new()));
    let models = large_models;
    bus.on_large(move |slot, text| {
        let mut models = models.borrow_mut();
        if let Some((cached, large)) = models.get(&slot)
            && cached.as_str().as_ptr() == text.as_str().as_ptr()
        {
            return *large;
        }
        let large = is_large_text(&text);
        if models.len() >= 64 && !models.contains_key(&slot) {
            models.clear();
        }
        models.insert(slot, (text, large));
        large
    });
    bus.on_length(|text| byte_length(&text));
    bus.on_line_count(|text| line_starts(&text).len().min(i32::MAX as usize) as i32);
    let models = line_models.clone();
    bus.on_line_at(move |slot, text, offset| {
        let mut models = models.borrow_mut();
        lines_for(&mut models, &slot, text).line_at(offset)
    });
    let models = line_models.clone();
    bus.on_window(
        move |slot, text, first, visible, cursor, anchor, selection_cursor| {
            let mut models = models.borrow_mut();
            lines_for_selection(&mut models, &slot, text, anchor, selection_cursor)
                .window(first, visible, cursor)
        },
    );
    bus.on_splice(|text, start, old_length, replacement| {
        splice_text(&text, start, old_length, replacement.as_str())
    });
    bus.on_slice(|text, start, end| text_slice(&text, start, end));
    let character_models = line_models.clone();
    bus.on_characters(move |slot, text, anchor, cursor| {
        let mut models = character_models.borrow_mut();
        let (lines, _) = models
            .entry(slot)
            .or_insert_with(|| {
                let lines = Rc::new(Lines::new(text.clone(), None));
                let model = ModelRc::new(lines.clone());
                (lines, model)
            })
            .clone();
        drop(models);
        lines.count_for(text, anchor, cursor)
    });
    let line_models_for_reset = line_models.clone();
    bus.on_lines(move |slot, text, syntax, ink, anchor, cursor| {
        let mut models = line_models.borrow_mut();
        let (lines, model) = models
            .entry(slot)
            .or_insert_with(|| {
                let lines = Rc::new(Lines::new(text.clone(), None));
                let model = ModelRc::new(lines.clone());
                (lines, model)
            })
            .clone();
        drop(models);
        lines.update(text, syntax.then_some(ink), selection(anchor, cursor));
        model
    });
    bus.on_reset(move |slot| {
        if let Some((lines, _)) = line_models_for_reset.borrow().get(&slot) {
            lines.reset_hint();
        }
    });
    bus.on_find(|text, needle, offset, back| find(&text, &needle, offset, back));
    bus.on_allowed(|text, limit| text.len() <= limit.clamp(0, 8 * 1024 * 1024) as usize);
    let histories = Rc::new(RefCell::new(HashMap::<
        SharedString,
        super::editor_history::History,
    >::new()));
    let records = histories.clone();
    bus.on_record(move |slot, state| records.borrow_mut().entry(slot).or_default().record(state));
    let records = histories.clone();
    bus.on_observe_selection(move |slot, anchor, cursor| {
        records
            .borrow_mut()
            .entry(slot)
            .or_default()
            .observe_selection(anchor, cursor)
    });
    let records = histories.clone();
    let weak = app.as_weak();
    bus.on_replace(move |slot, state, start, end, replacement| {
        match records
            .borrow_mut()
            .entry(slot)
            .or_default()
            .replace(state, start, end, &replacement)
        {
            Ok(state) => model(vec![state]),
            Err(issue) => {
                if let Some(app) = weak.upgrade() {
                    issue.show(&app);
                }
                model(vec![])
            }
        }
    });
    let records = histories.clone();
    let weak = app.as_weak();
    bus.on_replace_selection(
        move |slot, state, start, end, replacement, anchor, cursor| match records
            .borrow_mut()
            .entry(slot)
            .or_default()
            .replace_with_selection(state, start, end, &replacement, anchor, cursor)
        {
            Ok(state) => model(vec![state]),
            Err(issue) => {
                if let Some(app) = weak.upgrade() {
                    issue.show(&app);
                }
                model(vec![])
            }
        },
    );
    bus.on_history(move |slot, state, redo| {
        model(
            histories
                .borrow_mut()
                .entry(slot)
                .or_default()
                .travel(state, redo)
                .into_iter()
                .collect(),
        )
    });
    let pending = Rc::new(RefCell::new(HashMap::new()));
    let slots = pending.clone();
    let weak = app.as_weak();
    bus.on_deliver(move |slot, value| {
        let Some(app) = weak.upgrade() else { return };
        slots.borrow_mut().insert(slot, value);
        let bus = app.global::<EditorBus>();
        bus.set_revision(bus.get_revision().wrapping_add(1));
    });
    // 读取后移交给对应编辑器，不在全局对象里保留用户文本
    bus.on_take(move |slot| model(pending.borrow_mut().remove(&slot).into_iter().collect()));
    let encodings = Rc::new(RefCell::new(HashMap::new()));
    let slots = encodings.clone();
    bus.on_encoding(move |slot| slots.borrow().get(&slot).copied().unwrap_or_default());
    let reads = jobs.clone();
    bus.on_invalidate(move |slot, encoding| {
        encodings.borrow_mut().insert(slot.clone(), encoding);
        reads.cancel(&format!("editor-open:{slot}"));
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    bus.on_open(move |slot, encoding| {
        if let Some(app) = weak.upgrade()
            && let Some(path) = rfd::FileDialog::new().pick_file()
        {
            app.global::<EditorBus>()
                .invoke_invalidate(slot.clone(), encoding);
            drop_file(&app, &reads, &slot, path);
        }
    });
    let writes = jobs.clone();
    bus.on_save(move |slot, text, encoding| {
        let Some(path) = rfd::FileDialog::new().save_file() else {
            return;
        };
        let text = text.to_string();
        writes.run(
            &format!("editor-save:{slot}"),
            move |token| {
                let data = encode(&text, encoding)?;
                token.check()?;
                save(&path, &data)
            },
            |app, result| match result {
                Ok(()) => app
                    .global::<Tools>()
                    .invoke_notice(super::tr(app, "editor.saved")),
                Err(issue) => issue.show(app),
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(
            hinted_edit_range(&prior, &unrelated, Some((300, 300)), Some((301, 301))).is_none()
        );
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
    fn compact_keys_ignore_quoted_punctuation_and_comments() {
        let text = r#"{"汉字":"🐶,{\"x\":1}","b":[{"c:d":true}]}"#;
        let keys: Vec<_> = inline_keys(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(keys, ["\"汉字\"", "\"b\"", "\"c:d\""]);
        let text = "map: {one: 'it''s, two: a', 二: true} # {comment: 1}";
        let keys: Vec<_> = inline_keys(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(keys, ["map", "one", "二"]);
    }
}
