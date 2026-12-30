use super::lines::{Lines, clamp_char_end, clamp_char_start};
use crate::EditorLine;
use slint::{ModelRc, SharedString};
use std::collections::HashMap;
use std::rc::Rc;

pub(super) fn byte_length(text: &str) -> i32 {
    text.len().min(i32::MAX as usize) as i32
}

pub(super) fn text_slice(text: &str, start: i32, end: i32) -> SharedString {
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

pub(super) fn splice_text(
    text: &str,
    start: i32,
    old_length: i32,
    replacement: &str,
) -> SharedString {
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

pub(super) fn lines_for(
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

pub(super) fn lines_for_selection(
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

pub(super) fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' || (byte == b'\r' && text.as_bytes().get(i + 1) != Some(&b'\n')) {
            starts.push(i + 1);
        }
    }
    starts
}

pub(super) fn snap_grapheme_boundary(text: &str, offset: usize, forward: bool) -> usize {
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
    if forward { text.len() } else { previous }
}

pub(super) fn updated_line_starts(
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

pub(super) fn selection(anchor: i32, cursor: i32) -> Option<(usize, usize)> {
    Some((usize::try_from(anchor).ok()?, usize::try_from(cursor).ok()?))
}

pub(super) fn full_edit_range(old: &str, new: &str) -> (usize, usize, usize) {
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

pub(super) fn hinted_edit_range(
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
