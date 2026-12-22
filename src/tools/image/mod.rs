pub mod codec;
mod files;

use crate::services::config::{ImageSettings, LogLevel, ToolPreferences};
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, model, read, tr};
use crate::{AppWindow, ImageBatch, ImageOptions, ImageSession, PictureRow};
use image::{RgbaImage, imageops};
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Image, Model, SharedPixelBuffer};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const IDS: [&str; 2] = ["image_compress", "image_convert"];
const QUEUE_LIMIT: usize = 128;
const RESULT_LIMIT: usize = 256 * 1024 * 1024;
const THUMB: u32 = 320;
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
fn size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}
fn thumb(pixels: &RgbaImage) -> RgbaImage {
    let (w, h) = pixels.dimensions();
    if w.max(h) <= THUMB {
        pixels.clone()
    } else {
        image::DynamicImage::ImageRgba8(pixels.clone())
            .thumbnail(THUMB, THUMB)
            .into_rgba8()
    }
}
fn image(pixels: Option<&RgbaImage>) -> Image {
    pixels
        .map(|p| {
            Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
                p.as_raw(),
                p.width(),
                p.height(),
            ))
        })
        .unwrap_or_default()
}
fn board() -> Image {
    let p = RgbaImage::from_fn(16, 16, |x, y| {
        let g = if (x / 8 + y / 8) % 2 == 0 { 215 } else { 237 };
        image::Rgba([g, g, g, 255])
    });
    image(Some(&p))
}

fn options(app: &AppWindow, index: usize) -> ImageOptions {
    app.global::<ImageBatch>()
        .get_options()
        .row_data(index)
        .unwrap_or_default()
}
fn profile(o: &ImageOptions) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}{}{}{}{}{}{}|{}",
        o.format,
        o.quality,
        o.compression,
        o.resize,
        o.width,
        o.height,
        o.keep_ratio,
        o.background,
        o.keep_metadata,
        o.ico16,
        o.ico24,
        o.ico32,
        o.ico48,
        o.ico64,
        o.ico128,
        o.ico256,
        o.custom_sizes
    )
}

fn present(app: &AppWindow, index: usize, state: &Batch) {
    let api = app.global::<ImageBatch>();
    let o = options(app, index);
    let rows = state
        .records
        .iter()
        .map(|r| {
            let name = r
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let status = if r.processing {
                tr(app, "image.processing")
            } else if let Some(e) = &r.error {
                e.text(app)
            } else if let Some(result) = &r.result {
                if let Some(e) = &result.save_error {
                    e.text(app)
                } else {
                    tr(
                        app,
                        if result.saved.is_some() {
                            "image.saved"
                        } else {
                            "image.processed"
                        },
                    )
                }
            } else {
                tr(app, "image.ready")
            };
            PictureRow {
                name: name.into(),
                details: r
                    .format
                    .map(|f| format!("{}  {} x {}", f.label(), r.dimensions.0, r.dimensions.1))
                    .unwrap_or_default()
                    .into(),
                original_size: size(r.size).into(),
                result_size: r
                    .result
                    .as_ref()
                    .map(|v| size(v.bytes.len()))
                    .unwrap_or_default()
                    .into(),
                change: r
                    .result
                    .as_ref()
                    .map(|v| {
                        format!(
                            "{:+.1}%",
                            (v.bytes.len() as f64 / r.size.max(1) as f64 - 1.0) * 100.0
                        )
                    })
                    .unwrap_or_default()
                    .into(),
                status,
                output: r
                    .result
                    .as_ref()
                    .map(|v| {
                        v.saved
                            .as_ref()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_else(|| {
                                format!(
                                    "{}{}.{}",
                                    r.path.file_stem().unwrap_or_default().to_string_lossy(),
                                    o.suffix,
                                    v.format.extension()
                                )
                            })
                    })
                    .unwrap_or_default()
                    .into(),
            }
        })
        .collect();
    let selected = state.records.get(state.selected);
    let source = selected.and_then(|r| r.preview.as_ref());
    let output = selected.and_then(|r| r.result.as_ref()).map(|r| &r.preview);
    let failed = state
        .records
        .iter()
        .filter(|r| {
            r.error
                .as_ref()
                .is_some_and(|e| !matches!(e.key, "image.animated" | "image.multiframe"))
        })
        .count();
    let skipped = state
        .records
        .iter()
        .filter(|r| {
            r.error
                .as_ref()
                .is_some_and(|e| matches!(e.key, "image.animated" | "image.multiframe"))
        })
        .count();
    let success = state.records.iter().filter(|r| r.result.is_some()).count();
    let session = ImageSession {
        rows: model(rows),
        selected: state.selected as i32,
        busy: state.busy,
        importing: state.importing,
        saving: state.saving,
        message: state
            .message
            .as_ref()
            .map(|e| e.text(app))
            .unwrap_or_default(),
        completed: state.completed as i32,
        total: state.records.len() as i32,
        success: success as i32,
        failed: failed as i32,
        skipped: skipped as i32,
        original: image(source),
        result: image(output),
        board: board(),
        layers: model(
            selected
                .map(|r| {
                    r.layers
                        .iter()
                        .map(|(w, h)| format!("{w} x {h}").into())
                        .collect()
                })
                .unwrap_or_default(),
        ),
        layer: selected.map(|r| r.layer as i32).unwrap_or_default(),
        can_save: state
            .records
            .iter()
            .any(|r| r.result.as_ref().is_some_and(|v| v.saved.is_none())),
        output_directory: state
            .directory
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
        details: selected
            .map(|r| r.path.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
        metadata_note: format!(
            "{}\n{}",
            tr(
                app,
                if o.keep_metadata {
                    "image.metadata_keep_note"
                } else {
                    "image.metadata_remove_note"
                }
            ),
            tr(app, "image.depth_note")
        )
        .into(),
        source_format: selected
            .and_then(|r| r.format)
            .map(|f| f.index())
            .unwrap_or(-1),
    };
    api.get_sessions().set_row_data(index, session);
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
            if let Err(e) = result {
                s.message = Some(e);
            }
            present(app, index, &s);
        },
    );
}

fn refresh_preview(
    app: &AppWindow,
    jobs: &Jobs,
    index: usize,
    shared: Shared,
    row: usize,
    layer: usize,
) {
    let (path, signature, generation, result_bytes) = {
        let mut s = lock_unpoisoned(&shared);
        if s.importing || s.busy || s.saving {
            return;
        }
        let Some(r) = s.records.get_mut(row) else {
            return;
        };
        if layer >= r.layers.len() {
            return;
        }
        if layer != r.layer {
            r.preview = None;
        }
        r.layer = layer;
        s.selected = row;
        s.message = None;
        present(app, index, &s);
        (
            s.records[row].path.clone(),
            s.records[row].signature,
            s.generation,
            s.records[row].result.as_ref().map(|r| r.bytes.clone()),
        )
    };
    let worker = shared.clone();
    jobs.run(
        &job(index, "preview"),
        move |token| {
            let decoded = codec::decode(&read_source(&path, signature)?)?;
            token.check()?;
            let layer = decoded
                .layers
                .get(layer)
                .ok_or_else(|| Issue::new("image.changed"))?;
            if let Some(bytes) = result_bytes {
                let reopened = codec::decode(&bytes)?;
                token.check()?;
                let (original, preview) = preview_pair(layer, reopened.best_layer());
                Ok((original, Some(preview)))
            } else {
                Ok((thumb(layer), None))
            }
        },
        move |app, result| {
            let mut s = lock_unpoisoned(&worker);
            if s.generation != generation
                || s.selected != row
                || s.records.get(row).is_none_or(|r| r.layer != layer)
            {
                return;
            }
            match result {
                Ok((original, preview)) => {
                    let record = &mut s.records[row];
                    record.preview = Some(original);
                    if let (Some(output), Some(preview)) = (record.result.as_mut(), preview) {
                        output.preview = preview;
                    }
                }
                Err(e) => s.message = Some(e),
            }
            present(app, index, &s);
        },
    );
}

fn choose_files(_app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared, folder: bool) {
    if lock_unpoisoned(&shared).busy {
        return;
    }
    let state = shared.clone();
    let handle = jobs.clone();
    jobs.run(
        &job(index, "dialog"),
        move |_| {
            let dialog = rfd::FileDialog::new();
            Ok(if folder {
                dialog.pick_folder().map(|p| vec![p])
            } else {
                dialog.pick_files()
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
    jobs.run(
        &job(index, "directory"),
        move |_| Ok(rfd::FileDialog::new().pick_folder()),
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
    let _ = app;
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
                    for r in &mut state.records {
                        r.result = None;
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

fn parse_options(o: &ImageOptions, format: codec::Format) -> Result<codec::Options, Issue> {
    let quality = if format == codec::Format::Jpeg {
        o.quality
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=100).contains(n))
            .ok_or_else(|| Issue::new("image.quality_invalid"))?
    } else {
        85
    };
    let dimension = |s: &str| -> Result<Option<u32>, Issue> {
        if s.trim().is_empty() {
            Ok(None)
        } else {
            s.trim()
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=8192).contains(n))
                .map(Some)
                .ok_or_else(|| Issue::new("image.resize_invalid"))
        }
    };
    let resizing = o.resize && format != codec::Format::Ico;
    let (width, height) = if resizing {
        (dimension(&o.width)?, dimension(&o.height)?)
    } else {
        (None, None)
    };
    if resizing
        && (width.is_none() && height.is_none()
            || !o.keep_ratio && (width.is_none() || height.is_none()))
    {
        return Err(Issue::new("image.resize_invalid"));
    }
    let mut ico_sizes = Vec::new();
    for (enabled, edge) in [
        (o.ico16, 16),
        (o.ico24, 24),
        (o.ico32, 32),
        (o.ico48, 48),
        (o.ico64, 64),
        (o.ico128, 128),
        (o.ico256, 256),
    ] {
        if enabled {
            ico_sizes.push(edge);
        }
    }
    if format == codec::Format::Ico {
        for s in o
            .custom_sizes
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|s| !s.is_empty())
        {
            let edge = s
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=256).contains(n))
                .ok_or_else(|| Issue::new("image.ico_sizes_invalid"))?;
            ico_sizes.push(edge);
        }
        ico_sizes.sort_unstable();
        ico_sizes.dedup();
        if ico_sizes.is_empty() {
            return Err(Issue::new("image.ico_sizes_invalid"));
        }
    }
    Ok(codec::Options {
        format,
        quality,
        compression: o.compression.clamp(0, 2) as u8,
        width,
        height,
        keep_ratio: o.keep_ratio,
        background: if o.background == 1 {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        },
        ico_sizes,
        keep_metadata: o.keep_metadata,
    })
}

fn read_source(path: &Path, signature: Option<[u8; 32]>) -> Result<Vec<u8>, Issue> {
    let bytes = read(path, codec::FILE_LIMIT).map_err(|e| {
        if e.key == "tool.limit" {
            Issue::new("image.large").with("max", codec::FILE_LIMIT / 1024 / 1024)
        } else {
            e
        }
    })?;
    if signature.is_some_and(|expected| expected != <[u8; 32]>::from(Sha256::digest(&bytes))) {
        return Err(Issue::new("image.changed"));
    }
    Ok(bytes)
}

// 将两幅图放在同一尺寸的透明画布上，预览保持相同像素比例
fn preview_pair(source: &RgbaImage, result: &RgbaImage) -> (RgbaImage, RgbaImage) {
    let width = source.width().max(result.width());
    let height = source.height().max(result.height());
    let scale = (THUMB as f64 / f64::from(width.max(height))).min(1.0);
    let w = (f64::from(width) * scale).round().max(1.0) as u32;
    let h = (f64::from(height) * scale).round().max(1.0) as u32;
    let frame = |p: &RgbaImage| {
        let pw = (f64::from(p.width()) * scale).round().max(1.0) as u32;
        let ph = (f64::from(p.height()) * scale).round().max(1.0) as u32;
        let p = imageops::resize(p, pw.min(w), ph.min(h), imageops::FilterType::Triangle);
        let mut canvas = RgbaImage::new(w, h);
        imageops::overlay(
            &mut canvas,
            &p,
            i64::from((w - p.width()) / 2),
            i64::from((h - p.height()) / 2),
        );
        canvas
    };
    (frame(source), frame(result))
}

fn process(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
    let o = options(app, index);
    let setup = (|| {
        let s = lock_unpoisoned(&shared);
        if s.busy || s.importing || s.saving {
            return Ok(None);
        }
        if s.records.is_empty() {
            return Err(Issue::new("image.empty"));
        }
        let target =
            codec::Format::from_index(o.format).ok_or_else(|| Issue::new("image.unsupported"))?;
        parse_options(&o, target)?;
        let inputs = s
            .records
            .iter()
            .enumerate()
            .filter_map(|(id, r)| {
                r.format.map(|f| {
                    (
                        id,
                        r.path.clone(),
                        r.layer,
                        if index == 0 { f } else { target },
                        r.signature,
                    )
                })
            })
            .collect::<Vec<_>>();
        Ok(Some(inputs))
    })();
    let inputs = match setup {
        Ok(Some(i)) => i,
        Ok(None) => return,
        Err(e) => {
            jobs.log(
                LogLevel::Warn,
                "image.process.rejected",
                &[("tool", IDS[index]), ("reason", e.key())],
            );
            let mut s = lock_unpoisoned(&shared);
            s.message = Some(e);
            present(app, index, &s);
            return;
        }
    };
    let generation = {
        let mut s = lock_unpoisoned(&shared);
        s.generation += 1;
        s.busy = true;
        s.message = None;
        s.completed = s.records.len() - inputs.len();
        s.profile = profile(&o);
        for r in &mut s.records {
            r.result = None;
            if r.format.is_some() {
                r.error = None;
                r.processing = true;
            }
        }
        present(app, index, &s);
        s.generation
    };
    let worker = shared.clone();
    let reporter = jobs.clone();
    jobs.run_with_timeout(
        &job(index, "process"),
        Duration::from_secs(1800),
        move |token| {
            let mut retained = 0;
            for (id, path, layer, format, signature) in inputs {
                token.check()?;
                let result = (|| {
                    let settings = parse_options(&o, format)?;
                    let decoded = codec::decode(&read_source(&path, signature)?)?;
                    let preview_source = decoded
                        .layers
                        .get(layer)
                        .ok_or_else(|| Issue::new("image.changed"))?;
                    // 已有图层只影响预览与提取，处理始终使用像素最多的源图层
                    let source = decoded.best_layer();
                    token.check()?;
                    let bytes = codec::encode(source, &settings, &decoded.metadata)?;
                    if retained + bytes.len() > RESULT_LIMIT {
                        return Err(Issue::new("image.result_limit"));
                    }
                    token.check()?;
                    let reopened = codec::decode(&bytes)?;
                    let (original, preview) = preview_pair(preview_source, reopened.best_layer());
                    Ok((bytes, original, preview))
                })();
                {
                    let mut s = lock_unpoisoned(&worker);
                    token.check()?;
                    if s.generation != generation {
                        return Err(Issue::new("tool.cancelled"));
                    }
                    let r = &mut s.records[id];
                    r.processing = false;
                    match result {
                        Ok((bytes, original, preview)) => {
                            retained += bytes.len();
                            r.preview = Some(original);
                            r.result = Some(Output {
                                bytes: Arc::new(bytes),
                                format,
                                preview,
                                saved: None,
                                save_error: None,
                            });
                        }
                        Err(e) => r.error = Some(e),
                    }
                    s.completed += 1;
                }
                let state = worker.clone();
                token.update(move |app| present(app, index, &lock_unpoisoned(&state)));
            }
            Ok(())
        },
        move |app, result| {
            let mut s = lock_unpoisoned(&shared);
            if s.generation != generation {
                return;
            }
            s.busy = false;
            for r in &mut s.records {
                r.processing = false;
            }
            if result.is_ok() {
                let mut reasons: Vec<_> = s
                    .records
                    .iter()
                    .filter_map(|record| record.error.as_ref().map(Issue::key))
                    .collect();
                let failed = reasons.len();
                reasons.sort_unstable();
                reasons.dedup();
                reporter.log(
                    if failed > 0 {
                        LogLevel::Warn
                    } else {
                        LogLevel::Info
                    },
                    "image.process.summary",
                    &[
                        ("tool", IDS[index]),
                        ("total", &s.records.len().to_string()),
                        ("failed", &failed.to_string()),
                        ("reasons", &reasons.join(",")),
                    ],
                );
            }
            s.message = Some(match result {
                Ok(()) => Issue::new("image.done"),
                Err(e) => e,
            });
            present(app, index, &s);
        },
    );
}

fn save_batch(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
    let o = options(app, index);
    let setup = (|| {
        if !files::valid_suffix(&o.suffix) {
            return Err(Issue::new("image.suffix_invalid"));
        }
        let mut s = lock_unpoisoned(&shared);
        if s.busy || s.importing || s.saving {
            return Ok(None);
        }
        if !o.same_directory && s.directory.is_none() {
            return Err(Issue::new("image.choose_directory"));
        }
        let inputs = s
            .records
            .iter()
            .enumerate()
            .filter_map(|(id, r)| {
                r.result
                    .as_ref()
                    .filter(|v| v.saved.is_none())
                    .map(|v| (id, r.path.clone(), v.bytes.clone(), v.format))
            })
            .collect::<Vec<_>>();
        if inputs.is_empty() {
            return Err(Issue::new("image.no_result"));
        }
        s.saving = true;
        s.message = None;
        present(app, index, &s);
        Ok(Some((inputs, s.directory.clone(), s.generation)))
    })();
    let (inputs, directory, generation) = match setup {
        Ok(Some(i)) => i,
        Ok(None) => return,
        Err(e) => {
            jobs.log(
                LogLevel::Warn,
                "image.save.rejected",
                &[("tool", IDS[index]), ("reason", e.key())],
            );
            let mut s = lock_unpoisoned(&shared);
            s.message = Some(e);
            present(app, index, &s);
            return;
        }
    };
    let worker = shared.clone();
    jobs.run_with_timeout(
        &job(index, "save"),
        Duration::from_secs(1800),
        move |token| {
            let mut failures = 0;
            for (id, path, bytes, format) in inputs {
                token.check()?;
                let dir = if o.same_directory {
                    path.parent()
                } else {
                    directory.as_deref()
                }
                .ok_or_else(|| Issue::new("tool.write"))?;
                let result = files::save_unique(
                    dir,
                    &path.file_stem().unwrap_or_default().to_string_lossy(),
                    &o.suffix,
                    format.extension(),
                    &bytes,
                );
                {
                    let mut s = lock_unpoisoned(&worker);
                    if s.generation != generation {
                        return Err(Issue::new("tool.cancelled"));
                    }
                    if let Some(output) = s.records[id].result.as_mut() {
                        match result {
                            Ok(path) => {
                                output.saved = Some(path);
                                output.save_error = None;
                            }
                            Err(e) => {
                                failures += 1;
                                output.save_error = Some(e);
                            }
                        }
                    }
                    if s.stopping {
                        return Err(Issue::new("tool.cancelled"));
                    }
                }
                let state = worker.clone();
                token.update(move |app| present(app, index, &lock_unpoisoned(&state)));
            }
            if failures > 0 {
                Err(Issue::new("image.save_partial"))
            } else {
                Ok(())
            }
        },
        move |app, result| {
            let mut s = lock_unpoisoned(&shared);
            if s.generation != generation {
                return;
            }
            s.saving = false;
            s.stopping = false;
            s.message = Some(match result {
                Ok(()) => Issue::new("image.saved"),
                Err(e) => e,
            });
            present(app, index, &s);
        },
    );
}

fn extract(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
    let input = {
        let s = lock_unpoisoned(&shared);
        if s.busy || s.saving || s.importing {
            return;
        }
        s.records
            .get(s.selected)
            .map(|r| (r.path.clone(), r.layer, r.signature, s.generation))
    };
    let Some((source, layer, signature, generation)) = input else {
        return;
    };
    let default_name = format!(
        "{}_layer_{}.png",
        source.file_stem().unwrap_or_default().to_string_lossy(),
        layer + 1
    );
    let title = tr(app, "image.extract").to_string();
    jobs.run(
        &job(index, "extract"),
        move |token| {
            let Some(path) = rfd::FileDialog::new()
                .set_title(title)
                .set_file_name(default_name)
                .add_filter("PNG", &["png"])
                .save_file()
            else {
                return Ok(None);
            };
            token.check()?;
            let decoded = codec::decode(&read_source(&source, signature)?)?;
            let pixels = decoded
                .layers
                .get(layer)
                .ok_or_else(|| Issue::new("image.changed"))?;
            let bytes = codec::encode(
                pixels,
                &codec::Options {
                    format: codec::Format::Png,
                    ..Default::default()
                },
                &codec::Metadata::default(),
            )?;
            token.check()?;
            let dir = path.parent().ok_or_else(|| Issue::new("tool.write"))?;
            let path = files::save_unique(
                dir,
                &path.file_stem().unwrap_or_default().to_string_lossy(),
                "",
                "png",
                &bytes,
            )?;
            Ok(Some(path))
        },
        move |app, result| {
            let mut s = lock_unpoisoned(&shared);
            if s.generation != generation {
                return;
            }
            match result {
                Ok(Some(_)) => s.message = Some(Issue::new("image.saved")),
                Err(e) => s.message = Some(e),
                _ => {}
            }
            present(app, index, &s);
        },
    );
}

fn from_settings(s: &ImageSettings) -> ImageOptions {
    ImageOptions {
        format: i32::from(s.format),
        quality: s.quality.to_string().into(),
        compression: i32::from(s.compression),
        resize: s.resize,
        width: if s.width == 0 {
            String::new()
        } else {
            s.width.to_string()
        }
        .into(),
        height: if s.height == 0 {
            String::new()
        } else {
            s.height.to_string()
        }
        .into(),
        keep_ratio: s.keep_ratio,
        background: i32::from(s.background),
        keep_metadata: s.keep_metadata,
        suffix: s.suffix.as_str().into(),
        same_directory: s.same_directory,
        ico16: s.ico_sizes.contains(&16),
        ico24: s.ico_sizes.contains(&24),
        ico32: s.ico_sizes.contains(&32),
        ico48: s.ico_sizes.contains(&48),
        ico64: s.ico_sizes.contains(&64),
        ico128: s.ico_sizes.contains(&128),
        ico256: s.ico_sizes.contains(&256),
        custom_sizes: s.custom_sizes.as_str().into(),
    }
}

pub fn sync_preferences(app: &AppWindow, p: &ToolPreferences) {
    app.global::<ImageBatch>().set_options(model(vec![
        from_settings(&p.image_compress),
        from_settings(&p.image_convert),
    ]));
    app.global::<ImageBatch>().invoke_settings();
}

pub fn update_preferences(app: &AppWindow, p: &mut ToolPreferences) {
    for (i, s) in [&mut p.image_compress, &mut p.image_convert]
        .into_iter()
        .enumerate()
    {
        let o = options(app, i);
        if let Ok(v) = o.quality.trim().parse::<u8>()
            && (1..=100).contains(&v)
        {
            s.quality = v;
        }
        if (0..=8).contains(&o.format) {
            s.format = o.format as u8;
        }
        if (0..=2).contains(&o.compression) {
            s.compression = o.compression as u8;
        }
        for (input, value) in [(&o.width, &mut s.width), (&o.height, &mut s.height)] {
            if input.trim().is_empty() {
                *value = 0;
            } else if let Ok(n) = input.trim().parse::<u32>()
                && (1..=8192).contains(&n)
            {
                *value = n;
            }
        }
        s.resize = o.resize;
        s.keep_ratio = o.keep_ratio;
        s.background = u8::from(o.background == 1);
        s.keep_metadata = o.keep_metadata;
        s.same_directory = o.same_directory;
        if files::valid_suffix(&o.suffix) {
            s.suffix = o.suffix.to_string();
        }
        s.ico_sizes = [
            (o.ico16, 16),
            (o.ico24, 24),
            (o.ico32, 32),
            (o.ico48, 48),
            (o.ico64, 64),
            (o.ico128, 128),
            (o.ico256, 256),
        ]
        .into_iter()
        .filter_map(|(b, n)| b.then_some(n))
        .collect();
        if o.custom_sizes.len() <= 1024
            && o.custom_sizes
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .filter(|v| !v.is_empty())
                .all(|v| v.parse::<u16>().is_ok_and(|n| (1..=256).contains(&n)))
        {
            s.custom_sizes = o.custom_sizes.to_string();
        }
    }
}

pub fn self_check(work: &Path) -> Result<(), Box<dyn std::error::Error>> {
    codec::self_check().map_err(|e| e.key)?;
    std::fs::create_dir_all(work)?;
    let dir = tempfile::tempdir_in(work)?;
    let source = RgbaImage::from_fn(48, 32, |x, y| {
        let alpha = if !(8..40).contains(&x) || !(8..24).contains(&y) {
            255
        } else {
            [0, 64, 128, 192][((x - 8) / 8) as usize]
        };
        image::Rgba([(x * 5) as u8, (y * 7) as u8, 128, alpha])
    });
    let mut icc = vec![0; 132];
    icc[..4].copy_from_slice(&132u32.to_be_bytes());
    icc[16..20].copy_from_slice(b"RGB ");
    icc[36..40].copy_from_slice(b"acsp");
    let metadata = codec::Metadata {
        icc: Some(icc),
        exif: Some(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()),
    };
    let reopen = |name: &str,
                  settings: &codec::Options,
                  metadata: &codec::Metadata|
     -> Result<codec::Decoded, Box<dyn std::error::Error>> {
        let format = settings.format;
        let bytes = codec::encode(&source, settings, metadata)
            .map_err(|e| format!("image.self_check.encode:{}:{}", format.label(), e.key))?;
        let path = dir.path().join(format!("{name}.{}", format.extension()));
        std::fs::write(&path, &bytes)?;
        let stored = std::fs::read(path)?;
        if stored != bytes {
            return Err(format!("image.self_check.write_bytes:{}", format.label()).into());
        }
        let decoded = codec::decode(&stored)
            .map_err(|e| format!("image.self_check.decode:{}:{}", format.label(), e.key))?;
        if decoded.format != format {
            return Err(format!("image.self_check.format:{}", format.label()).into());
        }
        Ok(decoded)
    };
    let mut formats = Vec::new();
    for format in codec::Format::ALL {
        let settings = codec::Options {
            format,
            quality: 100,
            ico_sizes: vec![16, 32, 256],
            ..Default::default()
        };
        let reopened = reopen("fixture", &settings, &metadata)?;
        if reopened.metadata.icc.is_some() || reopened.metadata.exif.is_some() {
            return Err(format!("image.self_check.strip_metadata:{}", format.label()).into());
        }
        if format == codec::Format::Ico {
            let dims: Vec<_> = reopened.layers.iter().map(|p| p.dimensions()).collect();
            if dims != [(16, 16), (32, 32), (256, 256)] {
                return Err("image.self_check.ico_layers".into());
            }
            for layer in &reopened.layers {
                let size = layer.width();
                let height = source.height() * size / source.width();
                let top = (size - height) / 2;
                let expected = image::imageops::resize(
                    &source,
                    size,
                    height,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut bounds = (size, size, 0, 0);
                let mut intermediate = false;
                for (x, y, pixel) in layer.enumerate_pixels() {
                    let alpha = if (top..top + height).contains(&y) {
                        expected[(x, y - top)][3]
                    } else {
                        0
                    };
                    if pixel[3] != alpha {
                        return Err(format!("image.self_check.ico_alpha:{size}").into());
                    }
                    intermediate |= (1..255).contains(&pixel[3]);
                    if pixel[3] > 0 {
                        bounds.0 = bounds.0.min(x);
                        bounds.1 = bounds.1.min(y);
                        bounds.2 = bounds.2.max(x);
                        bounds.3 = bounds.3.max(y);
                    }
                }
                if !intermediate
                    || bounds.0.abs_diff(size - bounds.2 - 1) > 1
                    || bounds.1.abs_diff(size - bounds.3 - 1) > 1
                    || bounds.1 == 0
                {
                    return Err(format!("image.self_check.ico_padding:{size}").into());
                }
            }
        } else {
            let layer = reopened.best_layer();
            if reopened.layers.len() != 1 || layer.dimensions() != source.dimensions() {
                return Err(format!("image.self_check.dimensions:{}", format.label()).into());
            }
            let alpha_passed = match format {
                codec::Format::Jpeg => {
                    layer.pixels().all(|p| p[3] == 255)
                        && layer[(12, 12)].0[..3]
                            .iter()
                            .all(|value| value.abs_diff(255) <= 5)
                }
                codec::Format::Gif => {
                    layer.pixels().all(|p| matches!(p[3], 0 | 255))
                        && layer[(12, 12)][3] == 0
                        && layer[(4, 4)][3] == 255
                }
                _ => source
                    .pixels()
                    .zip(layer.pixels())
                    .all(|(expected, actual)| expected[3] == actual[3]),
            };
            if !alpha_passed {
                return Err(format!("image.self_check.alpha:{}", format.label()).into());
            }
        }
        let retention = codec::Options {
            keep_metadata: true,
            ..settings.clone()
        };
        let metadata_scope = if format.supports_metadata() {
            let retained_metadata = codec::Metadata {
                icc: metadata.icc.clone(),
                exif: if format == codec::Format::Tiff {
                    None
                } else {
                    metadata.exif.clone()
                },
            };
            let retained = reopen("metadata", &retention, &retained_metadata)?;
            if retained.metadata.icc != retained_metadata.icc
                || retained.metadata.exif != retained_metadata.exif
            {
                return Err(format!("image.self_check.keep_metadata:{}", format.label()).into());
            }
            if format == codec::Format::Tiff {
                if codec::encode(&source, &retention, &metadata)
                    .err()
                    .is_none_or(|e| e.key != "image.metadata_unsupported")
                {
                    return Err("image.self_check.tiff_exif_rejected".into());
                }
                "ICC only"
            } else {
                "ICC / EXIF"
            }
        } else {
            if codec::encode(&source, &retention, &metadata)
                .err()
                .is_none_or(|e| e.key != "image.metadata_unsupported")
            {
                return Err(
                    format!("image.self_check.metadata_rejected:{}", format.label()).into(),
                );
            }
            "none"
        };
        formats.push(serde_json::json!({
            "format": format.label(),
            "read": true,
            "write": true,
            "reopen": true,
            "alpha": match format {
                codec::Format::Jpeg => "none; white background",
                codec::Format::Gif => "binary",
                _ => "8-bit",
            },
            "alpha_verified": true,
            "metadata": metadata_scope,
            "metadata_verified": true,
            "limitations": "static images; RGBA8 processing; unsupported metadata fails when retention is enabled",
            "parameters": match format {
                codec::Format::Jpeg => "quality 1-100; solid background",
                codec::Format::Png => "lossless; compression 0-2",
                codec::Format::WebP => "lossless",
                codec::Format::Ico => "PNG layers; 1-256 px",
                _ => "static",
            },
        }));
    }
    let report = serde_json::json!({"passed":true,"formats":formats,"ico_layers":true});
    crate::tools::save(
        &work.join("image-capabilities.json"),
        &serde_json::to_vec_pretty(&report)?,
    )
    .map_err(|e| e.key)?;
    Ok(())
}
