use super::process::{preview_pair, read_source};
use super::{Batch, Shared, THUMB, job};
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, model, tr};
use crate::{AppWindow, ImageBatch, ImageOptions, ImageSession, PictureRow};
use image::RgbaImage;
use slint::{ComponentHandle, Image, Model, SharedPixelBuffer};

fn size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn thumb(pixels: &RgbaImage) -> RgbaImage {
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

pub(super) fn options(app: &AppWindow, index: usize) -> ImageOptions {
    app.global::<ImageBatch>()
        .get_options()
        .row_data(index)
        .unwrap_or_default()
}

pub(super) fn profile(o: &ImageOptions) -> String {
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

pub(super) fn present(app: &AppWindow, index: usize, state: &Batch) {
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

pub(super) fn refresh_preview(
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
    let record_signature = signature;
    jobs.run(
        &job(index, "preview"),
        move |token| {
            let decoded = super::codec::decode(&read_source(&path, signature)?)?;
            token.check()?;
            let layer = decoded
                .layers
                .get(layer)
                .ok_or_else(|| Issue::new("image.changed"))?;
            if let Some(bytes) = result_bytes {
                let reopened = super::codec::decode(&bytes)?;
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
                || s.records
                    .get(row)
                    .is_none_or(|r| r.layer != layer || r.signature != record_signature)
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
                Err(e) => {
                    if s.selected == row {
                        s.message = Some(e);
                    }
                }
            }
            if s.selected == row {
                present(app, index, &s);
            }
        },
    );
}
