mod actions;
pub(crate) mod assemble;
mod check;
mod edit;
pub(crate) mod model;
mod store;
mod transport;
mod view;
pub(crate) mod workspace;
pub(crate) use check::self_check;

use crate::services::config::LogLevel;
use crate::services::path_service::Paths;
use crate::tools::Jobs;
use crate::{ApiWorkbench, AppWindow};
use model::*;
use slint::ComponentHandle;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use store::Store;

pub(super) struct State {
    workspace: Workspace,
    stopping: bool,
    read_only: bool,
    error: Option<ApiError>,
    save_error: Option<ApiError>,
    selected: String,
    reveal: bool,
    running: HashMap<String, Arc<AtomicBool>>,
    dialog: String,
    collapsed: HashSet<String>,
}

#[derive(Clone)]
pub(crate) struct Session {
    shared: Arc<Mutex<State>>,
    store: Option<Store>,
    jobs: Option<Jobs>,
}

fn diagnostic_key(error: &ApiError) -> &'static str {
    const KEYS: &[&str] = &[
        "api.storage",
        "api.read",
        "api.write",
        "api.limit",
        "api.corrupt",
        "api.schema",
        "api.name",
        "api.number",
        "api.reference",
        "api.integrity",
        "api.path",
        "api.failure",
        "attachment",
        "body",
        "cancelled",
        "decode",
        "downgrade",
        "header",
        "limit",
        "method",
        "network",
        "redirect",
        "settings",
        "timeout",
        "url",
        "tool.busy",
        "tool.cancelled",
        "tool.limit",
        "tool.read",
        "tool.task",
        "tool.timeout",
        "tool.write",
    ];
    KEYS.iter()
        .copied()
        .find(|key| *key == error.code)
        .unwrap_or("api.failure")
}

impl Session {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn log_outcome(&self, event: &'static str, error: Option<&ApiError>) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        if let Some(error) = error {
            let key = diagnostic_key(error);
            let cancelled = matches!(key, "cancelled" | "tool.cancelled");
            jobs.log(
                if cancelled {
                    LogLevel::Debug
                } else {
                    LogLevel::Warn
                },
                event,
                &[
                    ("result", if cancelled { "cancelled" } else { "failed" }),
                    ("code", key),
                ],
            );
        } else {
            jobs.log(LogLevel::Info, event, &[("result", "completed")]);
        }
    }

    pub(crate) fn shutdown(&self) -> Result<()> {
        let mut state = self.lock();
        if state.stopping {
            return Ok(());
        }
        state.stopping = true;
        for cancel in state.running.values() {
            cancel.store(true, Ordering::Release);
        }
        self.log_outcome("api.workspace.shutdown", None);
        Ok(())
    }
}

pub(crate) fn install(app: &AppWindow, jobs: &Jobs, paths: &Paths) -> Session {
    let opened = Store::open(paths);
    let loaded = opened.as_ref().map_err(Clone::clone).and_then(Store::load);
    let (workspace, error) = match loaded {
        Ok(workspace) => (workspace, None),
        Err(error) => (Workspace::default(), Some(error)),
    };
    let read_only = error.is_some();
    let load_error = error.clone();
    let mut collapsed: HashSet<_> = workspace
        .folders
        .iter()
        .map(|folder| folder.id.clone())
        .collect();
    collapsed.insert("@unfiled".into());
    let session = Session {
        shared: Arc::new(Mutex::new(State {
            workspace,
            stopping: false,
            read_only,
            error,
            save_error: None,
            selected: String::new(),
            reveal: false,
            running: HashMap::new(),
            dialog: String::new(),
            collapsed,
        })),
        store: opened.ok(),
        jobs: Some(jobs.clone()),
    };
    session.log_outcome("api.workspace.load", load_error.as_ref());
    view::refresh(app, &session.lock(), session.store.as_ref());
    view::response(app, &session.lock(), session.store.as_ref());

    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_edit(move |key, value| {
        if let Some(app) = weak.upgrade() {
            edit::edit(&app, &state, &key, &value);
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    let worker = jobs.clone();
    app.global::<ApiWorkbench>().on_action(move |name| {
        if let Some(app) = weak.upgrade() {
            actions::action(&app, &worker, &state, &name);
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_select_tab(move |index| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let mut guard = state.lock();
        if index >= 0
            && let Some(tab) = guard.workspace.tabs.get(index as usize)
        {
            guard.workspace.active_tab = tab.id.clone();
            guard.error = None;
            view::refresh(&app, &guard, state.store.as_ref());
            view::response(&app, &guard, state.store.as_ref());
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_close_tab(move |index| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let mut guard = state.lock();
        if guard.read_only || index < 0 {
            return;
        }
        let index = index as usize;
        if index < guard.workspace.tabs.len() {
            let tab = guard.workspace.tabs.remove(index);
            if let Some(cancel) = guard.running.remove(&tab.id) {
                cancel.store(true, Ordering::Release);
            }
            if guard.workspace.tabs.is_empty() {
                guard.workspace.tabs.push(Tab::default());
            }
            if guard.workspace.active_tab == tab.id {
                guard.error = None;
                guard.workspace.active_tab = guard.workspace.tabs
                    [index.min(guard.workspace.tabs.len() - 1)]
                .id
                .clone();
            }
            view::refresh(&app, &guard, state.store.as_ref());
            view::response(&app, &guard, state.store.as_ref());
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_select_node(move |key| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let mut guard = state.lock();
        guard.selected = key.to_string();
        if guard
            .workspace
            .requests
            .iter()
            .any(|saved| saved.id == key.as_str())
        {
            guard.error = workspace::open_request(&mut guard.workspace, &key).err();
        }
        view::refresh(&app, &guard, state.store.as_ref());
        view::response(&app, &guard, state.store.as_ref());
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_context_node(move |key| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let mut guard = state.lock();
        guard.selected = key.to_string();
        view::refresh(&app, &guard, state.store.as_ref());
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>()
        .on_row_edit(move |row, column, value| {
            if let Some(app) = weak.upgrade() {
                edit::row(&app, &state, row, column, &value);
            }
        });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>()
        .on_row_toggle(move |row, enabled| {
            if let Some(app) = weak.upgrade() {
                edit::row(&app, &state, row, 3, if enabled { "true" } else { "false" });
            }
        });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_row_add(move || {
        if let Some(app) = weak.upgrade() {
            edit::row_operation(&app, &state, "add", 0, 0);
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_row_remove(move |row| {
        if let Some(app) = weak.upgrade() {
            edit::row_operation(&app, &state, "remove", row, 0);
        }
    });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>()
        .on_row_move(move |row, destination| {
            if let Some(app) = weak.upgrade() {
                edit::row_operation(&app, &state, "move", row, destination);
            }
        });
    let weak = app.as_weak();
    let state = session.clone();
    app.global::<ApiWorkbench>().on_row_file(move |row| {
        if let Some(app) = weak.upgrade() {
            actions::choose_row_file(&app, &state, row);
        }
    });
    session
}
