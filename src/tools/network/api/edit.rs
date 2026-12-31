use super::{Session, State, model::*, view, workspace};
use crate::{ApiWorkbench, AppWindow};
use slint::ComponentHandle;

fn rows_mut(state: &mut State) -> Option<&mut Vec<Pair>> {
    let workspace = &mut state.workspace;
    let view = workspace::active(workspace).request_view;
    let tab = workspace::active_mut(workspace);
    match view {
        0 => Some(&mut tab.draft.query),
        1 => Some(&mut tab.draft.headers),
        2 => match &mut tab.draft.body {
            Body::Form { fields } | Body::Multipart { fields } => Some(fields),
            _ => None,
        },
        _ => None,
    }
}

pub fn edit(app: &AppWindow, session: &Session, key: &str, value: &str) {
    let ui = app.global::<ApiWorkbench>();
    if key == "dialog-input" {
        ui.set_dialog_input(value.into());
        return;
    }
    if matches!(key, "request-scroll" | "response-scroll") {
        if let Ok(scroll) = value.parse::<f32>()
            && scroll.is_finite()
        {
            let mut state = session.lock();
            let tab = workspace::active_mut(&mut state.workspace);
            if key == "request-scroll" {
                tab.scroll = scroll;
            } else {
                tab.response_scroll = scroll;
            }
        }
        return;
    }

    let mut state = session.lock();
    let navigation = matches!(key, "request-view" | "response-view" | "reveal-secrets");
    if state.read_only && !navigation {
        return;
    }
    let number = value.parse::<usize>().unwrap_or(0);
    let pending = if state.read_only || matches!(key, "url" | "url-commit") {
        None
    } else {
        workspace::commit_url(workspace::active_mut(&mut state.workspace)).err()
    };
    let mut result = Ok(());
    match key {
        "request-view" => {
            workspace::active_mut(&mut state.workspace).request_view = number.min(4) as i32;
        }
        "response-view" => {
            workspace::active_mut(&mut state.workspace).response_view = number.min(4) as i32;
        }
        "reveal-secrets" => state.reveal = value == "true",
        "method" => workspace::active_mut(&mut state.workspace).draft.method = value.into(),
        "url" => {
            workspace::active_mut(&mut state.workspace).url_text = Some(value.into());
        }
        "url-commit" => {
            result = workspace::commit_url(workspace::active_mut(&mut state.workspace));
        }
        "request-name" => {
            if value.chars().count() > 200 {
                result =
                    Err(
                        ApiError::new("api.name", "api.request_name", "api.error_name_too_long")
                            .with("max", 200),
                    );
            } else {
                workspace::active_mut(&mut state.workspace).draft.name = value.into();
            }
        }
        "folder-index" => {
            let selected = number
                .checked_sub(1)
                .and_then(|index| state.workspace.folders.get(index))
                .map(|folder| folder.id.clone());
            workspace::active_mut(&mut state.workspace).folder_id = selected;
        }
        "body-mode" => {
            let tab = workspace::active_mut(&mut state.workspace);
            let old = std::mem::take(&mut tab.draft.body);
            tab.draft.body = match number {
                1 => match old {
                    Body::Raw { .. } => old,
                    _ => Body::Raw {
                        text: String::new(),
                    },
                },
                2 => Body::Form {
                    fields: match old {
                        Body::Form { fields } => fields,
                        Body::Multipart { fields } => text_fields(fields),
                        _ => Vec::new(),
                    },
                },
                3 => Body::Multipart {
                    fields: match old {
                        Body::Form { fields } => text_fields(fields),
                        Body::Multipart { fields } => fields,
                        _ => Vec::new(),
                    },
                },
                4 => match old {
                    Body::Binary { .. } => old,
                    _ => Body::Binary { file: None },
                },
                _ => Body::None,
            };
        }
        "raw-text" => {
            if let Body::Raw { text } = &mut workspace::active_mut(&mut state.workspace).draft.body
            {
                *text = value.into();
            }
        }
        "auth-mode" => {
            workspace::active_mut(&mut state.workspace).draft.auth = match number {
                1 => Auth::Basic {
                    username: String::new(),
                    password: String::new(),
                },
                2 => Auth::Bearer {
                    token: String::new(),
                },
                3 => Auth::ApiKey {
                    name: "X-API-Key".into(),
                    value: String::new(),
                    query: false,
                },
                _ => Auth::None,
            };
        }
        _ if key.starts_with("auth.") => {
            edit_auth(
                &mut workspace::active_mut(&mut state.workspace).draft.auth,
                &key[5..],
                value,
            );
        }
        _ if key.starts_with("settings.") => {
            let request = &mut workspace::active_mut(&mut state.workspace).draft;
            result = edit_settings(&mut request.settings, &key[9..], value);
            if result.is_ok() && key == "settings.decompress" {
                sync_default_headers(request);
            }
        }
        _ => {}
    }
    if result.is_ok() {
        result = pending.map_or(Ok(()), Err);
    }
    state.error = result.err();
    view::refresh(app, &state, session.store.as_ref());
    if matches!(
        key,
        "response-view" | "reveal-secrets" | "settings.auto_codec"
    ) {
        view::response(app, &state, session.store.as_ref());
    }
}

fn text_fields(fields: Vec<Pair>) -> Vec<Pair> {
    fields
        .into_iter()
        .map(|mut pair| {
            pair.file = None;
            pair
        })
        .collect()
}

fn edit_auth(auth: &mut Auth, key: &str, value: &str) {
    match auth {
        Auth::None => {}
        Auth::Basic { username, password } => match key {
            "username" => *username = value.into(),
            "password" => *password = value.into(),
            _ => {}
        },
        Auth::Bearer { token } => {
            if key == "token" {
                *token = value.into();
            }
        }
        Auth::ApiKey {
            name,
            value: token,
            query,
        } => match key {
            "name" => *name = value.into(),
            "value" => *token = value.into(),
            "query" => *query = value == "1",
            _ => {}
        },
    }
}

fn edit_settings(settings: &mut Settings, key: &str, value: &str) -> Result<()> {
    let field = match key {
        "timeout_ms" => "api.total_timeout",
        "request_limit" => "api.request_limit",
        _ => "api.response_limit",
    };
    let number = || {
        value
            .parse::<u64>()
            .map_err(|_| ApiError::new("api.number", field, "api.error_positive_integer"))
    };
    match key {
        "auto_codec" => settings.auto_codec = value == "true",
        "decompress" => settings.decompress = value == "true",
        "timeout_ms" => {
            let number = number()?;
            if !(1..=3_600_000).contains(&number) {
                return Err(
                    ApiError::new("api.number", field, "api.error_timeout_range")
                        .with("min", 1)
                        .with("max", 3_600_000),
                );
            }
            settings.timeout_ms = number;
        }
        "request_limit" | "response_limit" => {
            let number = number()?;
            if !(1..=512).contains(&number) {
                return Err(ApiError::new("api.number", field, "api.error_limit_range")
                    .with("min", 1)
                    .with("max", 512));
            }
            if key == "request_limit" {
                settings.request_limit = number * MIB;
            } else {
                settings.response_limit = number * MIB;
            }
        }
        _ => {}
    }
    Ok(())
}

fn sync_default_headers(request: &mut Request) {
    let default = request.headers.iter_mut().find(|row| {
        row.name.eq_ignore_ascii_case("accept-encoding") && row.value == "gzip, deflate"
    });
    if request.settings.decompress {
        if let Some(row) = default {
            row.enabled = true;
        } else if !request
            .headers
            .iter()
            .any(|row| row.name.eq_ignore_ascii_case("accept-encoding"))
        {
            request
                .headers
                .push(Pair::new("Accept-Encoding", "gzip, deflate"));
        }
    } else if let Some(row) = default {
        row.enabled = false;
    }
}

pub fn row(app: &AppWindow, session: &Session, row: i32, column: i32, value: &str) {
    let mut state = session.lock();
    if state.read_only || row < 0 {
        return;
    }
    if let Err(error) = workspace::commit_url(workspace::active_mut(&mut state.workspace)) {
        state.error = Some(error);
        view::refresh(app, &state, session.store.as_ref());
        return;
    }
    let multipart = matches!(
        workspace::active(&state.workspace).draft.body,
        Body::Multipart { .. }
    );
    if let Some(pair) = rows_mut(&mut state).and_then(|rows| rows.get_mut(row as usize)) {
        match column {
            0 => pair.name = value.into(),
            1 => {
                pair.value = value.into();
                pair.file = None;
            }
            2 => pair.has_equals = value == "true",
            3 => pair.enabled = value == "true",
            4 => pair.file = (multipart && !value.is_empty()).then(|| value.into()),
            _ => {}
        }
        state.error = None;
        view::refresh(app, &state, session.store.as_ref());
    }
}

pub fn row_operation(
    app: &AppWindow,
    session: &Session,
    operation: &str,
    row: i32,
    destination: i32,
) {
    let mut state = session.lock();
    if state.read_only {
        return;
    }
    if let Err(error) = workspace::commit_url(workspace::active_mut(&mut state.workspace)) {
        state.error = Some(error);
        view::refresh(app, &state, session.store.as_ref());
        return;
    }
    if let Some(rows) = rows_mut(&mut state) {
        match operation {
            "add" => rows.push(Pair::default()),
            "remove" if row >= 0 && (row as usize) < rows.len() => {
                rows.remove(row as usize);
            }
            "move"
                if row >= 0
                    && destination >= 0
                    && (row as usize) < rows.len()
                    && (destination as usize) < rows.len() =>
            {
                let value = rows.remove(row as usize);
                rows.insert(destination as usize, value);
            }
            _ => {}
        }
        state.error = None;
        view::refresh(app, &state, session.store.as_ref());
    }
}

pub fn set_file(app: &AppWindow, session: &Session, target: &str, row: i32, path: String) {
    let mut state = session.lock();
    if state.read_only {
        return;
    }
    if let Err(error) = workspace::commit_url(workspace::active_mut(&mut state.workspace)) {
        state.error = Some(error);
        view::refresh(app, &state, session.store.as_ref());
        return;
    }
    let tab = workspace::active_mut(&mut state.workspace);
    if target == "binary" {
        tab.draft.body = Body::Binary { file: Some(path) };
    } else if target == "row"
        && let Body::Multipart { fields } = &mut tab.draft.body
        && let Some(field) = fields.get_mut(row.max(0) as usize)
    {
        field.file = Some(path);
    }
    state.error = None;
    view::refresh(app, &state, session.store.as_ref());
}
