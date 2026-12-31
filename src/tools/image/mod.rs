pub mod codec;
pub mod color_picker;
pub mod exif;
pub(crate) mod files;
mod helpers;
mod preferences;
mod present;
mod process;
pub mod qr_code;

use crate::services::config::LogLevel;
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, model, tr};
use crate::{AppWindow, ImageBatch, ImageSession};
use image::RgbaImage;
use sha2::{Digest, Sha256};
use slint::ComponentHandle;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use helpers::read_source;
pub(crate) use helpers::size_text;
pub use preferences::{self_check, sync_preferences, update_preferences};
use present::{options, present, profile, refresh_preview, thumb};
use process::{extract, process, save_batch};

const IDS: [&str; 2] = ["image_compress", "image_convert"];
const QUEUE_LIMIT: usize = 128;
const RESULT_LIMIT: usize = 256 * 1024 * 1024;
const THUMB: u32 = 320;
const OPEN_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "bmp", "ico", "gif", "tif", "tiff", "tga", "qoi",
];
type Shared = Arc<Mutex<Batch>>;

#[derive(Clone)]
struct Output {
    bytes: Arc<Vec<u8>>,
    format: codec::Format,
    preview: RgbaImage,
    saved: Option<PathBuf>,
    save_error: Option<Issue>,
}

struct Record {
    path: PathBuf,
    size: usize,
    dimensions: (u32, u32),
    format: Option<codec::Format>,
    layers: Vec<(u32, u32)>,
    layer: usize,
    preview: Option<RgbaImage>,
    result: Option<Output>,
    error: Option<Issue>,
    processing: bool,
    signature: Option<[u8; 32]>,
}

#[derive(Default)]
struct Batch {
    records: Vec<Record>,
    selected: usize,
    busy: bool,
    importing: bool,
    saving: bool,
    stopping: bool,
    completed: usize,
    generation: u64,
    message: Option<Issue>,
    directory: Option<PathBuf>,
    profile: String,
}

fn job(index: usize, phase: &str) -> String {
    format!("{}.{phase}", IDS[index])
}
fn valid(index: i32) -> Option<usize> {
    usize::try_from(index).ok().filter(|i| *i < 2)
}

fn log_summary(
    jobs: &Jobs,
    event: &'static str,
    index: usize,
    total: usize,
    reasons: impl Iterator<Item = &'static str>,
) {
    let mut reasons = reasons.collect::<Vec<_>>();
    let failed = reasons.len();
    reasons.sort_unstable();
    reasons.dedup();
    jobs.log(
        if failed > 0 {
            LogLevel::Warn
        } else {
            LogLevel::Info
        },
        event,
        &[
            ("tool", IDS[index]),
            ("total", &total.to_string()),
            ("failed", &failed.to_string()),
            ("reasons", &reasons.join(",")),
        ],
    );
}

fn stop(app: &AppWindow, jobs: &Jobs, index: usize, shared: &Shared) {
    {
        let mut s = lock_unpoisoned(shared);
        if s.saving {
            s.stopping = true;
            s.message = Some(Issue::new("image.stopping"));
            present(app, index, &s);
            return;
        }
    }
    for phase in ["import", "process", "preview", "save", "extract"] {
        jobs.cancel(&job(index, phase));
    }
    let mut s = lock_unpoisoned(shared);
    s.generation += 1;
    s.busy = false;
    s.importing = false;
    s.saving = false;
    for r in &mut s.records {
        r.processing = false;
    }
    s.message = Some(Issue::new("tool.cancelled"));
    present(app, index, &s);
}

fn add(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let generation = {
        let mut s = lock_unpoisoned(&shared);
        if s.busy || s.saving || s.importing {
            return;
        }
        s.importing = true;
        s.message = None;
        s.generation += 1;
        present(app, index, &s);
        s.generation
    };
    let worker = shared.clone();
    let reporter = jobs.clone();
    jobs.run_with_timeout(
        &job(index, "import"),
        Duration::from_secs(1800),
        move |token| {
            let expanded = files::expand(paths, QUEUE_LIMIT, &token)?;
            for path in expanded.paths {
                token.check()?;
                {
                    let s = lock_unpoisoned(&worker);
                    if s.generation != generation {
                        return Err(Issue::new("tool.cancelled"));
                    }
                    if s.records.iter().any(|r| r.path == path) {
                        continue;
                    }
                    if s.records.len() >= QUEUE_LIMIT {
                        return Err(Issue::new("image.queue_limit").with("max", QUEUE_LIMIT));
                    }
                }
                let mut record = Record {
                    path: path.clone(),
                    size: 0,
                    dimensions: (0, 0),
                    format: None,
                    layers: Vec::new(),
                    layer: 0,
                    preview: None,
                    result: None,
                    error: None,
                    processing: false,
                    signature: None,
                };
                match read_source(&path, None).and_then(|bytes| {
                    record.size = bytes.len();
                    record.signature = Some(Sha256::digest(&bytes).into());
                    codec::decode(&bytes)
                }) {
                    Ok(decoded) => {
                        record.format = Some(decoded.format);
                        record.layers = decoded.layers.iter().map(|l| l.dimensions()).collect();
                        record.layer = decoded
                            .layers
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, l)| u64::from(l.width()) * u64::from(l.height()))
                            .map(|(i, _)| i)
                            .unwrap_or_default();
                        let layer = &decoded.layers[record.layer];
                        record.dimensions = layer.dimensions();
                        record.preview = Some(thumb(layer));
                    }
                    Err(e) => record.error = Some(e),
                }
                {
                    let mut s = lock_unpoisoned(&worker);
                    token.check()?;
                    if s.generation != generation {
                        return Err(Issue::new("tool.cancelled"));
                    }
                    s.records.push(record);
                }
                let state = worker.clone();
                token.update(move |app| present(app, index, &lock_unpoisoned(&state)));
            }
            if let Some(issue) = expanded.issue {
                Err(issue)
            } else {
                Ok(())
            }
        },
        move |app, result| {
            let mut s = lock_unpoisoned(&shared);
            if s.generation != generation {
                return;
            }
            s.importing = false;
            log_summary(
                &reporter,
                "image.import.summary",
                index,
                s.records.len(),
                s.records
                    .iter()
                    .filter_map(|record| record.error.as_ref().map(Issue::key)),
            );
            if let Err(e) = result {
                s.message = Some(e);
            }
            present(app, index, &s);
        },
    );
}

fn choose_files(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared, folder: bool) {
    if lock_unpoisoned(&shared).busy {
        return;
    }
    let title = tr(
        app,
        if folder {
            "image.add_folder"
        } else {
            "image.add_files"
        },
    )
    .to_string();
    let filter = tr(app, "image.image_filter").to_string();
    let state = shared.clone();
    let handle = jobs.clone();
    jobs.run(
        &job(index, "dialog"),
        move |_| {
            let dialog = rfd::FileDialog::new().set_title(title);
            Ok(if folder {
                dialog.pick_folder().map(|p| vec![p])
            } else {
                dialog.add_filter(filter, OPEN_EXTENSIONS).pick_files()
            })
        },
        move |app, result| match result {
            Ok(Some(paths)) => add(app, &handle, index, state, paths),
            Err(e) => {
                let mut s = lock_unpoisoned(&shared);
                s.message = Some(e);
                present(app, index, &s);
            }
            _ => {}
        },
    );
}

fn choose_directory(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
    let title = tr(app, "image.directory").to_string();
    jobs.run(
        &job(index, "directory"),
        move |_| Ok(rfd::FileDialog::new().set_title(title).pick_folder()),
        move |app, result| {
            let mut s = lock_unpoisoned(&shared);
            match result {
                Ok(Some(path)) => {
                    s.directory = Some(path);
                    s.message = None;
                }
                Err(e) => s.message = Some(e),
                _ => {}
            }
            present(app, index, &s);
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let states: [Shared; 2] = std::array::from_fn(|_| Arc::new(Mutex::new(Batch::default())));
    let ui = app.global::<ImageBatch>();
    ui.set_sessions(model(vec![ImageSession::default(); 2]));
    ui.set_formats(model(
        codec::Format::ALL
            .iter()
            .map(|f| f.label().into())
            .collect(),
    ));
    for (index, id) in IDS.into_iter().enumerate() {
        let s = states[index].clone();
        let j = jobs.clone();
        jobs.on_files(id, move |app, paths| add(app, &j, index, s.clone(), paths));
    }
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_open(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            choose_files(&app, &j, i, s[i].clone(), false);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_folder(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            choose_files(&app, &j, i, s[i].clone(), true);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_directory(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            choose_directory(&app, &j, i, s[i].clone());
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_stop(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            stop(&app, &j, i, &s[i]);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_clear(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            if lock_unpoisoned(&s[i]).saving {
                return;
            }
            stop(&app, &j, i, &s[i]);
            let mut state = lock_unpoisoned(&s[i]);
            state.records.clear();
            state.selected = 0;
            state.completed = 0;
            state.message = None;
            present(&app, i, &state);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    ui.on_select(move |i, row| {
        if let (Some(app), Some(i), Ok(row)) = (weak.upgrade(), valid(i), usize::try_from(row)) {
            let mut state = lock_unpoisoned(&s[i]);
            if row >= state.records.len() {
                return;
            }
            state.selected = row;
            present(&app, i, &state);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_layer(move |i, layer| {
        if let (Some(app), Some(i), Ok(layer)) = (weak.upgrade(), valid(i), usize::try_from(layer))
        {
            let row = lock_unpoisoned(&s[i]).selected;
            refresh_preview(&app, &j, i, s[i].clone(), row, layer);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_remove(move |i, row| {
        if let (Some(app), Some(i), Ok(row)) = (weak.upgrade(), valid(i), usize::try_from(row)) {
            if lock_unpoisoned(&s[i]).saving {
                return;
            }
            stop(&app, &j, i, &s[i]);
            let mut state = lock_unpoisoned(&s[i]);
            if row < state.records.len() {
                state.records.remove(row);
            }
            state.completed = state.completed.min(state.records.len());
            state.selected = state.selected.min(state.records.len().saturating_sub(1));
            state.message = None;
            present(&app, i, &state);
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_run(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            process(&app, &j, i, s[i].clone());
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_save(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            save_batch(&app, &j, i, s[i].clone());
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_extract(move |i| {
        if let (Some(app), Some(i)) = (weak.upgrade(), valid(i)) {
            extract(&app, &j, i, s[i].clone());
        }
    });
    let weak = app.as_weak();
    let s = states.clone();
    let j = jobs.clone();
    ui.on_settings(move || {
        if let Some(app) = weak.upgrade() {
            for (i, shared) in s.iter().enumerate() {
                let key = profile(&options(&app, i));
                if lock_unpoisoned(shared).saving {
                    continue;
                }
                if lock_unpoisoned(shared).profile != key {
                    stop(&app, &j, i, shared);
                    let mut state = lock_unpoisoned(shared);
                    state.profile = key;
                    state.completed = 0;
                    for r in &mut state.records {
                        r.result = None;
                        r.processing = false;
                        if r.format.is_some() {
                            r.error = None;
                        }
                    }
                    state.message = None;
                    present(&app, i, &state);
                } else {
                    present(&app, i, &lock_unpoisoned(shared));
                }
            }
        }
    });
}
