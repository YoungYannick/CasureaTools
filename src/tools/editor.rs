use super::{Issue, Jobs, TEXT_LIMIT, decode, encode, model, read, save};
use crate::{AppWindow, EditorBus, EditorLine, EditorMatch, Tools};
use slint::{
    Color, ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, SharedString, StyledText,
};
use std::{cell::RefCell, collections::HashMap, fmt::Write, ops::Range, path::PathBuf, rc::Rc};

struct LinesState {
    text: SharedString,
    starts: Vec<usize>,
    ink: Option<Color>,
    characters: usize,
}

struct Lines {
    state: RefCell<LinesState>,
    notify: ModelNotify,
}

impl Lines {
    fn new(text: SharedString, ink: Option<Color>) -> Self {
        let characters = text.chars().count();
        Self {
            state: RefCell::new(LinesState {
                starts: line_starts(&text),
                text,
                ink,
                characters,
            }),
            notify: ModelNotify::default(),
        }
    }

    fn characters(&self) -> i32 {
        self.state.borrow().characters.min(i32::MAX as usize) as i32
    }

    fn count_for(&self, text: SharedString) -> i32 {
        let ink = self.state.borrow().ink;
        self.update(text, ink);
        self.characters()
    }

    fn update(&self, text: SharedString, ink: Option<Color>) {
        let mut state = self.state.borrow_mut();
        let same_text = state.text.as_str().as_ptr() == text.as_str().as_ptr();
        if same_text && state.ink == ink {
            return;
        }
        let old_count = state.starts.len();
        let style_changed = state.ink != ink;
        if same_text {
            state.ink = ink;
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
        let old_bytes = old_text.as_bytes();
        let new_bytes = text.as_bytes();
        let mut prefix = old_bytes
            .iter()
            .zip(new_bytes)
            .take_while(|(left, right)| left == right)
            .count();
        while prefix > 0 && (!old_text.is_char_boundary(prefix) || !text.is_char_boundary(prefix)) {
            prefix -= 1;
        }
        let mut suffix = old_bytes[prefix..]
            .iter()
            .rev()
            .zip(new_bytes[prefix..].iter().rev())
            .take_while(|(left, right)| left == right)
            .count();
        while suffix > 0
            && (!old_text.is_char_boundary(old_len - suffix)
                || !text.is_char_boundary(new_len - suffix))
        {
            suffix -= 1;
        }
        let characters = old_characters - old_text[prefix..old_len - suffix].chars().count()
            + text[prefix..new_len - suffix].chars().count();
        let starts = updated_line_starts(
            &old_starts,
            &text,
            prefix,
            old_len.saturating_sub(suffix),
            new_len.saturating_sub(suffix),
            new_len as isize - old_len as isize,
        );
        let first = old_starts
            .partition_point(|start| *start <= prefix)
            .saturating_sub(1)
            .min(starts.len().saturating_sub(1));
        let new_end = starts
            .partition_point(|start| *start <= new_len.saturating_sub(suffix))
            .saturating_sub(1)
            .min(if style_changed {
                0
            } else {
                starts.len().saturating_sub(1)
            });
        let new_count = starts.len();
        state.starts = starts;
        state.ink = ink;
        state.characters = characters;
        drop(state);
        if style_changed {
            self.notify.reset();
        } else if old_count != new_count {
            self.notify.row_removed(first, old_count - first);
            self.notify.row_added(first, new_count - first);
        } else {
            let first = first.min(new_end);
            for row in first..=new_end {
                self.notify.row_changed(row);
            }
        }
    }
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

fn updated_line_starts(
    old: &[usize],
    text: &str,
    prefix: usize,
    old_end: usize,
    new_end: usize,
    shift: isize,
) -> Vec<usize> {
    let keep = old.partition_point(|start| *start <= prefix);
    let retained = old.partition_point(|start| *start <= old_end);
    let mut starts = old[..keep].to_vec();
    let bytes = text.as_bytes();
    for (offset, byte) in bytes[prefix..new_end].iter().enumerate() {
        let index = prefix + offset;
        if *byte == b'\n' || (*byte == b'\r' && bytes.get(index + 1) != Some(&b'\n')) {
            starts.push(index + 1);
        }
    }
    starts.extend(
        old[retained..]
            .iter()
            .filter_map(|start| start.checked_add_signed(shift)),
    );
    starts.dedup();
    starts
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
            write!(markup, "&#{};", c as u32).unwrap();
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
        write!(
            markup,
            "<font color=\"#{:06x}\">**",
            ink.as_argb_encoded() & 0xffffff
        )
        .unwrap();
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
        let state = self.state.borrow();
        let start = *state.starts.get(index)?;
        let end = state
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(state.text.len());
        let line = state.text[start..end].trim_end_matches(['\r', '\n']);
        Some(EditorLine {
            text: if state.starts.len() == 1 {
                state.text.clone()
            } else {
                line.into()
            },
            styled: state
                .ink
                .map(|ink| highlight(line, ink))
                .unwrap_or_default(),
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
    let line_models = Rc::new(RefCell::new(HashMap::<
        SharedString,
        (Rc<Lines>, ModelRc<EditorLine>),
    >::new()));
    let character_models = line_models.clone();
    bus.on_characters(move |slot, text| {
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
        lines.count_for(text)
    });
    bus.on_lines(move |slot, text, syntax, ink| {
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
        lines.update(text, syntax.then_some(ink));
        model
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
        model.update("丙\n乙".into(), None);
        assert_eq!(model.row_count(), 2);
        assert_eq!(model.characters(), 3);
        assert_eq!(model.row_data(0).unwrap().text, "丙");
        model.update("丙\n乙\n丁".into(), None);
        assert_eq!(model.row_count(), 3);
        assert_eq!(model.characters(), 5);
        assert_eq!(model.row_data(2).unwrap().text, "丁");
        model.update("甲🐶\n乙".into(), None);
        assert_eq!(model.characters(), 4);
        let state = model.state.borrow();
        assert_eq!(state.starts, line_starts(&state.text));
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
