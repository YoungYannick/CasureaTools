mod markdown;

use crate::{AboutMarkdown, AppWindow, ChangeKind, ChangeLine};
use slint::{ComponentHandle, SharedString};

const IMAGES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/about_images.rs"));

fn image_key(destination: &str) -> Option<String> {
    let path = destination.split(['?', '#']).next()?;
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    if path.contains([':', '\\']) || path.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            value => parts.push(value),
        }
    }
    Some(parts.join("/"))
}

fn load_image(destination: &str, images: &[(&str, &[u8])]) -> Option<slint::Image> {
    let key = image_key(destination)?;
    let (_, bytes) = images.iter().find(|(name, _)| *name == key)?;
    decode_image(&key, bytes)
}

fn decode_image(key: &str, bytes: &[u8]) -> Option<slint::Image> {
    if key.to_ascii_lowercase().ends_with(".svg") {
        return slint::Image::load_from_svg_data(bytes).ok();
    }
    let format = image::ImageFormat::from_path(key).ok()?;
    let pixels = image::load_from_memory_with_format(bytes, format)
        .ok()?
        .to_rgba8();
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
    );
    Some(slint::Image::from_rgba8(buffer))
}

pub(crate) fn parse(source: &str) -> Vec<ChangeLine> {
    parse_images(source, IMAGES)
}

fn parse_images(source: &str, images: &[(&str, &[u8])]) -> Vec<ChangeLine> {
    let mut lines = markdown::parse(source);
    for line in &mut lines {
        if line.kind != ChangeKind::Image {
            continue;
        }
        if let Some(image) = load_image(&line.destination, images) {
            let size = image.size();
            line.image_width = size.width as i32;
            line.image_height = size.height as i32;
            line.image = image;
        }
    }
    lines
}

fn local_anchor(url: &str) -> Option<SharedString> {
    let anchor = url.strip_prefix('#')?;
    let anchor = percent_encoding::percent_decode_str(anchor)
        .decode_utf8()
        .ok()?;
    Some(anchor.as_ref().into())
}

pub(crate) fn install(app: &AppWindow) {
    app.global::<AboutMarkdown>().on_open_link(|url| {
        if let Some(anchor) = local_anchor(&url) {
            return anchor;
        }
        let scheme = url.split(':').next().unwrap_or_default();
        if ["https", "http", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
        {
            let _ = open::that_detached(url.as_str());
        }
        SharedString::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_paths_and_anchors_remain_local() {
        assert_eq!(
            image_key("./images/a%20b.png#preview").as_deref(),
            Some("images/a b.png")
        );
        for path in [
            "../outside.png",
            "%2e%2e/outside.png",
            "C:/a.png",
            "//host/a.png",
            "https://example.com/a.png",
        ] {
            assert!(image_key(path).is_none(), "{path}");
        }
        assert_eq!(local_anchor("#%E6%96%B0%E5%A2%9E").unwrap(), "新增");
    }

    #[test]
    fn missing_and_remote_images_keep_their_content() {
        for destination in ["missing.png", "https://example.com/picture.png"] {
            let lines = parse(&format!("![替代文字]({destination})"));
            assert_eq!(lines[0].kind, ChangeKind::Image);
            assert_eq!(lines[0].text, "替代文字");
            assert_eq!(lines[0].destination, destination);
            assert_eq!(lines[0].image_width, 0);
        }
    }

    #[test]
    fn embedded_image_bytes_render_without_a_runtime_file() {
        let bytes = include_bytes!("../../../assets/icons/app-mark.png");
        let lines = parse_images("![标志](./images/mark.png)", &[("images/mark.png", bytes)]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "标志");
        assert_eq!(lines[0].image_width, 1024);
        assert_eq!(lines[0].image_height, 1024);
        assert_eq!(lines[0].image.size().width, 1024);
    }
}
