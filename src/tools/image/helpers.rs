use super::codec;
use crate::tools::{Issue, read};
use image::RgbaImage;
use sha2::{Digest, Sha256};
use slint::{Image, SharedPixelBuffer};
use std::path::Path;

const PREVIEW_MAX: u32 = 1024;

pub(crate) fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn rgba_image(pixels: &RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
    ))
}

pub(super) fn preview(pixels: &RgbaImage) -> RgbaImage {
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

pub(super) fn read_source(path: &Path, signature: Option<[u8; 32]>) -> Result<Vec<u8>, Issue> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_text_uses_one_unit_format() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1024), "1.0 KiB");
        assert_eq!(size_text(1024 * 1024 - 1), "1024.0 KiB");
        assert_eq!(size_text(1024 * 1024), "1.00 MiB");
        assert_eq!(size_text(1536 * 1024), "1.50 MiB");
    }
}
