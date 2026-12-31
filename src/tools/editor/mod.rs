use super::{Issue, Jobs, TEXT_LIMIT, clamp_text_limit, decode, encode, model, read, save};
use crate::{AppWindow, EditorBus, EditorLine, Tools};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

mod edit;
mod find;
mod highlight;
mod lines;

#[cfg(test)]
mod tests;

use edit::{
    byte_length, line_starts, lines_for, lines_for_selection, selection, splice_text, text_slice,
};
use find::find;
use lines::{Lines, is_large_text};

fn show_replace_error(app: &AppWindow, issue: Issue, limit_error: &str) {
    if issue.key() == "tool.limit" && !limit_error.is_empty() && limit_error != "tool.limit" {
        app.global::<Tools>().invoke_issue(limit_error.into());
        app.global::<Tools>()
            .invoke_notice(super::tr(app, limit_error));
    } else {
        issue.show(app);
    }
}

pub(crate) fn drop_file(app: &AppWindow, jobs: &Jobs, slot: &str, path: PathBuf) {
    let encoding = app.global::<EditorBus>().invoke_encoding(slot.into());
    let slot = slot.to_owned();
    jobs.run(
        &format!("editor-open:{slot}"),
        move |token| {
            token.check()?;
            let bytes = read(&path, TEXT_LIMIT)?;
            token.check()?;
            let data = if encoding == 0 {
                bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)
            } else {
                &bytes
            };
            let text = decode(data, encoding)?;
            token.check()?;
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
    bus.on_allowed(|text, limit| text.len() <= clamp_text_limit(limit));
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
    bus.on_replace(
        move |slot, state, start, end, replacement, limit, limit_error| match records
            .borrow_mut()
            .entry(slot)
            .or_default()
            .replace(state, start, end, &replacement, clamp_text_limit(limit))
        {
            Ok(state) => model(vec![state]),
            Err(issue) => {
                if let Some(app) = weak.upgrade() {
                    show_replace_error(&app, issue, limit_error.as_str());
                }
                model(vec![])
            }
        },
    );
    let records = histories.clone();
    let weak = app.as_weak();
    bus.on_replace_selection(
        move |slot, state, start, end, replacement, anchor, cursor, limit, limit_error| {
            match records
                .borrow_mut()
                .entry(slot)
                .or_default()
                .replace_with_selection(
                    state,
                    start,
                    end,
                    &replacement,
                    (anchor, cursor),
                    clamp_text_limit(limit),
                ) {
                Ok(state) => model(vec![state]),
                Err(issue) => {
                    if let Some(app) = weak.upgrade() {
                        show_replace_error(&app, issue, limit_error.as_str());
                    }
                    model(vec![])
                }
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
            && let Some(path) = rfd::FileDialog::new()
                .set_title(super::tr(&app, "tool.open").as_str())
                .pick_file()
        {
            app.global::<EditorBus>()
                .invoke_invalidate(slot.clone(), encoding);
            drop_file(&app, &reads, &slot, path);
        }
    });
    let weak = app.as_weak();
    let writes = jobs.clone();
    bus.on_save(move |slot, text, encoding| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title(super::tr(&app, "tool.save").as_str())
            .save_file()
        else {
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
