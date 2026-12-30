pub(crate) mod qr;

use crate::services::config::LogLevel;
use crate::services::jobs::Jobs;
use crate::services::lock_unpoisoned;
use crate::tools::image::codec;
use crate::tools::{Issue, read, tr};
use crate::{AppWindow, QrCode, Tools};
use image::RgbaImage;
use qr::{Level, QrError, QrMatrix, RecognizeError, Recognized};
use slint::{ComponentHandle, Image, SharedPixelBuffer};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PREVIEW_EDGE: u32 = 360;
const PREVIEW_MAX: u32 = 1024;
const RECOGNIZE_JOB: &str = "qr_code.recognize";
const EXPORT_JOB: &str = "qr_code.export";
const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "ico", "gif", "tif", "tiff", "tga", "qoi",
];

type Shared = Arc<Mutex<RecognizeState>>;

struct GenerateState {
    text: String,
    level: Level,
    scale_text: String,
    quiet_text: String,
    matrix: Option<QrMatrix>,
    scale: u32,
    quiet: u32,
    preview: Image,
    edge: u32,
    text_error: Option<Issue>,
    scale_error: Option<Issue>,
    quiet_error: Option<Issue>,
}

impl GenerateState {
    fn new() -> Self {
        Self {
            text: String::new(),
            level: Level::M,
            scale_text: "8".into(),
            quiet_text: "4".into(),
            matrix: None,
            scale: 8,
            quiet: 4,
            preview: Image::default(),
            edge: 0,
            text_error: None,
            scale_error: None,
            quiet_error: None,
        }
    }
}

#[derive(Default)]
struct RecognizeState {
    generation: u64,
    busy: bool,
    source: Option<RgbaImage>,
    result: Option<Recognized>,
    error: Option<Issue>,
    message: Option<Issue>,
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

fn parse_number(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok()
}

fn recompute(state: &mut GenerateState) {
    state.text_error = None;
    state.scale_error = None;
    state.quiet_error = None;
    state.matrix = None;
    state.preview = Image::default();
    state.edge = 0;
    let scale = match parse_number(&state.scale_text) {
        Some(value) if (1..=qr::MAX_SCALE).contains(&value) => value,
        _ => {
            state.scale_error = Some(Issue::new("qr.scale_invalid").with("max", qr::MAX_SCALE));
            return;
        }
    };
    let quiet = match parse_number(&state.quiet_text) {
        Some(value) if value <= qr::MAX_QUIET => value,
        _ => {
            state.quiet_error = Some(Issue::new("qr.quiet_invalid").with("max", qr::MAX_QUIET));
            return;
        }
    };
    if state.text.is_empty() {
        return;
    }
    let matrix = match qr::encode(&state.text, state.level) {
        Ok(matrix) => matrix,
        Err(QrError::Capacity(level)) => {
            state.text_error = Some(
                Issue::new("qr.capacity")
                    .with("level", level.label())
                    .with("max", level.capacity()),
            );
            return;
        }
        Err(QrError::TooLong) => {
            state.text_error = Some(Issue::new("qr.too_long").with("max", qr::MAX_TEXT_BYTES));
            return;
        }
        Err(error) => {
            state.text_error = Some(Issue::new(error.key()));
            return;
        }
    };
    let edge = match qr::validate(scale, quiet, matrix.modules) {
        Ok(edge) => edge,
        Err(QrError::TooLarge(edge)) => {
            state.scale_error = Some(
                Issue::new("qr.too_large")
                    .with("edge", edge)
                    .with("max", qr::MAX_EDGE),
            );
            return;
        }
        Err(error) => {
            state.scale_error = Some(Issue::new(error.key()));
            return;
        }
    };
    let total = matrix.modules + quiet * 2;
    let display_scale = scale.min((PREVIEW_EDGE / total).max(1));
    match qr::render_rgba(&matrix, display_scale, quiet) {
        Ok(image) => {
            state.preview = rgba_image(&image);
            state.edge = edge;
            state.scale = scale;
            state.quiet = quiet;
            state.matrix = Some(matrix);
        }
        Err(error) => {
            state.scale_error = Some(Issue::new(error.key()));
        }
    }
}

fn present_generate(app: &AppWindow, state: &GenerateState) {
    let ui = app.global::<QrCode>();
    ui.set_text(state.text.as_str().into());
    ui.set_level(state.level.index());
    ui.set_scale_text(state.scale_text.as_str().into());
    ui.set_quiet_text(state.quiet_text.as_str().into());
    ui.set_text_error(
        state
            .text_error
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
    ui.set_scale_error(
        state
            .scale_error
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
    ui.set_quiet_error(
        state
            .quiet_error
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
    ui.set_preview(state.preview.clone());
    ui.set_has_preview(state.matrix.is_some());
    ui.set_preview_caption(if state.matrix.is_some() {
        format!("{} × {}", state.edge, state.edge).into()
    } else {
        "".into()
    });
    ui.set_info(
        state
            .matrix
            .as_ref()
            .map(|matrix| {
                tr(app, "qr.info")
                    .replace("{version}", &matrix.version.to_string())
                    .replace("{modules}", &matrix.modules.to_string())
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_can_export(state.matrix.is_some());
}

fn present_recognize(app: &AppWindow, state: &RecognizeState) {
    let ui = app.global::<QrCode>();
    ui.set_recognizing(state.busy);
    ui.set_has_source(state.source.is_some());
    ui.set_source_image(state.source.as_ref().map(rgba_image).unwrap_or_default());
    ui.set_has_result(state.result.is_some());
    ui.set_result_text(
        state
            .result
            .as_ref()
            .map(|result| result.text.as_str())
            .unwrap_or("")
            .into(),
    );
    ui.set_result_format(
        state
            .result
            .as_ref()
            .map(|result| {
                tr(app, "qr.format")
                    .replace("{version}", &result.version.to_string())
                    .replace("{modules}", &result.modules.to_string())
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_result_level(
        state
            .result
            .as_ref()
            .map(|result| {
                tr(app, "qr.level_value")
                    .replace("{level}", result.level.label())
                    .replace("{percent}", result.level.percent())
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_result_error(
        state
            .error
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
    ui.set_multiple_note(
        if state.result.as_ref().is_some_and(|result| result.multiple) {
            tr(app, "qr.multiple")
        } else {
            "".into()
        },
    );
    ui.set_message(
        state
            .message
            .as_ref()
            .map(|error| error.text(app))
            .unwrap_or_default(),
    );
}

fn begin(app: &AppWindow, shared: &Shared, message: Option<Issue>) -> u64 {
    let mut state = lock_unpoisoned(shared);
    state.generation += 1;
    state.busy = true;
    state.source = None;
    state.result = None;
    state.error = None;
    state.message = message;
    present_recognize(app, &state);
    state.generation
}

fn finish(
    app: &AppWindow,
    shared: &Shared,
    generation: u64,
    result: Result<(RgbaImage, Result<Recognized, RecognizeError>), Issue>,
) {
    let mut state = lock_unpoisoned(shared);
    if state.generation != generation {
        return;
    }
    state.busy = false;
    match result {
        Ok((preview, outcome)) => {
            state.source = Some(preview);
            match outcome {
                Ok(recognized) => {
                    state.result = Some(recognized);
                    state.error = None;
                }
                Err(error) => {
                    state.result = None;
                    state.error = Some(Issue::new(error.key()));
                }
            }
        }
        Err(error) => state.error = Some(error),
    }
    present_recognize(app, &state);
}

fn load_file(app: &AppWindow, jobs: &Jobs, shared: Shared, path: PathBuf, message: Option<Issue>) {
    let generation = begin(app, &shared, message);
    let worker = shared.clone();
    let update_state = shared.clone();
    let reporter = jobs.clone();
    jobs.run_with_timeout(
        RECOGNIZE_JOB,
        Duration::from_secs(120),
        move |token| {
            let bytes = read(&path, codec::FILE_LIMIT).map_err(|error| {
                if error.key() == "tool.limit" {
                    Issue::new("image.large").with("max", codec::FILE_LIMIT / 1024 / 1024)
                } else {
                    error
                }
            })?;
            token.check()?;
            let decoded = codec::decode(&bytes)?;
            token.check()?;
            let layer = decoded.best_layer();
            let preview = preview(layer);
            let shown = preview.clone();
            let state = update_state.clone();
            token.update(move |app| {
                let mut state = lock_unpoisoned(&state);
                if state.generation != generation {
                    return;
                }
                state.source = Some(shown);
                present_recognize(app, &state);
            });
            let outcome = qr::recognize(layer);
            token.check()?;
            if let Err(error) = &outcome {
                reporter.log(
                    LogLevel::Warn,
                    "qr.recognition.failed",
                    &[("reason", error.key())],
                );
            }
            Ok((preview, outcome))
        },
        move |app, result| finish(app, &worker, generation, result),
    );
}

fn choose_file(app: &AppWindow, jobs: &Jobs, shared: Shared) {
    if lock_unpoisoned(&shared).busy {
        return;
    }
    let title = tr(app, "qr.choose_image").to_string();
    let filter = tr(app, "qr.image_filter").to_string();
    let worker = shared.clone();
    let handle = jobs.clone();
    jobs.run(
        "qr_code.choose",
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
                present_recognize(app, &state);
            }
        },
    );
}

fn export(app: &AppWindow, jobs: &Jobs, state: Rc<RefCell<GenerateState>>) {
    let (text, level, scale, quiet) = {
        let state = state.borrow();
        if state.matrix.is_none() {
            return;
        }
        (state.text.clone(), state.level, state.scale, state.quiet)
    };
    let ui = app.global::<QrCode>();
    if ui.get_exporting() {
        return;
    }
    ui.set_exporting(true);
    ui.set_message("".into());
    let title = tr(app, "qr.export").to_string();
    jobs.run_with_timeout(
        EXPORT_JOB,
        Duration::from_secs(120),
        move |token| {
            let matrix = qr::encode(&text, level).map_err(|error| Issue::new(error.key()))?;
            token.check()?;
            let bytes = qr::encode_png(&matrix, scale, quiet)?;
            token.check()?;
            let Some(path) = crate::tools::save_dialog(&title, None, "qrcode.png", "PNG", "png")
            else {
                return Ok(None);
            };
            token.check()?;
            crate::tools::save(&path, &bytes)?;
            Ok(Some(path))
        },
        move |app, result| {
            let ui = app.global::<QrCode>();
            ui.set_exporting(false);
            match result {
                Ok(Some(path)) => {
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let message = tr(app, "qr.exported").replace("{name}", &name);
                    ui.set_message(message.into());
                }
                Ok(None) => {}
                Err(error) => ui.set_message(error.text(app)),
            }
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let generate = Rc::new(RefCell::new(GenerateState::new()));
    recompute(&mut generate.borrow_mut());
    present_generate(app, &generate.borrow());
    let recognize: Shared = Arc::new(Mutex::new(RecognizeState::default()));
    present_recognize(app, &lock_unpoisoned(&recognize));
    let ui = app.global::<QrCode>();
    {
        let generate = generate.clone();
        let weak = app.as_weak();
        ui.on_changed(move || {
            let Some(app) = weak.upgrade() else { return };
            let ui = app.global::<QrCode>();
            let mut state = generate.borrow_mut();
            state.text = ui.get_text().to_string();
            state.level = Level::from_index(ui.get_level()).unwrap_or(Level::M);
            state.scale_text = ui.get_scale_text().to_string();
            state.quiet_text = ui.get_quiet_text().to_string();
            recompute(&mut state);
            ui.set_message("".into());
            present_generate(&app, &state);
        });
    }
    {
        let weak = app.as_weak();
        ui.on_mode_changed(move || {
            if let Some(app) = weak.upgrade() {
                app.global::<QrCode>().set_message("".into());
            }
        });
    }
    {
        let generate = generate.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_export(move || {
            if let Some(app) = weak.upgrade() {
                export(&app, &jobs, generate.clone());
            }
        });
    }
    {
        let recognize = recognize.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_choose(move || {
            if let Some(app) = weak.upgrade() {
                choose_file(&app, &jobs, recognize.clone());
            }
        });
    }
    {
        let recognize = recognize.clone();
        let jobs = jobs.clone();
        let weak = app.as_weak();
        ui.on_clear_recognize(move || {
            let Some(app) = weak.upgrade() else { return };
            jobs.cancel(RECOGNIZE_JOB);
            let mut state = lock_unpoisoned(&recognize);
            state.generation += 1;
            state.busy = false;
            state.source = None;
            state.result = None;
            state.error = None;
            state.message = None;
            present_recognize(&app, &state);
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
        let recognize = recognize.clone();
        let handle = jobs.clone();
        jobs.on_files("qr_code", move |app, paths| {
            let Some(first) = paths.first().cloned() else {
                return;
            };
            let message = if paths.len() > 1 {
                Some(Issue::new("qr.single_file"))
            } else {
                None
            };
            load_file(app, &handle, recognize.clone(), first, message);
        });
    }
}
