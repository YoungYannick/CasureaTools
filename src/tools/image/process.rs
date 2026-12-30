use super::codec;
use super::files;
use super::present::{options, present, profile};
use super::{IDS, Output, RESULT_LIMIT, Shared, THUMB, job};
use crate::services::config::LogLevel;
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, read, tr};
use crate::{AppWindow, ImageOptions};
use image::{RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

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

pub(super) fn read_source(path: &Path, signature: Option<[u8; 32]>) -> Result<Vec<u8>, Issue> {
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
pub(super) fn preview_pair(source: &RgbaImage, result: &RgbaImage) -> (RgbaImage, RgbaImage) {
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

pub(super) fn process(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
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
                super::log_summary(
                    &reporter,
                    "image.process.summary",
                    index,
                    s.records.len(),
                    s.records
                        .iter()
                        .filter_map(|record| record.error.as_ref().map(Issue::key)),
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

pub(super) fn save_batch(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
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
    let reporter = jobs.clone();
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
            if result.is_ok()
                || result
                    .as_ref()
                    .is_err_and(|error| error.key() == "image.save_partial")
            {
                super::log_summary(
                    &reporter,
                    "image.save.summary",
                    index,
                    s.records
                        .iter()
                        .filter(|record| record.result.is_some())
                        .count(),
                    s.records.iter().filter_map(|record| {
                        record.result.as_ref()?.save_error.as_ref().map(Issue::key)
                    }),
                );
            }
            s.message = Some(match result {
                Ok(()) => Issue::new("image.saved"),
                Err(e) => e,
            });
            present(app, index, &s);
        },
    );
}

pub(super) fn extract(app: &AppWindow, jobs: &Jobs, index: usize, shared: Shared) {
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
