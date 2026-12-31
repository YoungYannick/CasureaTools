use super::{
    State,
    assemble::{self, sensitive},
    model::*,
    store::Store,
    workspace,
};
use crate::{ApiChild, ApiField, ApiGroup, ApiNode, ApiRow, ApiTab, ApiWorkbench, AppWindow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

pub fn text(app: &AppWindow, key: &str) -> String {
    crate::tools::tr(app, key).to_string()
}

fn sync<T: Clone + PartialEq + 'static>(current: ModelRc<T>, items: Vec<T>) -> ModelRc<T> {
    if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>()
        && model.row_count() == items.len()
    {
        for (index, item) in items.into_iter().enumerate() {
            if model.row_data(index).as_ref() != Some(&item) {
                model.set_row_data(index, item);
            }
        }
        return current;
    }
    crate::tools::model(items)
}

pub fn state_status(app: &AppWindow, state: &State) {
    let ui = app.global::<ApiWorkbench>();
    let tab = workspace::active(&state.workspace);
    let unsaved =
        state.read_only || state.save_error.is_some() || workspace::dirty(&state.workspace, tab);
    ui.set_save_state(text(app, if unsaved { "api.unsaved" } else { "api.saved" }).into());
    let error = state
        .error
        .as_ref()
        .or(state.save_error.as_ref())
        .or(workspace::active(&state.workspace).send_error.as_ref());
    ui.set_error(
        error
            .map(|error| error.localized(|key| text(app, key)))
            .unwrap_or_default()
            .into(),
    );
    ui.set_read_only(state.read_only);
    ui.set_busy(state.running.contains_key(&state.workspace.active_tab));
}

fn rows(state: &State) -> Vec<Pair> {
    let tab = workspace::active(&state.workspace);
    match tab.request_view {
        0 => tab.draft.query.clone(),
        1 => tab.draft.headers.clone(),
        2 => match &tab.draft.body {
            Body::Form { fields } => fields
                .iter()
                .cloned()
                .map(|mut pair| {
                    pair.file = None;
                    pair
                })
                .collect(),
            Body::Multipart { fields } => fields.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn field(app: &AppWindow, key: &str, label: &str, value: impl Into<String>, kind: i32) -> ApiField {
    ApiField {
        key: key.into(),
        label: text(app, label).into(),
        value: value.into().into(),
        kind,
        ..Default::default()
    }
}

fn choice(app: &AppWindow, key: &str, label: &str, values: &[&str], index: usize) -> ApiField {
    ApiField {
        choices: crate::tools::model(
            values
                .iter()
                .map(|value| {
                    if value.starts_with("api.") {
                        text(app, value).into()
                    } else {
                        (*value).into()
                    }
                })
                .collect(),
        ),
        selected: index as i32,
        ..field(app, key, label, index.to_string(), 3)
    }
}

fn auth_fields(app: &AppWindow, value: &Auth) -> (i32, Vec<ApiField>) {
    match value {
        Auth::None => (0, Vec::new()),
        Auth::Basic { username, password } => (
            1,
            vec![
                field(app, "auth.username", "api.username", username.clone(), 0),
                field(app, "auth.password", "api.password", password.clone(), 1),
            ],
        ),
        Auth::Bearer { token } => (
            2,
            vec![field(app, "auth.token", "api.token", token.clone(), 1)],
        ),
        Auth::ApiKey { name, value, query } => (
            3,
            vec![
                field(app, "auth.name", "api.key_name", name.clone(), 0),
                field(app, "auth.value", "api.key_value", value.clone(), 1),
                choice(
                    app,
                    "auth.query",
                    "api.key_location",
                    &["api.header", "api.query"],
                    usize::from(*query),
                ),
            ],
        ),
    }
}

pub fn refresh(app: &AppWindow, state: &State, _store: Option<&Store>) {
    let ui = app.global::<ApiWorkbench>();
    let workspace = &state.workspace;
    let tab = workspace::active(workspace);
    state_status(app, state);
    ui.set_tabs(sync(
        ui.get_tabs(),
        workspace
            .tabs
            .iter()
            .map(|tab| ApiTab {
                id: tab.id.clone().into(),
                label: if tab.draft.name.trim().is_empty() {
                    text(app, "api.new_request")
                } else {
                    tab.draft.name.clone()
                }
                .into(),
                busy: state.running.contains_key(&tab.id),
            })
            .collect(),
    ));
    ui.set_active_tab(
        workspace
            .tabs
            .iter()
            .position(|entry| entry.id == tab.id)
            .unwrap_or(0) as i32,
    );
    ui.set_selected_node(state.selected.clone().into());

    let mut groups = Vec::new();
    for folder in &workspace.folders {
        let expanded = !state.collapsed.contains(&folder.id);
        let children = workspace
            .requests
            .iter()
            .filter(|saved| saved.folder_id.as_deref() == Some(folder.id.as_str()))
            .map(|saved| ApiChild {
                id: saved.id.clone().into(),
                label: format!("{} {}", saved.request.method, saved.request.name).into(),
            })
            .collect();
        groups.push(ApiGroup {
            id: folder.id.clone().into(),
            label: folder.name.clone().into(),
            kind: 0,
            expanded,
            children: crate::tools::model(children),
        });
    }
    let unfiled = workspace
        .requests
        .iter()
        .filter(|saved| saved.folder_id.is_none())
        .collect::<Vec<_>>();
    if !unfiled.is_empty() {
        let expanded = !state.collapsed.contains("@unfiled");
        groups.push(ApiGroup {
            id: "@unfiled".into(),
            label: text(app, "api.unfiled").into(),
            kind: 2,
            expanded,
            children: crate::tools::model(
                unfiled
                    .into_iter()
                    .map(|saved| ApiChild {
                        id: saved.id.clone().into(),
                        label: format!("{} {}", saved.request.method, saved.request.name).into(),
                    })
                    .collect(),
            ),
        });
    }
    let selected_kind = if workspace
        .folders
        .iter()
        .any(|folder| folder.id == state.selected)
    {
        0
    } else if workspace
        .requests
        .iter()
        .any(|saved| saved.id == state.selected)
    {
        1
    } else if state.selected == "@unfiled" {
        2
    } else {
        -1
    };
    ui.set_selected_kind(selected_kind);
    ui.set_tree(sync(ui.get_tree(), groups));

    let mut moves = Vec::new();
    if selected_kind == 1
        && let Some(saved) = workspace
            .requests
            .iter()
            .find(|saved| saved.id == state.selected)
    {
        if saved.folder_id.is_some() {
            moves.push(ApiNode {
                id: "@unfiled".into(),
                label: text(app, "api.unfiled").into(),
                kind: 1,
                expanded: false,
                depth: 0,
            });
        }
        for folder in workspace
            .folders
            .iter()
            .filter(|folder| saved.folder_id.as_deref() != Some(folder.id.as_str()))
        {
            moves.push(ApiNode {
                id: folder.id.clone().into(),
                label: folder.name.clone().into(),
                kind: 1,
                expanded: false,
                depth: 0,
            });
        }
    } else if selected_kind == 0
        && let Some(index) = workspace
            .folders
            .iter()
            .position(|folder| folder.id == state.selected)
    {
        if index > 0 {
            moves.push(ApiNode {
                id: "@up".into(),
                label: text(app, "api.move_up").into(),
                kind: 1,
                expanded: false,
                depth: 0,
            });
        }
        if index + 1 < workspace.folders.len() {
            moves.push(ApiNode {
                id: "@down".into(),
                label: text(app, "api.move_down").into(),
                kind: 1,
                expanded: false,
                depth: 0,
            });
        }
    }
    ui.set_move_available(!moves.is_empty());
    ui.set_move_options(sync(ui.get_move_options(), moves));

    let folders = crate::tools::model(
        std::iter::once(text(app, "api.unfiled"))
            .chain(workspace.folders.iter().map(|folder| folder.name.clone()))
            .map(SharedString::from)
            .collect(),
    );
    ui.set_folders(folders);
    ui.set_folder_index(
        workspace
            .folders
            .iter()
            .position(|folder| Some(&folder.id) == tab.folder_id.as_ref())
            .map_or(0, |index| index + 1) as i32,
    );
    ui.set_method(tab.draft.method.clone().into());
    ui.set_url(
        tab.url_text
            .as_deref()
            .map_or_else(
                || assemble::query_url(&tab.draft.url, &tab.draft.query),
                str::to_owned,
            )
            .into(),
    );
    ui.set_request_name(tab.draft.name.clone().into());
    ui.set_request_view(tab.request_view);
    ui.set_response_view(tab.response_view);
    ui.set_request_scroll(tab.scroll);
    ui.set_response_scroll(tab.response_scroll);
    ui.set_reveal_secrets(state.reveal);
    ui.set_rows(sync(
        ui.get_rows(),
        rows(state)
            .into_iter()
            .map(|pair| ApiRow {
                enabled: pair.enabled,
                name: pair.name.clone().into(),
                value: pair.value.clone().into(),
                file: pair.file.unwrap_or_default().into(),
                has_equals: pair.has_equals,
                secret: sensitive(&pair.name)
                    || matches!(&tab.draft.auth,
                    Auth::ApiKey { name, query, .. } if match tab.request_view {
                        0 => *query && name == &pair.name,
                        1 => !query && name.eq_ignore_ascii_case(&pair.name),
                        _ => false,
                    }),
            })
            .collect(),
    ));
    ui.set_attachment(Default::default());
    if !matches!(tab.draft.body, Body::Raw { .. }) {
        ui.set_raw_text(Default::default());
    }
    ui.set_body_mode(match &tab.draft.body {
        Body::None => 0,
        Body::Raw { text } => {
            ui.set_raw_text(text.clone().into());
            1
        }
        Body::Form { .. } => 2,
        Body::Multipart { .. } => 3,
        Body::Binary { file } => {
            ui.set_attachment(file.clone().unwrap_or_default().into());
            4
        }
    });
    let (mode, fields) = auth_fields(app, &tab.draft.auth);
    ui.set_auth_mode(mode);
    ui.set_auth_fields(sync(ui.get_auth_fields(), fields));
    let settings = &tab.draft.settings;
    ui.set_settings_fields(sync(
        ui.get_settings_fields(),
        vec![
            field(
                app,
                "settings.auto_codec",
                "api.auto_codec",
                settings.auto_codec.to_string(),
                2,
            ),
            field(
                app,
                "settings.decompress",
                "api.decompress",
                settings.decompress.to_string(),
                2,
            ),
            field(
                app,
                "settings.timeout_ms",
                "api.total_timeout",
                settings.timeout_ms.to_string(),
                0,
            ),
            field(
                app,
                "settings.request_limit",
                "api.request_limit",
                (settings.request_limit / MIB).to_string(),
                0,
            ),
            field(
                app,
                "settings.response_limit",
                "api.response_limit",
                (settings.response_limit / MIB).to_string(),
                0,
            ),
        ],
    ));
}

fn header_value(name: &str, value: &str, reveal: bool) -> String {
    if !reveal && sensitive(name) {
        "••••••".into()
    } else {
        value.into()
    }
}

fn decoded_text(bytes: &[u8], headers: &[Pair], auto_codec: bool) -> String {
    if auto_codec
        && let Some(charset) = headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case("content-type"))
            .and_then(|header| {
                header.value.split(';').find_map(|part| {
                    let (name, value) = part.trim().split_once('=')?;
                    name.eq_ignore_ascii_case("charset")
                        .then(|| value.trim_matches(['"', '\'']).to_ascii_lowercase())
                })
            })
    {
        let encoding = match charset.as_str() {
            "gbk" | "gb2312" | "x-gbk" => Some(1),
            "gb18030" => Some(2),
            "utf-16" | "utf-16le" | "utf-16-le" | "utf-16be" | "utf-16-be" => Some(3),
            "utf-8" | "utf8" => Some(0),
            _ => None,
        };
        if let Some(encoding) = encoding
            && let Ok(text) = crate::services::encoding::decode(bytes, encoding)
        {
            return text;
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .chunks(16)
        .enumerate()
        .map(|(row, bytes)| {
            format!(
                "{:08x}  {}",
                row * 16,
                bytes
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn response(app: &AppWindow, state: &State, _store: Option<&Store>) {
    let ui = app.global::<ApiWorkbench>();
    let tab = workspace::active(&state.workspace);
    ui.set_response_image(Default::default());
    ui.set_image_available(false);
    ui.set_preview_truncated(false);
    let Some(result) = &tab.response else {
        ui.set_response_text(Default::default());
        ui.set_status(Default::default());
        return;
    };
    let decoded = result
        .decoded_bytes
        .map(|bytes| text(app, "api.decoded_bytes").replace("{bytes}", &bytes.to_string()))
        .unwrap_or_default();
    ui.set_status(
        format!(
            "{} {} · {} ms · {} B{}",
            result.status, result.version, result.elapsed_ms, result.received_bytes, decoded
        )
        .into(),
    );
    let shown = &result.body[..result.body.len().min(PREVIEW_LIMIT)];
    ui.set_preview_truncated(result.body.len() > PREVIEW_LIMIT);
    let rendered = match tab.response_view {
        0 if result.complete && result.body.len() <= PREVIEW_LIMIT => {
            let text = decoded_text(shown, &result.headers, tab.draft.settings.auto_codec);
            serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|json| serde_json::to_string_pretty(&json).ok())
                .unwrap_or(text)
        }
        0 | 1 => decoded_text(shown, &result.headers, tab.draft.settings.auto_codec),
        2 => result
            .headers
            .iter()
            .map(|header| {
                format!(
                    "{}: {}",
                    header.name,
                    header_value(&header.name, &header.value, state.reveal)
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        3 => {
            ui.set_preview_truncated(false);
            if result.complete && result.body.len() <= 64 * MIB as usize {
                let reader = image::ImageReader::new(std::io::Cursor::new(&result.body))
                    .with_guessed_format();
                if let Ok(mut reader) = reader {
                    let mut limits = image::Limits::default();
                    limits.max_alloc = Some(64 * MIB);
                    limits.max_image_width = Some(8192);
                    limits.max_image_height = Some(8192);
                    reader.limits(limits);
                    if let Ok(image) = reader.decode() {
                        let image = image.to_rgba8();
                        let buffer =
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                image.as_raw(),
                                image.width(),
                                image.height(),
                            );
                        ui.set_response_image(slint::Image::from_rgba8(buffer));
                        ui.set_image_available(true);
                    }
                }
            }
            String::new()
        }
        4 => hex(shown),
        _ => String::new(),
    };
    ui.set_response_text(rendered.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_keeps_rows_and_response_charset_is_decoded() {
        assert_eq!(hex(&[0, 15, 16]), "00000000  00 0f 10");
        let bytes = crate::services::encoding::encode("中文", 1).unwrap();
        let headers = vec![Pair::new("Content-Type", "text/plain; charset=gbk")];
        assert_eq!(decoded_text(&bytes, &headers, true), "中文");
    }
}
