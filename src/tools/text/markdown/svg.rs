use slint::Image;

const MAX_SVG_BYTES: usize = 8 * 1024 * 1024;
const MAX_SVG_NODES: usize = 50_000;
const MAX_SVG_EDGE: u32 = 8192;
const MAX_SVG_PIXELS: u64 = 32_000_000;
const MAX_DISPLAY_EDGE: u32 = 2048;

pub(super) struct DecodedSvg {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub(super) fn detect(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(root_is_svg)
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedSvg, &'static str> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err("markdown.image_size");
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "markdown.image_decode")?;
    if !root_is_svg(source)
        || source.to_ascii_lowercase().contains("<!doctype")
        || has_external_href(source)
        || source
            .as_bytes()
            .windows(2)
            .filter(|pair| {
                pair[0] == b'<'
                    && !matches!(pair[1], b'/' | b'?' | b'!' | b' ' | b'\t' | b'\r' | b'\n')
            })
            .take(MAX_SVG_NODES + 1)
            .count()
            > MAX_SVG_NODES
    {
        return Err("markdown.image_decode");
    }

    let image = Image::load_from_svg_data(bytes).map_err(|_| "markdown.image_decode")?;
    let size = image.size();
    let width = size.width as u32;
    let height = size.height as u32;
    if width == 0
        || height == 0
        || width > MAX_SVG_EDGE
        || height > MAX_SVG_EDGE
        || u64::from(width).saturating_mul(u64::from(height)) > MAX_SVG_PIXELS
    {
        return Err("markdown.image_pixels");
    }
    let pixels = image.to_rgba8().ok_or("markdown.image_decode")?;
    if pixels.width() != width || pixels.height() != height {
        return Err("markdown.image_decode");
    }
    let pixels = pixels.as_bytes().to_vec();
    if width.max(height) <= MAX_DISPLAY_EDGE {
        return Ok(DecodedSvg {
            pixels,
            width,
            height,
        });
    }

    let rgba = image::RgbaImage::from_raw(width, height, pixels).ok_or("markdown.image_decode")?;
    let display = image::DynamicImage::ImageRgba8(rgba)
        .thumbnail(MAX_DISPLAY_EDGE, MAX_DISPLAY_EDGE)
        .into_rgba8();
    Ok(DecodedSvg {
        width: display.width(),
        height: display.height(),
        pixels: display.into_raw(),
    })
}

fn root_is_svg(source: &str) -> bool {
    let mut remaining = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .trim_start();
    loop {
        if let Some(rest) = remaining.strip_prefix("<?") {
            let Some(end) = rest.find("?>") else {
                return false;
            };
            remaining = rest[end + 2..].trim_start();
        } else if let Some(rest) = remaining.strip_prefix("<!--") {
            let Some(end) = rest.find("-->") else {
                return false;
            };
            remaining = rest[end + 3..].trim_start();
        } else {
            break;
        }
    }
    let Some(rest) = remaining.strip_prefix("<svg") else {
        return false;
    };
    rest.as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_whitespace() || matches!(byte, b'>' | b'/'))
}

fn has_external_href(source: &str) -> bool {
    let lowered = source.to_ascii_lowercase();
    let bytes = lowered.as_bytes();
    let mut cursor = 0;
    while let Some(offset) = lowered[cursor..].find("href") {
        let start = cursor + offset;
        let before = start.checked_sub(1).and_then(|index| bytes.get(index));
        let after = bytes.get(start + 4);
        if !before.is_none_or(|byte| byte.is_ascii_whitespace() || *byte == b':')
            || after.is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            cursor = start + 4;
            continue;
        }
        let mut position = start + 4;
        while bytes
            .get(position)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            position += 1;
        }
        if bytes.get(position) != Some(&b'=') {
            cursor = start + 4;
            continue;
        }
        position += 1;
        while bytes
            .get(position)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            position += 1;
        }
        let quote = bytes
            .get(position)
            .copied()
            .filter(|byte| matches!(byte, b'\'' | b'"'));
        if quote.is_some() {
            position += 1;
        }
        let value_start = position;
        while bytes.get(position).is_some_and(|byte| {
            quote.map_or(
                !byte.is_ascii_whitespace() && !matches!(byte, b'>' | b'/'),
                |quote| *byte != quote,
            )
        }) {
            position += 1;
        }
        let value = &lowered[value_start..position];
        if !value.starts_with('#') && !value.starts_with("data:") {
            return true;
        }
        cursor = position.max(start + 4);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_svg_documents_without_animation_parsing() {
        assert!(detect(
            br#"<?xml version="1.0"?><!-- icon --><svg xmlns="http://www.w3.org/2000/svg" width="8" height="6"/>"#
        ));
        assert!(!detect(
            br#"<html><body><svg width="8" height="6"/></body></html>"#
        ));
    }

    #[test]
    fn static_svg_rejects_external_resource_references() {
        assert!(has_external_href(
            r#"<svg><image href="file:///secret.png"/></svg>"#
        ));
        assert!(has_external_href(
            r#"<svg><image xlink:href="relative.png"/></svg>"#
        ));
        assert!(!has_external_href(r#"<svg><use href='#shape'/></svg>"#));
    }

    #[test]
    fn static_svg_ignores_animation_markup_and_doctype() {
        let animated = br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="red"><animate attributeName="opacity" values="1;0;1" dur="1s"/></rect></svg>"##;
        let decoded = decode(animated).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.pixels.len(), 2 * 2 * 4);

        let doctype =
            br##"<!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///secret">]><svg width="2" height="2"/>"##;
        assert!(decode(doctype).is_err());
    }
}
