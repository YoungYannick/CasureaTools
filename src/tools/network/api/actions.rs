use super::{Session, State, assemble, edit, model::*, transport, view, workspace};
use crate::tools::{Issue, Jobs, tr};
use crate::{ApiWorkbench, AppWindow};
use slint::ComponentHandle;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(ApiError::new(
            "cancelled",
            "api.request",
            "api.error_cancelled",
        ))
    } else {
        Ok(())
    }
}

fn issue(issue: Issue) -> ApiError {
    let mut error = ApiError::new(issue.key(), "api.error_task", issue.key());
    for (name, value) in issue.args {
        error = error.with(name, value);
    }
    error
}

fn selected_name(state: &State) -> String {
    state
        .workspace
        .folders
        .iter()
        .find(|folder| folder.id == state.selected)
        .map(|folder| folder.name.clone())
        .or_else(|| {
            state
                .workspace
                .requests
                .iter()
                .find(|saved| saved.id == state.selected)
                .map(|saved| saved.request.name.clone())
        })
        .unwrap_or_default()
}

fn open_dialog(
    app: &AppWindow,
    session: &Session,
    kind: &str,
    title: &str,
    text: String,
    input: String,
) {
    session.lock().dialog = kind.into();
    let ui = app.global::<ApiWorkbench>();
    ui.set_dialog_kind(kind.into());
    ui.set_dialog_title(view::text(app, title).into());
    ui.set_dialog_text(text.into());
    ui.set_dialog_input(input.into());
}

fn close_dialog(app: &AppWindow, session: &Session) {
    session.lock().dialog = String::new();
    app.global::<ApiWorkbench>()
        .set_dialog_kind(Default::default());
}

fn clear_dialog(app: &AppWindow) {
    let ui = app.global::<ApiWorkbench>();
    if !ui.get_dialog_kind().is_empty() {
        return;
    }
    ui.set_dialog_title(Default::default());
    ui.set_dialog_text(Default::default());
    ui.set_dialog_input(Default::default());
}

fn commit<T>(
    state: &mut State,
    store: Option<&super::store::Store>,
    change: impl FnOnce(&mut Workspace) -> Result<T>,
) -> Result<T> {
    let store = store.ok_or_else(|| {
        ApiError::new(
            "api.storage",
            "api.error_workspace",
            "api.error_storage_unavailable",
        )
    })?;
    let mut next = state.workspace.clone();
    let value = change(&mut next)?;
    store.save(&next)?;
    state.workspace = next;
    state.save_error = None;
    Ok(value)
}

fn finish_persist(
    app: &AppWindow,
    session: &Session,
    state: &mut State,
    event: &'static str,
    result: Result<()>,
) {
    session.log_outcome(event, result.as_ref().err());
    state.error = result.as_ref().err().cloned();
    if let Some(error) = &state.error {
        state.save_error = Some(error.clone());
    }
    view::refresh(app, state, session.store.as_ref());
}

pub fn action(app: &AppWindow, jobs: &Jobs, session: &Session, name: &str) {
    if session.lock().read_only
        && !matches!(
            name,
            "refresh" | "response-copy" | "dialog-cancel" | "dialog-unmounted" | "cancel"
        )
        && !name.starts_with("toggle:")
    {
        return;
    }
    if let Some(key) = name.strip_prefix("toggle:") {
        let mut state = session.lock();
        if !state.collapsed.insert(key.to_string()) {
            state.collapsed.remove(key);
        }
        view::refresh(app, &state, session.store.as_ref());
        return;
    }
    if let Some(target) = name.strip_prefix("move-to:") {
        let mut state = session.lock();
        let selected = state.selected.clone();
        let result = match target {
            "@up" | "@down" => commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::reorder_folder(
                    workspace,
                    &selected,
                    if target == "@up" { -1 } else { 1 },
                )
            }),
            "@unfiled" => {
                let result = commit(&mut state, session.store.as_ref(), |workspace| {
                    workspace::move_request(workspace, &selected, None)
                });
                if result.is_ok() {
                    state.collapsed.remove("@unfiled");
                }
                result
            }
            folder => {
                let result = commit(&mut state, session.store.as_ref(), |workspace| {
                    workspace::move_request(workspace, &selected, Some(folder))
                });
                if result.is_ok() {
                    state.collapsed.remove(folder);
                }
                result
            }
        };
        finish_persist(app, session, &mut state, "api.node.move", result);
        return;
    }
    match name {
        "refresh" => {
            let state = session.lock();
            view::refresh(app, &state, session.store.as_ref());
            view::response(app, &state, session.store.as_ref());
        }
        "new-tab" | "new-request" => {
            let mut state = session.lock();
            let mut tab = Tab::default();
            if name == "new-request"
                && state
                    .workspace
                    .folders
                    .iter()
                    .any(|folder| folder.id == state.selected)
            {
                tab.folder_id = Some(state.selected.clone());
            }
            workspace::new_tab(&mut state.workspace, tab);
            state.error = None;
            view::refresh(app, &state, session.store.as_ref());
            view::response(app, &state, session.store.as_ref());
        }
        "save-request" => {
            let mut state = session.lock();
            if let Err(error) = workspace::commit_url(workspace::active_mut(&mut state.workspace)) {
                state.error = Some(error);
                view::refresh(app, &state, session.store.as_ref());
                return;
            }
            let tab_id = state.workspace.active_tab.clone();
            let fallback = view::text(app, "api.untitled");
            let result = commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::save_request(workspace, &tab_id, &fallback).map(|_| ())
            });
            finish_persist(app, session, &mut state, "api.request.save", result);
        }
        "send" => send(app, jobs, session),
        "cancel" => {
            let mut state = session.lock();
            let tab_id = state.workspace.active_tab.clone();
            if let Some(cancel) = state.running.remove(&tab_id) {
                cancel.store(true, Ordering::Release);
                workspace::active_mut(&mut state.workspace).send_error = check(&cancel).err();
                state.error = None;
                view::refresh(app, &state, session.store.as_ref());
            }
        }
        "new-folder" => open_dialog(
            app,
            session,
            "new-folder",
            "api.new_folder",
            String::new(),
            String::new(),
        ),
        "rename-node" => {
            let (text, input) = {
                let state = session.lock();
                (String::new(), selected_name(&state))
            };
            open_dialog(app, session, "rename-node", "api.rename", text, input);
        }
        "duplicate-node" => {
            let mut state = session.lock();
            let selected = state.selected.clone();
            match commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::duplicate(workspace, &selected)
            }) {
                Ok(id) => {
                    state.collapsed.insert(id.clone());
                    state.selected = id;
                    state.error = None;
                    view::refresh(app, &state, session.store.as_ref());
                }
                Err(error) => {
                    finish_persist(app, session, &mut state, "api.workspace.save", Err(error))
                }
            }
        }
        "prepare-move" => {
            let state = session.lock();
            view::refresh(app, &state, session.store.as_ref());
        }
        "delete-node" => {
            let detail = {
                let state = session.lock();
                if state.selected.is_empty() {
                    return;
                }
                if state
                    .workspace
                    .folders
                    .iter()
                    .any(|folder| folder.id == state.selected)
                {
                    view::text(app, "api.delete_folder_detail")
                } else {
                    selected_name(&state)
                }
            };
            open_dialog(
                app,
                session,
                "delete-node",
                "api.delete",
                detail,
                String::new(),
            );
        }
        "dialog-cancel" => close_dialog(app, session),
        "dialog-unmounted" => clear_dialog(app),
        "dialog-confirm" => confirm_dialog(app, session),
        "choose-binary" => choose_file(app, session, "binary", -1),
        "response-copy" => {
            let ui = app.global::<ApiWorkbench>();
            app.global::<crate::Tools>()
                .invoke_copy(ui.get_response_text());
        }
        _ => {}
    }
}

fn confirm_dialog(app: &AppWindow, session: &Session) {
    let dialog = session.lock().dialog.clone();
    let input = app.global::<ApiWorkbench>().get_dialog_input().to_string();
    let mut state = session.lock();
    let result = match dialog.as_str() {
        "new-folder" => {
            match commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::create_folder(workspace, &input)
            }) {
                Ok(id) => {
                    state.collapsed.insert(id.clone());
                    state.selected = id;
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
        "rename-node" => {
            let selected = state.selected.clone();
            commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::rename(workspace, &selected, &input)
            })
        }
        "delete-node" => {
            let selected = state.selected.clone();
            let result = commit(&mut state, session.store.as_ref(), |workspace| {
                workspace::delete(workspace, &selected)
            });
            if result.is_ok() {
                state.selected.clear();
            }
            result
        }
        _ => return,
    };
    state.dialog = String::new();
    app.global::<ApiWorkbench>()
        .set_dialog_kind(Default::default());
    finish_persist(app, session, &mut state, "api.workspace.save", result);
}

fn choose_file(app: &AppWindow, session: &Session, target: &str, row: i32) {
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr(app, "api.choose_file").as_str())
        .pick_file()
    else {
        return;
    };
    edit::set_file(
        app,
        session,
        target,
        row,
        path.to_string_lossy().into_owned(),
    );
}

pub fn choose_row_file(app: &AppWindow, session: &Session, row: i32) {
    choose_file(app, session, "row", row);
}

fn send(app: &AppWindow, jobs: &Jobs, session: &Session) {
    let (tab_id, draft, cancel) = {
        let mut state = session.lock();
        if state.read_only {
            return;
        }
        if let Err(error) = workspace::commit_url(workspace::active_mut(&mut state.workspace)) {
            state.error = Some(error);
            view::refresh(app, &state, session.store.as_ref());
            return;
        }
        let tab = workspace::active(&state.workspace);
        let tab_id = tab.id.clone();
        let draft = tab.draft.clone();
        if let Some(previous) = state.running.remove(&tab_id) {
            previous.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state.running.insert(tab_id.clone(), cancel.clone());
        workspace::active_mut(&mut state.workspace).send_error = None;
        state.error = None;
        view::refresh(app, &state, session.store.as_ref());
        (tab_id, draft, cancel)
    };
    let worker = session.clone();
    let current_cancel = cancel.clone();
    let timeout = Duration::from_millis(draft.settings.timeout_ms.min(3_600_000) + 10_000);
    jobs.run_with_timeout(
        &format!("api.request:{}", id()),
        timeout,
        move |token| {
            let check = || {
                token.check().map_err(issue)?;
                check(&cancel)
            };
            Ok(assemble::prepare(&draft, &check)
                .map(|prepared| transport::execute(prepared, check)))
        },
        move |app, result| {
            let result = result.map_err(issue).and_then(|response| response);
            let error = match &result {
                Err(error) => Some(error),
                Ok(response) => response.error.as_ref(),
            };
            worker.log_outcome("api.request.send", error);
            let mut state = worker.lock();
            if state.stopping {
                return;
            }
            if state
                .running
                .get(&tab_id)
                .is_none_or(|current| !Arc::ptr_eq(current, &current_cancel))
            {
                return;
            }
            state.running.remove(&tab_id);
            if let Some(tab) = state.workspace.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                tab.send_error = error.cloned();
                if let Ok(response) = result
                    && response.complete
                {
                    tab.response = Some(Arc::new(response));
                }
            }
            view::refresh(app, &state, worker.store.as_ref());
            if state.workspace.active_tab == tab_id {
                view::response(app, &state, worker.store.as_ref());
            }
        },
    );
}
