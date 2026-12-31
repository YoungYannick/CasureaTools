mod edit;
mod export;
mod images;
mod prepare;
mod svg;

#[cfg(test)]
mod tests;

use super::super::{Issue, Jobs, tr};
use crate::services::markdown::local_anchor;
use crate::services::markdown::parser;
use crate::services::{
    config::{LogLevel, MarkdownSettings},
    lock_unpoisoned,
};
use crate::{AppWindow, MarkdownEdit, MarkdownTool, Tools};
use parser::ViewState;
use slint::ComponentHandle;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use edit::{
    invalid_edit, preview_insertion, syntax_replacement, table_insertion, table_replacement,
    toggle_task_edit,
};
use export::{export, open_path};
use images::{ImageCache, clear_slint_image_cache, remote_url};
use prepare::{apply_prepared, prepare};

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 8192;
const MAX_IMAGE_PIXELS: u64 = 32_000_000;
const MAX_IMAGE_ALLOC: u64 = 128 * 1024 * 1024;
const MAX_DISPLAY_EDGE: u32 = 2048;
const MAX_IMAGES: usize = 32;
const MAX_IMAGE_CONCURRENCY: usize = 2;
const REMOTE_TIMEOUT: Duration = Duration::from_secs(15);
const REMOTE_REDIRECTS: usize = 4;
const TABLE_ROWS: usize = 256;
const TABLE_COLUMNS: usize = 64;
const TABLE_CELLS: usize = 16_384;
const MAX_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_UI_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct Session {
    base: Option<PathBuf>,
    remote_allowed: HashSet<String>,
    view: ViewState,
    cache: SharedImageCache,
}

impl Session {
    fn reset(&mut self, base: Option<PathBuf>) {
        self.base = base;
        self.remote_allowed = HashSet::new();
        self.view = ViewState::default();
        // 旧图片任务可能仍在结束，独立缓存避免它们把资源填回新会话
        self.cache = SharedImageCache::default();
    }
}

type SharedSession = Arc<Mutex<Session>>;
type SharedImageCache = Arc<Mutex<ImageCache>>;

fn clear_preview(app: &AppWindow) {
    let tool = app.global::<MarkdownTool>();
    tool.set_preview_current(false);
    tool.set_blocks(Default::default());
    tool.set_runs(Default::default());
    tool.set_ansi_line_starts(Default::default());
    tool.set_table_cells(Default::default());
    tool.set_tab_items(Default::default());
    clear_slint_image_cache();
}

fn reset_session(app: &AppWindow, session: &SharedSession, base: Option<PathBuf>) {
    let tool = app.global::<MarkdownTool>();
    tool.invoke_invalidate();
    lock_unpoisoned(session).reset(base);
    tool.set_target_anchor(Default::default());
    clear_preview(app);
}

fn request_render(app: &AppWindow, jobs: &Jobs, session: &SharedSession) {
    let tool = app.global::<MarkdownTool>();
    let source = tool.get_text().to_string();
    let forum = tool.get_forum();
    let ansi = tool.get_ansi();
    let revision = tool.get_revision();
    let snapshot = {
        let session = lock_unpoisoned(session);
        Session {
            base: session.base.clone(),
            remote_allowed: session.remote_allowed.clone(),
            view: ViewState {
                collapsed: session.view.collapsed.clone(),
                tabs: session.view.tabs.clone(),
            },
            cache: session.cache.clone(),
        }
    };
    tool.set_parsing(true);
    tool.set_issue(Default::default());
    let weak = app.as_weak();
    let reporter = jobs.clone();
    jobs.run(
        "markdown.preview",
        move |token| {
            token.check()?;
            let rendered = parser::parse(&source, forum, ansi, &snapshot.view)
                .map_err(|_| Issue::new("markdown.too_complex"))?;
            token.check()?;
            let prepared = prepare(rendered, &snapshot, || token.check().is_err());
            token.check()?;
            let reasons =
                lock_unpoisoned(&snapshot.cache).unreported_failures(&prepared.image_failures);
            if !reasons.is_empty() {
                reporter.log(
                    LogLevel::Warn,
                    "markdown.images.failed",
                    &[
                        ("count", &prepared.image_failures.len().to_string()),
                        ("reasons", &reasons.join(",")),
                    ],
                );
            }
            Ok(prepared)
        },
        move |_app, result| {
            let Some(app) = weak.upgrade() else { return };
            let tool = app.global::<MarkdownTool>();
            if tool.get_revision() != revision
                || tool.get_forum() != forum
                || tool.get_ansi() != ansi
            {
                return;
            }
            tool.set_parsing(false);
            match result {
                Ok(prepared) => {
                    apply_prepared(&app, prepared);
                    tool.set_preview_current(true);
                }
                Err(issue) => {
                    tool.set_preview_current(false);
                    tool.set_issue(issue.text(&app));
                }
            }
        },
    );
}

fn bump_and_render(app: &AppWindow, jobs: &Jobs, session: &SharedSession) {
    let tool = app.global::<MarkdownTool>();
    tool.set_preview_current(false);
    tool.set_revision(tool.get_revision().wrapping_add(1));
    tool.set_issue(Default::default());
    request_render(app, jobs, session);
}

pub(crate) fn install(app: &AppWindow, jobs: &Jobs, preferences: &MarkdownSettings) {
    let session = SharedSession::new(Mutex::new(Session::default()));
    let tool = app.global::<MarkdownTool>();
    tool.set_view(preferences.view as i32);
    tool.set_forum(preferences.forum);
    tool.set_ansi(preferences.ansi);
    tool.set_encoding(0);

    tool.on_byte_length(move |text| text.len() as i32);
    let weak = app.as_weak();
    tool.on_syntax(move |anchor, cursor, kind| {
        weak.upgrade().map_or_else(
            || {
                let start = anchor.min(cursor).max(0);
                MarkdownEdit {
                    start,
                    end: start,
                    replacement: "".into(),
                    anchor: start,
                    cursor: start,
                }
            },
            |app| {
                syntax_replacement(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    anchor,
                    cursor,
                    kind,
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_insert_at(move |position, kind| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                preview_insertion(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    position,
                    kind,
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_create_table(move |start, end, rows, columns| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                table_insertion(
                    &app,
                    app.global::<MarkdownTool>().get_text().as_str(),
                    start,
                    end,
                    rows.as_str(),
                    columns.as_str(),
                )
            },
        )
    });
    let weak = app.as_weak();
    tool.on_edit_table(move |start, end, row, column, action, value| {
        weak.upgrade().map_or_else(
            || invalid_edit("tool.invalid"),
            |app| {
                table_replacement(
                    app.global::<MarkdownTool>().get_text().as_str(),
                    start,
                    end,
                    row,
                    column,
                    action,
                    value.as_str(),
                )
            },
        )
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    tool.on_invalidate(move || {
        if let Some(app) = weak.upgrade() {
            reads.cancel("markdown.preview");
            reads.cancel("markdown.open");
            let tool = app.global::<MarkdownTool>();
            tool.set_preview_current(false);
            tool.set_parsing(false);
            tool.set_revision(tool.get_revision().wrapping_add(1));
            tool.set_issue(Default::default());
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_render(move || {
        if let Some(app) = weak.upgrade() {
            request_render(&app, &reads, &shared);
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let export_weak = weak.clone();
    let export_reads = reads.clone();
    tool.on_export(move || {
        if let Some(app) = export_weak.upgrade() {
            export(&app, &export_reads);
        }
    });
    let shared = session.clone();
    let reset_shared = shared.clone();
    let reset_weak = weak.clone();
    tool.on_reset_session(move || {
        if let Some(app) = reset_weak.upgrade() {
            reset_session(&app, &reset_shared, None);
        }
    });
    let toggle_task_weak = weak.clone();
    tool.on_toggle_task(move |start, end, checked| {
        let text = toggle_task_weak.upgrade().map_or_else(String::new, |app| {
            app.global::<MarkdownTool>().get_text().to_string()
        });
        if text.is_empty() {
            return invalid_edit("tool.invalid");
        }
        toggle_task_edit(&text, start, end, checked)
    });
    let toggle_weak = weak.clone();
    let toggle_reads = reads.clone();
    let toggle_shared = shared.clone();
    tool.on_toggle(move |control, expanded| {
        lock_unpoisoned(&toggle_shared)
            .view
            .collapsed
            .insert(control, !expanded);
        if let Some(app) = toggle_weak.upgrade() {
            bump_and_render(&app, &toggle_reads, &toggle_shared);
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_select_tab(move |control, index| {
        lock_unpoisoned(&shared).view.tabs.insert(control, index);
        if let Some(app) = weak.upgrade() {
            bump_and_render(&app, &reads, &shared);
        }
    });
    let weak = app.as_weak();
    tool.on_follow_link(move |target| {
        let Some(app) = weak.upgrade() else { return };
        let target = target.to_string();
        if let Some(anchor) = local_anchor(&target) {
            let tool = app.global::<MarkdownTool>();
            tool.set_target_anchor(anchor.into());
            tool.set_anchor_request(tool.get_anchor_request().wrapping_add(1));
            return;
        }
        let valid = reqwest::Url::parse(&target)
            .ok()
            .is_some_and(|url| matches!(url.scheme(), "http" | "https"));
        if valid {
            if open::that(&target).is_err() {
                app.global::<Tools>()
                    .invoke_notice(tr(&app, "markdown.link_failed"));
            }
        } else {
            app.global::<Tools>()
                .invoke_notice(tr(&app, "markdown.link_blocked"));
        }
    });
    let weak = app.as_weak();
    let reads = jobs.clone();
    let shared = session.clone();
    tool.on_allow_image(move |source| {
        let Some(app) = weak.upgrade() else { return };
        if !app.global::<MarkdownTool>().get_preview_current() || !remote_url(&source) {
            return;
        }
        lock_unpoisoned(&shared)
            .remote_allowed
            .insert(source.to_string());
        bump_and_render(&app, &reads, &shared);
    });
    let shared = session.clone();
    let dispatch = jobs.clone();
    jobs.on_files("markdown", move |app, paths| {
        if let [path] = paths.as_slice() {
            open_path(app, &dispatch, &shared, path.clone());
        } else {
            Issue::new("tool.single").show(app);
        }
    });
}

pub(crate) fn sync_preferences(app: &AppWindow, preferences: &MarkdownSettings) {
    let tool = app.global::<MarkdownTool>();
    tool.set_view(preferences.view as i32);
    tool.set_forum(preferences.forum);
    tool.set_ansi(preferences.ansi);
}

pub(crate) fn update_preferences(app: &AppWindow, preferences: &mut MarkdownSettings) {
    let tool = app.global::<MarkdownTool>();
    if (0..=2).contains(&tool.get_view()) {
        preferences.view = tool.get_view() as u8;
    }
    preferences.forum = tool.get_forum();
    preferences.ansi = tool.get_ansi();
}

pub(crate) fn self_check() -> Result<(), Issue> {
    let _ = parser::parse(
        "# 自检\n\n> [!NOTE]\n> **Markdown**\n\n```ansi\n\\x1b[31mANSI\\x1b[0m\n```",
        true,
        true,
        &ViewState::default(),
    )
    .map_err(|_| Issue::new("markdown.self_check"))?;
    Ok(())
}
