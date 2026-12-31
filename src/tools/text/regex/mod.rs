mod engine;

use crate::services::jobs::Jobs;
use crate::tools::{Issue, model, tr};
use crate::{AppWindow, EditorBus, Regex, RegexMatch, Tools};
use engine::{Flags, RegexError, find_matches};
use slint::ComponentHandle;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

const JOB: &str = "regex";

fn error_text(app: &AppWindow, error: &Issue) -> String {
    if error.key() == "regex.syntax" {
        let reason = error
            .arg("reason")
            .map(|key| tr(app, key))
            .unwrap_or_default();
        tr(app, "regex.syntax")
            .to_string()
            .replace("{line}", error.arg("line").unwrap_or("1"))
            .replace("{column}", error.arg("column").unwrap_or("1"))
            .replace("{reason}", &reason)
    } else {
        tr(app, error.key()).to_string()
    }
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let generation = Arc::new(AtomicU64::new(0));
    let weak = app.as_weak();
    let queue = jobs.clone();
    let current = generation.clone();
    app.global::<Regex>().on_run(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Regex>();
        let pattern = ui.get_pattern().to_string();
        let text = ui.get_text().to_string();
        let flags = Flags {
            case_insensitive: ui.get_case_insensitive(),
            multi_line: ui.get_multi_line(),
            dot_matches_new_line: ui.get_dot_newline(),
            ignore_whitespace: ui.get_ignore_whitespace(),
        };
        let run_generation = current.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if pattern.is_empty() {
            queue.cancel(JOB);
            ui.set_busy(false);
            ui.set_stale(false);
            ui.set_matches(Default::default());
            ui.set_truncated(false);
            ui.set_error("".into());
            ui.set_copy_text("".into());
            return;
        }
        ui.set_busy(true);
        ui.set_stale(true);
        ui.set_error("".into());
        let done_generation = current.clone();
        queue.run_with_timeout(
            JOB,
            Duration::from_secs(10),
            move |token| {
                let outcome = find_matches(&pattern, flags, &text, &|| token.check().is_err())
                    .map_err(|error| match error {
                        RegexError::Syntax {
                            line,
                            column,
                            reason,
                        } => Issue::new("regex.syntax")
                            .with("line", line)
                            .with("column", column)
                            .with("reason", reason),
                        other => Issue::new(other.key()),
                    })?;
                if !outcome.within_group_limits() {
                    return Err(Issue::new("regex.too_many_groups"));
                }
                Ok(outcome)
            },
            move |app, result| {
                if done_generation.load(Ordering::Acquire) != run_generation {
                    return;
                }
                let ui = app.global::<Regex>();
                ui.set_busy(false);
                match result {
                    Ok(outcome) => {
                        let empty_label = tr(app, "regex.empty_match").to_string();
                        let unmatched_label = tr(app, "regex.unmatched_group").to_string();
                        let rows = outcome
                            .matches
                            .iter()
                            .map(|item| {
                                let display = if item.value.is_empty() {
                                    empty_label.clone()
                                } else {
                                    item.value.clone()
                                };
                                let groups = if item.groups.is_empty() {
                                    "—".to_string()
                                } else {
                                    item.groups
                                        .iter()
                                        .map(|group| {
                                            let label = match &group.name {
                                                Some(name) => name.clone(),
                                                None => group.index.to_string(),
                                            };
                                            let value = match &group.value {
                                                Some(value) if value.is_empty() => {
                                                    empty_label.clone()
                                                }
                                                Some(value) => value.clone(),
                                                None => unmatched_label.clone(),
                                            };
                                            format!("{label}: {value}")
                                        })
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                };
                                RegexMatch {
                                    index: item.index.to_string().into(),
                                    display: display.into(),
                                    raw: item.value.clone().into(),
                                    groups: groups.into(),
                                    start: item.start.to_string().into(),
                                    end: item.end.to_string().into(),
                                    position: format!("{}:{}", item.line, item.column).into(),
                                }
                            })
                            .collect();
                        let copy_text = outcome
                            .matches
                            .iter()
                            .map(|item| item.value.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.set_matches(model(rows));
                        ui.set_copy_text(copy_text.into());
                        ui.set_truncated(outcome.truncated);
                        ui.set_error("".into());
                        ui.set_stale(false);
                    }
                    Err(error) => {
                        ui.set_matches(Default::default());
                        ui.set_copy_text("".into());
                        ui.set_truncated(false);
                        ui.set_error(error_text(app, &error).into());
                        ui.set_stale(false);
                    }
                }
            },
        );
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    let current = generation.clone();
    app.global::<Regex>().on_cancel(move || {
        current.fetch_add(1, Ordering::AcqRel);
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Regex>();
        ui.set_busy(false);
        ui.set_stale(false);
        ui.set_matches(Default::default());
        ui.set_copy_text("".into());
        ui.set_truncated(false);
        ui.set_error("".into());
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    let current = generation.clone();
    app.global::<Regex>().on_clear(move || {
        current.fetch_add(1, Ordering::AcqRel);
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        app.global::<EditorBus>()
            .invoke_invalidate("regex-text".into(), 0);
        let ui = app.global::<Regex>();
        ui.set_pattern("".into());
        ui.set_text("".into());
        ui.set_case_insensitive(false);
        ui.set_multi_line(false);
        ui.set_dot_newline(false);
        ui.set_ignore_whitespace(false);
        ui.set_busy(false);
        ui.set_stale(false);
        ui.set_matches(Default::default());
        ui.set_copy_text("".into());
        ui.set_truncated(false);
        ui.set_error("".into());
        app.global::<Tools>().invoke_settings();
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    let current = generation.clone();
    app.global::<Regex>().on_invalidate(move || {
        current.fetch_add(1, Ordering::AcqRel);
        queue.cancel(JOB);
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Regex>();
        ui.set_busy(false);
        ui.set_stale(true);
        ui.set_error("".into());
        ui.set_truncated(false);
        ui.set_copy_text("".into());
    });
    let weak = app.as_weak();
    app.global::<Regex>().on_copy(move |text| {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Regex>();
            if !ui.get_busy() && !ui.get_stale() {
                app.global::<Tools>().invoke_copy(text);
            }
        }
    });
}
