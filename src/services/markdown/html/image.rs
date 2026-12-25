use super::super::parser::{Block, BlockKind, ImageData};
use super::Context;
use super::parse::Element;

pub(super) fn image_block(element: &Element, context: &Context) -> Block {
    let size = image_size(element);
    Block {
        kind: BlockKind::Image(ImageData {
            source: element.attr("src").unwrap_or_default().to_owned(),
            width_request: size.width,
            height_request: size.height,
            width_percent: size.width_percent,
            max_width: size.max_width,
            max_height: size.max_height,
            max_width_percent: size.max_width_percent,
        }),
        align: context.align,
        quote: context.quote,
        indent: context.indent,
        group: context.group,
        anchor: context.anchor.clone(),
        text: element.attr("alt").unwrap_or_default().to_owned(),
        ..Default::default()
    }
}

#[derive(Default, Clone)]
pub(in crate::services::markdown) struct ImageSize {
    pub(in crate::services::markdown) width: i32,
    pub(in crate::services::markdown) height: i32,
    pub(in crate::services::markdown) width_percent: i32,
    pub(in crate::services::markdown) max_width: i32,
    pub(in crate::services::markdown) max_height: i32,
    pub(in crate::services::markdown) max_width_percent: i32,
}

enum Dimension {
    Auto,
    Pixels(i32),
    Percent(i32),
}

fn image_size(element: &Element) -> ImageSize {
    image_size_from_attrs(&element.attrs)
}

pub(super) fn image_size_from_attrs(attrs: &[(String, String)]) -> ImageSize {
    let mut size = ImageSize::default();
    let attr = |name: &str| {
        attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    for (name, kind) in [
        ("width", SizeKind::Width),
        ("height", SizeKind::Height),
        ("max-width", SizeKind::MaxWidth),
        ("max-height", SizeKind::MaxHeight),
    ] {
        if let Some(value) = attr(name)
            && let Some(dimension) = dimension(value)
        {
            apply_dimension(&mut size, kind, dimension);
        }
    }
    if let Some(style) = attr("style") {
        for declaration in style.split(';') {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let kind = match name.trim().to_ascii_lowercase().as_str() {
                "width" => SizeKind::Width,
                "height" => SizeKind::Height,
                "max-width" => SizeKind::MaxWidth,
                "max-height" => SizeKind::MaxHeight,
                _ => continue,
            };
            if let Some(dimension) = dimension(value) {
                apply_dimension(&mut size, kind, dimension);
            }
        }
    }
    size
}

#[derive(Clone, Copy)]
enum SizeKind {
    Width,
    Height,
    MaxWidth,
    MaxHeight,
}

fn dimension(value: &str) -> Option<Dimension> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    if value == "auto" {
        return Some(Dimension::Auto);
    }
    if let Some(number) = value.strip_suffix("px").or_else(|| {
        (!value.contains('%') && value.chars().all(|ch| ch.is_ascii_digit()))
            .then_some(value.as_str())
    }) && let Ok(number) = number.trim().parse::<u32>()
        && number > 0
    {
        return Some(Dimension::Pixels(number.min(8_192) as i32));
    }
    if let Some(number) = value.strip_suffix('%')
        && let Ok(number) = number.trim().parse::<u32>()
        && number > 0
    {
        return Some(Dimension::Percent(number.min(1_000) as i32));
    }
    None
}

fn apply_dimension(size: &mut ImageSize, kind: SizeKind, dimension: Dimension) {
    match (kind, dimension) {
        (SizeKind::Width, Dimension::Auto) => {
            size.width = 0;
            size.width_percent = 0;
        }
        (SizeKind::Width, Dimension::Pixels(value)) => {
            size.width = value;
            size.width_percent = 0;
        }
        (SizeKind::Width, Dimension::Percent(value)) => {
            size.width = 0;
            size.width_percent = value;
        }
        (SizeKind::Height, Dimension::Auto) => size.height = 0,
        (SizeKind::Height, Dimension::Pixels(value)) => size.height = value,
        (SizeKind::Height, Dimension::Percent(_)) => {}
        (SizeKind::MaxWidth, Dimension::Auto) => {
            size.max_width = 0;
            size.max_width_percent = 0;
        }
        (SizeKind::MaxWidth, Dimension::Pixels(value)) => size.max_width = value,
        (SizeKind::MaxWidth, Dimension::Percent(value)) => size.max_width_percent = value,
        (SizeKind::MaxHeight, Dimension::Auto) => size.max_height = 0,
        (SizeKind::MaxHeight, Dimension::Pixels(value)) => size.max_height = value,
        (SizeKind::MaxHeight, Dimension::Percent(_)) => {}
    }
}
