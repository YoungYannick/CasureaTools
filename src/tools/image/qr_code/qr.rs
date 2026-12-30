use crate::tools::Issue;
use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage};
use qrcode::{Color as QrColor, EcLevel, QrCode, types::QrError as EncodeError};
use std::io::Cursor;

pub const MAX_TEXT_BYTES: usize = 4096;
pub const MAX_SCALE: u32 = 64;
pub const MAX_QUIET: u32 = 16;
pub const MAX_EDGE: u32 = 4096;
pub const MAX_PIXELS: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    L,
    M,
    Q,
    H,
}

impl Level {
    pub const ALL: [Self; 4] = [Self::L, Self::M, Self::Q, Self::H];

    pub fn index(self) -> i32 {
        match self {
            Self::L => 0,
            Self::M => 1,
            Self::Q => 2,
            Self::H => 3,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(index).ok()?).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::L => "L",
            Self::M => "M",
            Self::Q => "Q",
            Self::H => "H",
        }
    }

    pub fn percent(self) -> &'static str {
        match self {
            Self::L => "7%",
            Self::M => "15%",
            Self::Q => "25%",
            Self::H => "30%",
        }
    }

    pub fn capacity(self) -> usize {
        match self {
            Self::L => 2953,
            Self::M => 2331,
            Self::Q => 1663,
            Self::H => 1273,
        }
    }

    fn ec(self) -> EcLevel {
        match self {
            Self::L => EcLevel::L,
            Self::M => EcLevel::M,
            Self::Q => EcLevel::Q,
            Self::H => EcLevel::H,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QrError {
    Empty,
    TooLong,
    Capacity(Level),
    ScaleInvalid,
    QuietInvalid,
    TooLarge(u32),
    Encode,
}

impl QrError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Empty => "qr.empty",
            Self::TooLong => "qr.too_long",
            Self::Capacity(_) => "qr.capacity",
            Self::ScaleInvalid => "qr.scale_invalid",
            Self::QuietInvalid => "qr.quiet_invalid",
            Self::TooLarge(_) => "qr.too_large",
            Self::Encode => "qr.encode",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    pub version: u8,
    pub modules: u32,
    pub dark: Vec<bool>,
}

pub fn encode(text: &str, level: Level) -> Result<QrMatrix, QrError> {
    if text.is_empty() {
        return Err(QrError::Empty);
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(QrError::TooLong);
    }
    let code =
        QrCode::with_error_correction_level(text.as_bytes(), level.ec()).map_err(|error| {
            match error {
                EncodeError::DataTooLong => QrError::Capacity(level),
                _ => QrError::Encode,
            }
        })?;
    let modules = u32::try_from(code.width()).map_err(|_| QrError::Encode)?;
    let version = u8::try_from(modules.saturating_sub(17) / 4).map_err(|_| QrError::Encode)?;
    let dark = code
        .to_colors()
        .into_iter()
        .map(|color| color == QrColor::Dark)
        .collect();
    Ok(QrMatrix {
        version,
        modules,
        dark,
    })
}

pub fn validate(scale: u32, quiet: u32, modules: u32) -> Result<u32, QrError> {
    if !(1..=MAX_SCALE).contains(&scale) {
        return Err(QrError::ScaleInvalid);
    }
    if quiet > MAX_QUIET {
        return Err(QrError::QuietInvalid);
    }
    let total = modules
        .checked_add(quiet.checked_mul(2).ok_or(QrError::TooLarge(u32::MAX))?)
        .ok_or(QrError::TooLarge(u32::MAX))?;
    let edge = total
        .checked_mul(scale)
        .ok_or(QrError::TooLarge(u32::MAX))?;
    if edge > MAX_EDGE || u64::from(edge) * u64::from(edge) > MAX_PIXELS {
        return Err(QrError::TooLarge(edge));
    }
    Ok(edge)
}

pub fn render_rgba(matrix: &QrMatrix, scale: u32, quiet: u32) -> Result<RgbaImage, QrError> {
    let edge = validate(scale, quiet, matrix.modules)?;
    let mut image = RgbaImage::from_pixel(edge, edge, Rgba([255, 255, 255, 255]));
    for (index, dark) in matrix.dark.iter().enumerate() {
        if !*dark {
            continue;
        }
        let mx = (index as u32) % matrix.modules;
        let my = (index as u32) / matrix.modules;
        let x0 = (mx + quiet) * scale;
        let y0 = (my + quiet) * scale;
        for y in y0..y0 + scale {
            for x in x0..x0 + scale {
                image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            }
        }
    }
    Ok(image)
}

pub fn render_rgb(matrix: &QrMatrix, scale: u32, quiet: u32) -> Result<(u32, Vec<u8>), QrError> {
    let edge = validate(scale, quiet, matrix.modules)?;
    let size = usize::try_from(edge).map_err(|_| QrError::TooLarge(edge))?;
    let length = size
        .checked_mul(size)
        .and_then(|value| value.checked_mul(3))
        .ok_or(QrError::TooLarge(edge))?;
    let mut pixels = vec![255u8; length];
    for (index, dark) in matrix.dark.iter().enumerate() {
        if !*dark {
            continue;
        }
        let mx = (index as u32) % matrix.modules;
        let my = (index as u32) / matrix.modules;
        let x0 = ((mx + quiet) * scale) as usize;
        let y0 = ((my + quiet) * scale) as usize;
        let step = scale as usize;
        for y in y0..y0 + step {
            let row = y * size * 3;
            for x in x0..x0 + step {
                let offset = row + x * 3;
                pixels[offset] = 0;
                pixels[offset + 1] = 0;
                pixels[offset + 2] = 0;
            }
        }
    }
    Ok((edge, pixels))
}

pub fn encode_png(matrix: &QrMatrix, scale: u32, quiet: u32) -> Result<Vec<u8>, Issue> {
    let (edge, pixels) =
        render_rgb(matrix, scale, quiet).map_err(|error| Issue::new(error.key()))?;
    let mut cursor = Cursor::new(Vec::new());
    image::codecs::png::PngEncoder::new(&mut cursor)
        .write_image(&pixels, edge, edge, ExtendedColorType::Rgb8)
        .map_err(|_| Issue::new("qr.encode"))?;
    Ok(cursor.into_inner())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recognized {
    pub text: String,
    pub version: u8,
    pub modules: u32,
    pub level: Level,
    pub multiple: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecognizeError {
    NotFound,
    Unreadable,
    NotUtf8,
}

impl RecognizeError {
    pub fn key(self) -> &'static str {
        match self {
            Self::NotFound => "qr.not_found",
            Self::Unreadable => "qr.unreadable",
            Self::NotUtf8 => "qr.not_utf8",
        }
    }
}

pub fn recognize(pixels: &RgbaImage) -> Result<Recognized, RecognizeError> {
    let (width, height) = pixels.dimensions();
    if width == 0 || height == 0 {
        return Err(RecognizeError::Unreadable);
    }
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| {
            let [red, green, blue, alpha] = pixels.get_pixel(x as u32, y as u32).0.map(u32::from);
            let gray = (red * 299 + green * 587 + blue * 114 + 500) / 1000;
            ((gray * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        });
    let grids = prepared.detect_grids();
    if grids.is_empty() {
        return Err(RecognizeError::NotFound);
    }
    let mut decoded = Vec::new();
    let mut encoding_error = false;
    for grid in &grids {
        match grid.decode() {
            Ok((meta, text)) => decoded.push((meta, text)),
            Err(rqrr::DeQRError::EncodingError) => encoding_error = true,
            Err(_) => {}
        }
    }
    if decoded.is_empty() {
        return Err(if encoding_error {
            RecognizeError::NotUtf8
        } else {
            RecognizeError::Unreadable
        });
    }
    let multiple = decoded.len() > 1;
    let (meta, text) = decoded
        .into_iter()
        .next()
        .ok_or(RecognizeError::Unreadable)?;
    let version = u8::try_from(meta.version.0).map_err(|_| RecognizeError::Unreadable)?;
    let modules = 17u32
        .checked_add(4 * u32::from(version))
        .ok_or(RecognizeError::Unreadable)?;
    let level = match meta.ecc_level {
        0 => Level::M,
        1 => Level::L,
        2 => Level::H,
        3 => Level::Q,
        _ => return Err(RecognizeError::Unreadable),
    };
    Ok(Recognized {
        text,
        version,
        modules,
        level,
        multiple,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    fn round_trip(text: &str, level: Level, scale: u32, quiet: u32) -> Recognized {
        let matrix = encode(text, level).unwrap();
        let png = encode_png(&matrix, scale, quiet).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        let expected = (matrix.modules + quiet * 2) * scale;
        assert_eq!(decoded.dimensions(), (expected, expected));
        assert!(decoded.pixels().all(|pixel| pixel[3] == 255));
        let recognized = recognize(&decoded).unwrap();
        assert_eq!(recognized.text, text);
        assert_eq!(recognized.version, matrix.version);
        assert_eq!(recognized.modules, matrix.modules);
        assert_eq!(recognized.level, level);
        assert!(!recognized.multiple);
        recognized
    }

    #[test]
    fn transparent_pixels_use_white_instead_of_hidden_rgb() {
        let matrix = encode("alpha", Level::M).unwrap();
        let mut pixels = render_rgba(&matrix, 6, 4).unwrap();
        for pixel in pixels.pixels_mut() {
            if pixel[0] == 255 {
                *pixel = Rgba([0; 4]);
            }
        }
        assert_eq!(recognize(&pixels).unwrap().text, "alpha");
        let mut hidden = render_rgba(&matrix, 6, 4).unwrap();
        for pixel in hidden.pixels_mut() {
            pixel[3] = 0;
        }
        assert!(recognize(&hidden).is_err());
    }

    #[test]
    fn generates_all_error_correction_levels_and_round_trips_through_png() {
        let text = "https://example.com/docs/getting-started?lang=zh-CN";
        for level in Level::ALL {
            let recognized = round_trip(text, level, 8, 4);
            assert!(recognized.modules >= 21);
            assert_eq!(recognized.modules, 17 + 4 * u32::from(recognized.version));
        }
        let unicode = round_trip("你好，Casurea Tools 二维码", Level::Q, 6, 2);
        assert_eq!(unicode.text, "你好，Casurea Tools 二维码");
    }

    #[test]
    fn rejects_over_capacity_without_truncating_or_downgrading() {
        assert_eq!(encode("", Level::M), Err(QrError::Empty));
        assert_eq!(
            encode(&"a".repeat(MAX_TEXT_BYTES + 1), Level::L),
            Err(QrError::TooLong)
        );
        assert_eq!(
            encode(&"a".repeat(2954), Level::L),
            Err(QrError::Capacity(Level::L))
        );
        assert!(encode(&"a".repeat(2953), Level::L).is_ok());
        assert_eq!(
            encode(&"a".repeat(MAX_TEXT_BYTES), Level::L),
            Err(QrError::Capacity(Level::L))
        );
        assert_eq!(
            encode(&"a".repeat(1274), Level::H),
            Err(QrError::Capacity(Level::H))
        );
        assert!(encode(&"a".repeat(1273), Level::H).is_ok());
    }

    #[test]
    fn validates_scale_quiet_zone_and_export_size() {
        let matrix = encode("size", Level::M).unwrap();
        assert_eq!(validate(0, 4, matrix.modules), Err(QrError::ScaleInvalid));
        assert_eq!(
            validate(MAX_SCALE + 1, 4, matrix.modules),
            Err(QrError::ScaleInvalid)
        );
        assert_eq!(
            validate(8, MAX_QUIET + 1, matrix.modules),
            Err(QrError::QuietInvalid)
        );
        assert!(matches!(
            validate(MAX_SCALE, MAX_QUIET, 177),
            Err(QrError::TooLarge(_))
        ));
        let edge = validate(8, 4, matrix.modules).unwrap();
        assert_eq!(edge, (matrix.modules + 8) * 8);
        let image = render_rgba(&matrix, 8, 4).unwrap();
        assert_eq!(image.dimensions(), (edge, edge));
        assert_eq!(image.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert!(image.pixels().any(|pixel| pixel.0 == [0, 0, 0, 255]));
    }

    #[test]
    fn recognizes_rotated_and_multiple_codes_and_reports_missing_codes() {
        let first = encode("first-code", Level::M).unwrap();
        let second = encode("second-code", Level::Q).unwrap();
        let a = render_rgba(&first, 6, 4).unwrap();
        let b = render_rgba(&second, 6, 4).unwrap();
        let rotated = DynamicImage::ImageRgba8(a.clone()).rotate90().to_rgba8();
        assert_eq!(recognize(&rotated).unwrap().text, "first-code");

        let gap = 24u32;
        let width = a.width() + gap + b.width();
        let height = a.height().max(b.height());
        let mut canvas = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
        image::imageops::overlay(&mut canvas, &a, 0, 0);
        image::imageops::overlay(&mut canvas, &b, i64::from(a.width() + gap), 0);
        let multiple = recognize(&canvas).unwrap();
        assert!(multiple.multiple);
        assert!(multiple.text == "first-code" || multiple.text == "second-code");

        let blank = RgbaImage::from_pixel(200, 200, Rgba([255, 255, 255, 255]));
        assert_eq!(recognize(&blank), Err(RecognizeError::NotFound));
        let black = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 255]));
        assert_eq!(recognize(&black), Err(RecognizeError::NotFound));
    }
}
