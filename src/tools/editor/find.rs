use crate::EditorMatch;

pub(super) fn find(text: &str, needle: &str, offset: i32, backwards: bool) -> EditorMatch {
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
