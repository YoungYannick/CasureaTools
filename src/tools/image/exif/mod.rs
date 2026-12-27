#[cfg(test)]
pub(crate) mod fixtures;
mod meta;

use crate::services::config::LogLevel;
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::image::codec;
use crate::tools::{Issue, model, read, tr};
use crate::{AppWindow, ExifRow, ImageExif, Tools};
use image::RgbaImage;
use meta::{Category, Detail, Discovery, FieldValue, Group};
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Image, SharedPixelBuffer};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PREVIEW_MAX: u32 = 1024;
const LOAD_JOB: &str = "image_exif.load";
const PROCESS_JOB: &str = "image_exif.process";
const SAVE_JOB: &str = "image_exif.save";
const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "ico", "gif", "tif", "tiff", "tga", "qoi",
];

type Shared = Arc<Mutex<State>>;

struct Loaded {
    path: PathBuf,
    signature: [u8; 32],
    format: codec::Format,
    dimensions: (u32, u32),
    size: usize,
    preview: RgbaImage,
    discovery: Option<Discovery>,
}

struct Processed {
    bytes: Vec<u8>,
    source_size: usize,
    copy_size: usize,
    removed: Vec<Category>,
    method: meta::Method,
    lossy: bool,
}

#[derive(Default)]
struct State {
    generation: u64,
    loading: bool,
    busy: bool,
    saving: bool,
    loaded: Option<Loaded>,
    processed: Option<Processed>,
    saved: Option<PathBuf>,
    message: Option<Issue>,
}

fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn rgba_image(pixels: &RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
    ))
}

fn preview(pixels: &RgbaImage) -> RgbaImage {
    let (width, height) = pixels.dimensions();
    let edge = width.max(height);
    if edge <= PREVIEW_MAX {
        return pixels.clone();
    }
    let scale = f64::from(PREVIEW_MAX) / f64::from(edge);
    let target_width = ((f64::from(width) * scale).round() as u32).max(1);
    let target_height = ((f64::from(height) * scale).round() as u32).max(1);
    image::imageops::resize(
        pixels,
        target_width,
        target_height,
        image::imageops::FilterType::Lanczos3,
    )
}

fn read_source(path: &Path, signature: Option<[u8; 32]>) -> Result<Vec<u8>, Issue> {
    let bytes = read(path, codec::FILE_LIMIT).map_err(|error| {
        if error.key() == "tool.limit" {
            Issue::new("image.large").with("max", codec::FILE_LIMIT / 1024 / 1024)
        } else {
            error
        }
    })?;
    if signature.is_some_and(|expected| expected != <[u8; 32]>::from(Sha256::digest(&bytes))) {
        return Err(Issue::new("image.changed"));
    }
    Ok(bytes)
}

fn same_file(source: &Path, target: &Path) -> bool {
    if let (Ok(left), Ok(right)) = (dunce::canonicalize(source), dunce::canonicalize(target)) {
        return left == right;
    }
    let normalize = |path: &Path| -> Option<(PathBuf, String)> {
        let parent = path.parent()?;
        let parent = dunce::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        let name = path.file_name()?.to_string_lossy().into_owned();
        let name = if cfg!(windows) {
            name.to_ascii_lowercase()
        } else {
            name
        };
        Some((parent, name))
    };
    match (normalize(source), normalize(target)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn detail_text(app: &AppWindow, detail: &Detail) -> String {
    match detail {
        Detail::Fields(count) => tr(app, "exif.detail_fields")
            .to_string()
            .replace("{count}", &count.to_string()),
        Detail::Bytes(bytes) => {
            if *bytes == 0 {
                tr(app, "exif.present").to_string()
            } else {
                size_text(*bytes)
            }
        }
        Detail::Names(names) => {
            if names.is_empty() {
                tr(app, "exif.present").to_string()
            } else {
                names.join(", ")
            }
        }
    }
}

fn field_text(app: &AppWindow, field: &meta::MetaField) -> String {
    match &field.value {
        FieldValue::Text(text) => text.clone(),
        FieldValue::Orientation(value) => tr(app, &format!("exif.orientation_{value}")).to_string(),
    }
}

fn build_rows(app: &AppWindow, discovery: &Discovery) -> Vec<ExifRow> {
    let mut rows = Vec::new();
    let metadata_group = tr(app, "exif.group_metadata");
    if discovery.categories.is_empty() {
        rows.push(ExifRow {
            group: metadata_group.clone(),
            label: tr(app, "exif.nothing"),
            value: "".into(),
            tag: "".into(),
        });
    } else {
        for (index, info) in discovery.categories.iter().enumerate() {
            rows.push(ExifRow {
                group: if index == 0 {
                    metadata_group.clone()
                } else {
                    "".into()
                },
                label: tr(app, info.category.key()),
                value: detail_text(app, &info.detail).into(),
                tag: tr(app, info.category.class_key()),
            });
        }
    }
    for group in [Group::Device, Group::Capture, Group::Location, Group::Other] {
        let mut first = true;
        for field in discovery.fields.iter().filter(|field| field.group == group) {
            rows.push(ExifRow {
                group: if first {
                    tr(app, group.key())
                } else {
                    "".into()
                },
                label: tr(app, field.label_key),
                value: field_text(app, field).into(),
                tag: "".into(),
            });
            first = false;
        }
    }
    let container_group = tr(app, "exif.group_container");
    for (index, info) in discovery.container.iter().enumerate() {
        rows.push(ExifRow {
            group: if index == 0 {
                container_group.clone()
            } else {
                "".into()
            },
            label: tr(app, info.label_key),
            value: info.value.as_str().into(),
            tag: "".into(),
        });
    }
    rows
}

fn all_text(rows: &[ExifRow]) -> String {
    let mut lines = Vec::new();
    for row in rows {
        if !row.group.is_empty() {
            lines.push(format!("[{}]", row.group));
        }
        if row.value.is_empty() {
            lines.push(row.label.to_string());
        } else if row.tag.is_empty() {
            lines.push(format!("{}: {}", row.label, row.value));
        } else {
            lines.push(format!("{}: {} ({})", row.label, row.value, row.tag));
        }
    }
    lines.join("\n")
}

fn present(app: &AppWindow, state: &State) {
    let ui = app.global::<ImageExif>();
    ui.set_loading(state.loading);
    ui.set_busy(state.busy);
    ui.set_saving(state.saving);
    let loaded = state.loaded.as_ref();
    ui.set_has_image(loaded.is_some());
    ui.set_file_name(
        loaded
            .map(|loaded| {
                loaded
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_file_info(
        loaded
            .map(|loaded| {
                format!(
                    "{} × {} · {} · {}",
                    loaded.dimensions.0,
                    loaded.dimensions.1,
                    loaded.format.label(),
                    size_text(loaded.size)
                )
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_file_path(
        loaded
            .map(|loaded| loaded.path.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_preview(
        loaded
            .map(|loaded| rgba_image(&loaded.preview))
            .unwrap_or_default(),
    );
    let rows = loaded
        .and_then(|loaded| loaded.discovery.as_ref())
        .map(|discovery| build_rows(app, discovery))
        .unwrap_or_default();
    ui.set_all_text(if rows.is_empty() {
        "".into()
    } else {
        all_text(&rows).into()
    });
    ui.set_rows(model(rows));
    let removable = loaded
        .and_then(|loaded| loaded.discovery.as_ref())
        .is_some_and(Discovery::has_removable);
    ui.set_can_clear(removable && !state.loading && !state.busy && !state.saving);
    ui.set_message(
        state
            .message
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
    let result = state.processed.as_ref().zip(loaded);
    ui.set_has_result(result.is_some());
    if let Some((processed, loaded)) = result {
        let format = loaded.format.label();
        let (width, height) = loaded.dimensions;
        ui.set_result_source(
            tr(app, "exif.result_source")
                .to_string()
                .replace("{format}", format)
                .replace("{width}", &width.to_string())
                .replace("{height}", &height.to_string())
                .replace("{size}", &size_text(processed.source_size))
                .into(),
        );
        ui.set_result_copy(
            tr(app, "exif.result_copy")
                .to_string()
                .replace("{format}", format)
                .replace("{width}", &width.to_string())
                .replace("{height}", &height.to_string())
                .replace("{size}", &size_text(processed.copy_size))
                .into(),
        );
        let removed = processed
            .removed
            .iter()
            .map(|category| tr(app, category.key()).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        ui.set_result_removed(
            tr(app, "exif.result_removed")
                .to_string()
                .replace("{list}", &removed)
                .into(),
        );
        ui.set_result_path(
            state
                .saved
                .as_ref()
                .map(|path| {
                    tr(app, "exif.result_path")
                        .to_string()
                        .replace("{path}", &path.to_string_lossy())
                })
                .unwrap_or_default()
                .into(),
        );
    } else {
        ui.set_result_source("".into());
        ui.set_result_copy("".into());
        ui.set_result_removed("".into());
        ui.set_result_path("".into());
    }
}

fn load_file(app: &AppWindow, jobs: &Jobs, shared: Shared, path: PathBuf, message: Option<Issue>) {
    let generation = {
        let mut state = lock_unpoisoned(&shared);
        state.generation += 1;
        state.loading = true;
        state.busy = false;
        state.saving = false;
        state.loaded = None;
        state.processed = None;
        state.saved = None;
        state.message = message;
        present(app, &state);
        state.generation
    };
    let worker = shared.clone();
    let update_state = shared.clone();
    let source = path.clone();
    jobs.run_with_timeout(
        LOAD_JOB,
        Duration::from_secs(120),
        move |token| {
            let bytes = read_source(&source, None)?;
            token.check()?;
            let signature: [u8; 32] = Sha256::digest(&bytes).into();
            let decoded = codec::decode(&bytes)?;
            token.check()?;
            let layer = decoded.best_layer();
            let preview = preview(layer);
            let dimensions = layer.dimensions();
            let format = decoded.format;
            let size = bytes.len();
            let shown = preview.clone();
            let shown_path = source.clone();
            let state = update_state.clone();
            token.update(move |app| {
                let mut state = lock_unpoisoned(&state);
                if state.generation != generation {
                    return;
                }
                state.loaded = Some(Loaded {
                    path: shown_path,
                    signature,
                    format,
                    dimensions,
                    size,
                    preview: shown,
                    discovery: None,
                });
                present(app, &state);
            });
            let discovery = meta::discover(&bytes, format)?;
            token.check()?;
            Ok((signature, format, dimensions, size, preview, discovery))
        },
        move |app, result| {
            let mut state = lock_unpoisoned(&worker);
            if state.generation != generation {
                return;
            }
            state.loading = false;
            match result {
                Ok((signature, format, dimensions, size, preview, discovery)) => {
                    state.loaded = Some(Loaded {
                        path,
                        signature,
                        format,
                        dimensions,
                        size,
                        preview,
                        discovery: Some(discovery),
                    });
                }
                Err(error) => {
                    state.loaded = None;
                    state.message = Some(error);
                }
            }
            present(app, &state);
        },
    );
}

fn choose_file(app: &AppWindow, jobs: &Jobs, shared: Shared) {
    {
        let state = lock_unpoisoned(&shared);
        if state.loading || state.busy || state.saving {
            return;
        }
    }
    let title = tr(app, "exif.open").to_string();
    let filter = tr(app, "exif.image_filter").to_string();
    let worker = shared.clone();
    let handle = jobs.clone();
    jobs.run(
        "image_exif.choose",
        move |_| {
            Ok(rfd::FileDialog::new()
                .set_title(title)
                .add_filter(filter, IMAGE_EXTENSIONS)
                .pick_file())
        },
        move |app, result| match result {
            Ok(Some(path)) => load_file(app, &handle, worker.clone(), path, None),
            Ok(None) => {}
            Err(error) => {
                let mut state = lock_unpoisoned(&worker);
                state.message = Some(error);
                present(app, &state);
            }
        },
    );
}

fn process(app: &AppWindow, jobs: &Jobs, shared: Shared) {
    let setup = {
        let mut state = lock_unpoisoned(&shared);
        if state.loading || state.busy || state.saving {
            return;
        }
        let Some(loaded) = state.loaded.as_ref() else {
            return;
        };
        let Some(discovery) = loaded.discovery.as_ref() else {
            return;
        };
        if !discovery.has_removable() {
            return;
        }
        let source = loaded.path.clone();
        let signature = loaded.signature;
        let format = loaded.format;
        let discovery = discovery.clone();
        state.busy = true;
        state.message = None;
        state.processed = None;
        state.saved = None;
        present(app, &state);
        (source, signature, format, discovery, state.generation)
    };
    let (source, signature, format, discovery, generation) = setup;
    let worker = shared.clone();
    let handle = jobs.clone();
    jobs.run_with_timeout(
        PROCESS_JOB,
        Duration::from_secs(180),
        move |token| {
            let bytes = read_source(&source, Some(signature))?;
            token.check()?;
            let decoded = codec::decode(&bytes)?;
            token.check()?;
            let cleaned = meta::clean(&bytes, format, &decoded, &discovery)?;
            token.check()?;
            let copy_size = cleaned.bytes.len();
            Ok(Processed {
                bytes: cleaned.bytes,
                source_size: bytes.len(),
                copy_size,
                removed: cleaned.removed,
                method: cleaned.method,
                lossy: cleaned.lossy,
            })
        },
        move |app, result| {
            let mut state = lock_unpoisoned(&worker);
            if state.generation != generation {
                return;
            }
            state.busy = false;
            match result {
                Ok(processed) => {
                    handle.log(
                        LogLevel::Info,
                        "exif.processed",
                        &[
                            (
                                "method",
                                if processed.method == meta::Method::Container {
                                    "container"
                                } else {
                                    "reencoded"
                                },
                            ),
                            ("lossy", if processed.lossy { "true" } else { "false" }),
                        ],
                    );
                    state.processed = Some(processed);
                }
                Err(error) => state.message = Some(error),
            }
            present(app, &state);
        },
    );
}

fn save(app: &AppWindow, jobs: &Jobs, shared: Shared) {
    let setup = {
        let mut state = lock_unpoisoned(&shared);
        if state.loading || state.busy || state.saving {
            return;
        }
        let Some(loaded) = state.loaded.as_ref() else {
            return;
        };
        let Some(processed) = state.processed.as_ref() else {
            return;
        };
        let source = loaded.path.clone();
        let format = loaded.format;
        let bytes = processed.bytes.clone();
        state.saving = true;
        state.message = None;
        present(app, &state);
        (source, format, bytes, state.generation)
    };
    let (source, format, bytes, generation) = setup;
    let title = tr(app, "exif.save").to_string();
    let filter_name = format.label().to_string();
    let extension = format.extension();
    let default_name = format!(
        "{}_cleaned.{}",
        source.file_stem().unwrap_or_default().to_string_lossy(),
        extension
    );
    let directory = source.parent().map(Path::to_path_buf);
    let worker = shared.clone();
    jobs.run_with_timeout(
        SAVE_JOB,
        Duration::from_secs(180),
        move |token| {
            let Some(target) = crate::tools::save_dialog(
                &title,
                directory.as_deref(),
                &default_name,
                &filter_name,
                extension,
            ) else {
                return Ok(None);
            };
            token.check()?;
            if same_file(&source, &target) {
                return Err(Issue::new("exif.same_file"));
            }
            crate::tools::save(&target, &bytes)?;
            Ok(Some(target))
        },
        move |app, result| {
            let mut state = lock_unpoisoned(&worker);
            if state.generation != generation {
                return;
            }
            state.saving = false;
            match result {
                Ok(Some(path)) => state.saved = Some(path),
                Ok(None) => {}
                Err(error) => state.message = Some(error),
            }
            present(app, &state);
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let shared: Shared = Arc::new(Mutex::new(State::default()));
    present(app, &lock_unpoisoned(&shared));
    let ui = app.global::<ImageExif>();
    {
        let shared = shared.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_open(move || {
            if let Some(app) = weak.upgrade() {
                choose_file(&app, &jobs, shared.clone());
            }
        });
    }
    {
        let shared = shared.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_process(move || {
            if let Some(app) = weak.upgrade() {
                process(&app, &jobs, shared.clone());
            }
        });
    }
    {
        let shared = shared.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_save(move || {
            if let Some(app) = weak.upgrade() {
                save(&app, &jobs, shared.clone());
            }
        });
    }
    {
        let shared = shared.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_clear(move || {
            let Some(app) = weak.upgrade() else { return };
            jobs.cancel(LOAD_JOB);
            jobs.cancel(PROCESS_JOB);
            jobs.cancel(SAVE_JOB);
            let mut state = lock_unpoisoned(&shared);
            state.generation += 1;
            state.loading = false;
            state.busy = false;
            state.saving = false;
            state.loaded = None;
            state.processed = None;
            state.saved = None;
            state.message = None;
            present(&app, &state);
        });
    }
    {
        let weak = app.as_weak();
        ui.on_copy(move |text| {
            if let Some(app) = weak.upgrade() {
                app.global::<Tools>().invoke_copy(text);
            }
        });
    }
    {
        let shared = shared.clone();
        let handle = jobs.clone();
        jobs.on_files("image_exif", move |app, paths| {
            let Some(first) = paths.first().cloned() else {
                return;
            };
            let message = if paths.len() > 1 {
                Some(Issue::new("exif.single_file"))
            } else {
                None
            };
            load_file(app, &handle, shared.clone(), first, message);
        });
    }
}
