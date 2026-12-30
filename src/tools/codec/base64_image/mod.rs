use crate::services::lock_unpoisoned;
use crate::tools::image::codec;
use crate::tools::{Issue, Jobs, TEXT_LIMIT, read, save, tr};
use crate::{AppWindow, EditorBus, ImageCodec};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::ImageFormat;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const JOB: &str = "base64_image";
const FILE_LIMIT: usize = TEXT_LIMIT / 4 * 3;
const PREVIEW_EDGE: u32 = 1280;
const FORMATS: [ImageFormat; 6] = [
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::WebP,
    ImageFormat::Bmp,
    ImageFormat::Gif,
    ImageFormat::Ico,
];

fn format_label(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::WebP => "WebP",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Gif => "GIF",
        ImageFormat::Ico => "ICO",
        _ => "Image",
    }
}

// 预览图按窗口需求缩小，编码和保存始终使用校验过的原文件字节
struct Picture {
    bytes: Vec<u8>,
    format: ImageFormat,
    name: String,
}

type Current = Arc<Mutex<Option<Arc<Picture>>>>;

struct Preview {
    source: Picture,
    dimensions: (u32, u32),
    pixels: image::RgbaImage,
}

fn preview(
    bytes: Vec<u8>,
    declared: Option<ImageFormat>,
    name: Option<String>,
) -> Result<Preview, Issue> {
    if bytes.len() > FILE_LIMIT {
        return Err(Issue::new("picture.large").with("max", FILE_LIMIT));
    }
    let format = image::guess_format(&bytes)
        .ok()
        .filter(|f| FORMATS.contains(f))
        .ok_or_else(|| Issue::new("picture.unsupported"))?;
    if declared.is_some_and(|mime| mime != format) {
        return Err(Issue::new("picture.mismatch").with("mime", format.to_mime_type()));
    }
    let decoded = codec::decode(&bytes).map_err(|error| match error.key() {
        "image.limits" => Issue::new("picture.dimensions")
            .with("edge", codec::EDGE_LIMIT)
            .with("pixels", codec::PIXEL_LIMIT)
            .with("memory", codec::ALLOCATION_LIMIT / 1024 / 1024),
        "image.animated" => Issue::new("picture.animated"),
        "image.unsupported" => Issue::new("picture.unsupported"),
        _ => Issue::new("picture.corrupt"),
    })?;
    let decoded = decoded
        .layers
        .into_iter()
        .max_by_key(|layer| u64::from(layer.width()) * u64::from(layer.height()))
        .ok_or_else(|| Issue::new("picture.corrupt"))?;
    let dimensions = decoded.dimensions();
    let pixels = if dimensions.0.max(dimensions.1) > PREVIEW_EDGE {
        image::DynamicImage::ImageRgba8(decoded)
            .thumbnail(PREVIEW_EDGE, PREVIEW_EDGE)
            .into_rgba8()
    } else {
        decoded
    };
    let name = name.unwrap_or_else(|| format!("base64.{}", format.extensions_str()[0]));
    Ok(Preview {
        source: Picture {
            bytes,
            format,
            name,
        },
        dimensions,
        pixels,
    })
}

fn encode(picture: &Picture, uri: bool) -> Result<String, Issue> {
    let mut text = if uri {
        format!("data:{};base64,", picture.format.to_mime_type())
    } else {
        String::new()
    };
    if text.len() + picture.bytes.len().div_ceil(3) * 4 > TEXT_LIMIT {
        return Err(Issue::new("picture.uri_large"));
    }
    STANDARD.encode_string(&picture.bytes, &mut text);
    Ok(text)
}

fn restore(text: &str) -> Result<(Preview, bool), Issue> {
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let text = text.trim();
    let (declared, payload) = if text
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
    {
        let invalid = || Issue::new("picture.uri");
        let (prefix, payload) = text[5..].split_once(',').ok_or_else(invalid)?;
        let mut fields = prefix.split(';');
        let mime = fields
            .next()
            .ok_or_else(invalid)?
            .trim()
            .to_ascii_lowercase();
        if !fields
            .next_back()
            .is_some_and(|key| key.trim().eq_ignore_ascii_case("base64"))
            || fields.any(|param| !param.contains('='))
        {
            return Err(invalid());
        }
        let format = match mime.as_str() {
            "image/jpg" | "image/pjpeg" => ImageFormat::Jpeg,
            "image/x-png" => ImageFormat::Png,
            _ => ImageFormat::from_mime_type(mime)
                .filter(|f| FORMATS.contains(f))
                .ok_or_else(invalid)?,
        };
        (Some(format), payload)
    } else {
        (None, text)
    };
    let data: Vec<_> = payload
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if data.is_empty() {
        return Err(Issue::new("picture.empty"));
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| Issue::new("picture.base64"))?;
    Ok((preview(bytes, declared, None)?, declared.is_some()))
}

fn checkerboard() -> Image {
    const TILE: u32 = 24;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(TILE, TILE);
    for (i, pixel) in buffer
        .make_mut_bytes()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let x = i as u32 % TILE;
        let y = i as u32 / TILE;
        let gray = if (x < TILE / 2) == (y < TILE / 2) {
            215
        } else {
            237
        };
        pixel.copy_from_slice(&[gray, gray, gray, 255]);
    }
    Image::from_rgba8(buffer)
}

fn show(ui: &ImageCodec, current: &Current, preview: Preview) {
    let Preview {
        source,
        dimensions: (width, height),
        pixels,
    } = preview;
    let bytes = source.bytes.len();
    let size = if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    };
    ui.set_details(format!("{width} × {height}    ·    {size}").into());
    ui.set_name(source.name.as_str().into());
    ui.set_preview(Image::from_rgba8(
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
        ),
    ));
    *lock_unpoisoned(current) = Some(Arc::new(source));
}

fn clear_preview(ui: &ImageCodec) {
    ui.set_name(Default::default());
    ui.set_details(Default::default());
    ui.set_preview(Default::default());
}

fn finish_encoding(app: &AppWindow, result: Result<String, Issue>) {
    let ui = app.global::<ImageCodec>();
    ui.set_busy(false);
    match result {
        Ok(value) => ui.set_text(value.into()),
        Err(error) => {
            ui.set_text(Default::default());
            ui.set_message(error.text(app));
        }
    }
}

fn load(app: &AppWindow, jobs: &Jobs, current: Current, file: Option<PathBuf>) {
    let ui = app.global::<ImageCodec>();
    ui.invoke_edit();
    let from_file = file.is_some();
    ui.set_restoring(!from_file);
    ui.set_busy(true);
    let uri = ui.get_uri();
    let input = if from_file {
        String::new()
    } else {
        ui.get_text().to_string()
    };
    jobs.run(
        JOB,
        move |token| {
            if let Some(path) = file {
                let bytes = read(&path, FILE_LIMIT).map_err(|error| {
                    if error.key == "tool.limit" {
                        Issue::new("picture.large").with("max", FILE_LIMIT)
                    } else {
                        error
                    }
                })?;
                token.check()?;
                let picture = preview(
                    bytes,
                    None,
                    path.file_name().map(|s| s.to_string_lossy().into_owned()),
                )?;
                token.check()?;
                let text = encode(&picture.source, uri);
                Ok((picture, uri, Some(text)))
            } else {
                let (picture, prefixed) = restore(&input)?;
                Ok((picture, prefixed, None))
            }
        },
        move |app, result| {
            let ui = app.global::<ImageCodec>();
            ui.set_busy(false);
            ui.set_restoring(false);
            match result {
                Ok((picture, prefixed, text)) => {
                    show(&ui, &current, picture);
                    // 加载期间若改过输出方式，根据新选项生成文本，避免旧回调覆盖选择
                    if ui.get_uri() != uri {
                        ui.invoke_encode();
                        return;
                    }
                    ui.set_uri(prefixed);
                    if let Some(text) = text {
                        finish_encoding(app, text);
                    }
                }
                Err(error) => {
                    clear_preview(&ui);
                    if from_file {
                        ui.set_text(Default::default());
                    }
                    ui.set_message(error.text(app));
                }
            }
        },
    );
}

fn export(app: &AppWindow, jobs: &Jobs, current: Current) {
    let ui = app.global::<ImageCodec>();
    if ui.get_busy() || ui.get_saving() {
        return;
    }
    let Some(source) = lock_unpoisoned(&current).clone() else {
        return;
    };
    let extensions = source.format.extensions_str();
    let name = Path::new(&source.name).with_extension(extensions[0]);
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr(app, "picture.save").as_str())
        .add_filter(format_label(source.format), extensions)
        .set_file_name(name.to_string_lossy())
        .save_file()
    else {
        return;
    };
    ui.set_saving(true);
    ui.set_message(Default::default());
    let saved = source.clone();
    jobs.run(
        "base64_image_save",
        move |token| {
            token.check()?;
            save(&path, &source.bytes)
        },
        move |app, result| {
            let ui = app.global::<ImageCodec>();
            ui.set_saving(false);
            if lock_unpoisoned(&current)
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(p, &saved))
            {
                ui.set_message(match result {
                    Ok(()) => tr(app, "picture.saved"),
                    Err(error) => error.text(app),
                });
            }
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<ImageCodec>();
    ui.set_board(checkerboard());
    let current = Current::default();
    let worker = jobs.clone();
    let state = current.clone();
    let weak = app.as_weak();
    ui.on_stop(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<ImageCodec>();
            if !ui.get_restoring() {
                ui.set_text(Default::default());
            }
            if lock_unpoisoned(&state).is_none() {
                clear_preview(&ui);
            }
            ui.set_restoring(false);
            ui.set_busy(false);
            ui.set_message(tr(&app, "tool.cancelled"));
        }
    });
    let worker = jobs.clone();
    let state = current.clone();
    let weak = app.as_weak();
    ui.on_edit(move || {
        worker.cancel(JOB);
        // 输入已改变，立即撤销旧图的保存和编码权限，缩略图等新结果就绪后再替换
        *lock_unpoisoned(&state) = None;
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<ImageCodec>();
            app.global::<EditorBus>()
                .invoke_invalidate(ui.get_editor_slot(), 0);
            ui.set_busy(false);
            ui.set_restoring(true);
            ui.set_message(Default::default());
        }
    });
    let weak = app.as_weak();
    ui.on_reset(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<ImageCodec>();
            ui.invoke_edit();
            ui.set_restoring(false);
            clear_preview(&ui);
        }
    });
    // 拖放回调由任务管理器持有，用弱引用避免循环持有图片和窗口状态
    let opener = Arc::new(jobs.clone());
    let worker = Arc::downgrade(&opener);
    let state = current.clone();
    jobs.on_files(JOB, move |app, mut files| {
        let Some(worker) = worker.upgrade() else {
            return;
        };
        if files.len() == 1 {
            load(app, &worker, state.clone(), files.pop());
        } else {
            app.global::<ImageCodec>()
                .set_message(tr(app, "picture.single"));
        }
    });
    let state = current.clone();
    let weak = app.as_weak();
    ui.on_open(move || {
        let Some(app) = weak.upgrade() else { return };
        let extensions = FORMATS
            .iter()
            .flat_map(|f| f.extensions_str().iter().copied())
            .collect::<Vec<_>>();
        if let Some(path) = rfd::FileDialog::new()
            .set_title(tr(&app, "picture.open").as_str())
            .add_filter(tr(&app, "picture.image_filter").as_str(), &extensions)
            .pick_file()
        {
            load(&app, &opener, state.clone(), Some(path));
        }
    });
    let worker = jobs.clone();
    let state = current.clone();
    let weak = app.as_weak();
    ui.on_restore(move || {
        if let Some(app) = weak.upgrade() {
            load(&app, &worker, state.clone(), None);
        }
    });
    let worker = jobs.clone();
    let state = current.clone();
    let weak = app.as_weak();
    ui.on_save(move || {
        if let Some(app) = weak.upgrade() {
            export(&app, &worker, state.clone());
        }
    });
    let worker = jobs.clone();
    let weak = app.as_weak();
    ui.on_encode(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<ImageCodec>();
        let Some(source) = lock_unpoisoned(&current).clone() else {
            return;
        };
        app.global::<EditorBus>()
            .invoke_invalidate(ui.get_editor_slot(), 0);
        let uri = ui.get_uri();
        ui.set_busy(true);
        ui.set_message(Default::default());
        worker.run(JOB, move |_| encode(&source, uri), finish_encoding);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
    use std::io::Cursor;

    fn png() -> Vec<u8> {
        let mut dest = Cursor::new(Vec::new());
        RgbaImage::from_pixel(3, 2, Rgba([1, 2, 3, 128]))
            .write_to(&mut dest, ImageFormat::Png)
            .unwrap();
        dest.into_inner()
    }

    #[test]
    fn all_supported_formats_roundtrip_without_recompression() {
        let sample =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([38, 90, 133, 255])));
        for format in FORMATS {
            let mut buffer = Cursor::new(Vec::new());
            sample.write_to(&mut buffer, format).unwrap();
            let original = buffer.into_inner();
            let data = format!(
                "data:{};base64,{}",
                format.to_mime_type(),
                STANDARD.encode(&original)
            );
            let (image, _) = restore(&data).unwrap();
            assert_eq!(image.source.format, format);
            assert_eq!(image.dimensions, (8, 8));
            assert_eq!(image.source.bytes, original);
        }
    }

    #[test]
    fn preserves_original_bytes_and_alpha_in_both_output_modes() {
        let original = png();
        let picture = preview(original.clone(), None, Some("test.jpg".into())).unwrap();
        for uri in [false, true] {
            let text = encode(&picture.source, uri).unwrap();
            assert_eq!(text.starts_with("data:image/png;base64,"), uri);
            let (decoded, prefixed) = restore(&text).unwrap();
            assert_eq!(prefixed, uri);
            assert_eq!(decoded.dimensions, (3, 2));
            assert_eq!(decoded.pixels[(0, 0)][3], 128);
            assert_eq!(decoded.source.bytes, original);
        }
    }

    #[test]
    fn rejects_mislabeled_and_damaged_images_and_limits_dimensions() {
        let data = STANDARD.encode(png());
        assert!(restore(&format!("DATA:image/PNG;BASE64,\r\n{data}")).is_ok());
        for (sample, expected) in [
            (format!("data:image/gif;base64,{data}"), "picture.mismatch"),
            (format!("data:image/png,{data}"), "picture.uri"),
            ("data:image/png;base64,!!!!".into(), "picture.base64"),
            (
                "data:image/png;base64,iVBORw0KGgo=".into(),
                "picture.corrupt",
            ),
            ("bm90YW5pbWFnZQ==".into(), "picture.unsupported"),
        ] {
            assert_eq!(restore(&sample).err().unwrap().key, expected);
        }
        let mut oversized = Cursor::new(Vec::new());
        RgbaImage::new(codec::EDGE_LIMIT + 1, 1)
            .write_to(&mut oversized, ImageFormat::Png)
            .unwrap();
        assert_eq!(
            preview(oversized.into_inner(), None, None)
                .err()
                .unwrap()
                .key(),
            "picture.dimensions"
        );
        let mut truncated = png();
        truncated.truncate(truncated.len() - 12);
        assert_eq!(
            restore(&STANDARD.encode(truncated)).err().unwrap().key(),
            "picture.corrupt"
        );
    }

    #[test]
    fn animated_gif_is_not_mistaken_for_a_static_picture() {
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            for r in [0, 255] {
                encoder
                    .encode_frame(Frame::new(RgbaImage::from_pixel(
                        1,
                        1,
                        Rgba([r, 0, 0, 255]),
                    )))
                    .unwrap();
            }
        }
        assert_eq!(
            preview(bytes, None, None).err().unwrap().key,
            "picture.animated"
        );
    }
}
