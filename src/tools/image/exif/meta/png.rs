use super::exif::add_exif;
use super::{
    Category, Collector, ContainerInfo, Detail, Group, TEXT_LIMIT, decode_latin1, inflate_limited,
    truncate_chars,
};
use crate::tools::Issue;

fn png_text(kind: &[u8; 4], payload: &[u8]) -> (String, Option<String>) {
    let Some(separator) = payload.iter().position(|byte| *byte == 0) else {
        return (String::new(), None);
    };
    let keyword = decode_latin1(&payload[..separator]);
    let rest = &payload[separator + 1..];
    let value = match kind {
        b"tEXt" => Some(decode_latin1(rest)),
        b"zTXt" => {
            if rest.len() >= 2 && rest[0] == 0 {
                inflate_limited(&rest[1..])
            } else {
                None
            }
        }
        b"iTXt" => {
            if rest.len() < 2 {
                None
            } else {
                let compressed = rest[0] == 1;
                let rest = &rest[2..];
                let Some(language_end) = rest.iter().position(|byte| *byte == 0) else {
                    return (keyword, None);
                };
                let rest = &rest[language_end + 1..];
                let Some(translated_end) = rest.iter().position(|byte| *byte == 0) else {
                    return (keyword, None);
                };
                let text = &rest[translated_end + 1..];
                if compressed {
                    inflate_limited(text)
                } else {
                    Some(decode_latin1(text))
                }
            }
        }
        _ => None,
    };
    (keyword, value)
}

fn add_png_text_field(collector: &mut Collector, keyword: &str, value: &str) {
    let value = truncate_chars(
        value.trim_matches(|c: char| c == '\0' || c.is_whitespace()),
        TEXT_LIMIT,
    );
    if value.is_empty() {
        return;
    }
    let label_key = match keyword {
        "Author" => "exif.artist",
        "Software" => "exif.software",
        "Comment" => "exif.comment",
        "Description" => "exif.description",
        "Copyright" => "exif.copyright",
        "Title" => "exif.title",
        "Creation Time" => "exif.date_modified",
        _ => "exif.text_field",
    };
    let value = if label_key == "exif.text_field" {
        format!("{keyword}: {value}")
    } else {
        value.to_owned()
    };
    collector.add_field(Group::Other, label_key, value);
}

pub(super) struct PngScan {
    pub(super) removed: Vec<(usize, usize)>,
    pub(super) color_space: Option<String>,
}

pub(super) fn scan_png_chunks(bytes: &[u8], collector: &mut Collector) -> Result<PngScan, Issue> {
    if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") {
        return Err(Issue::new("image.corrupt"));
    }
    let mut removed = Vec::new();
    let mut pos = 8usize;
    let mut exif_payload: Option<(usize, usize)> = None;
    let mut text_names: Vec<String> = Vec::new();
    let mut text_bytes = 0usize;
    let mut xmp_bytes = 0usize;
    let mut xmp_count = 0usize;
    let mut icc_bytes = 0usize;
    let mut icc_count = 0usize;
    let mut time_text: Option<String> = None;
    let mut color_space: Option<String> = None;
    let mut seen_iend = false;
    while pos < bytes.len() {
        let Some(header) = bytes.get(pos..pos + 8) else {
            return Err(Issue::new("image.corrupt"));
        };
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let kind: [u8; 4] = [header[4], header[5], header[6], header[7]];
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(length)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        let end = payload_end
            .checked_add(4)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        if end > bytes.len() {
            return Err(Issue::new("image.corrupt"));
        }
        let payload = &bytes[payload_start..payload_end];
        let mut remove = false;
        match &kind {
            b"eXIf" => {
                collector.charge(length)?;
                exif_payload = Some((payload_start, payload_end));
                remove = true;
            }
            b"iCCP" => {
                collector.charge(length)?;
                icc_bytes += length;
                icc_count += 1;
                remove = true;
            }
            b"tEXt" | b"zTXt" | b"iTXt" => {
                collector.charge(length)?;
                let (keyword, value) = png_text(&kind, payload);
                if keyword == "XML:com.adobe.xmp" {
                    xmp_bytes += length;
                    xmp_count += 1;
                } else {
                    text_bytes += length;
                    if !keyword.is_empty() && !text_names.iter().any(|name| name == &keyword) {
                        text_names.push(keyword.clone());
                    }
                    if let Some(value) = value {
                        add_png_text_field(collector, &keyword, &value);
                    }
                }
                remove = true;
            }
            b"tIME" => {
                collector.charge(length)?;
                if payload.len() == 7 {
                    let year = u16::from_be_bytes([payload[0], payload[1]]);
                    time_text = Some(format!(
                        "{year:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                        payload[2], payload[3], payload[4], payload[5], payload[6]
                    ));
                }
                remove = true;
            }
            b"sRGB" => color_space = Some("sRGB".into()),
            b"gAMA" | b"cHRM" => {
                if color_space.is_none() {
                    color_space = Some("gAMA / cHRM".into());
                }
            }
            b"cICP" => {
                if color_space.is_none() {
                    color_space = Some("cICP".into());
                }
            }
            b"IEND" => seen_iend = true,
            _ => {}
        }
        if remove {
            removed.push((pos, end));
        }
        pos = end;
        if seen_iend {
            break;
        }
    }
    if !seen_iend {
        return Err(Issue::new("image.corrupt"));
    }
    if let Some((start, end)) = exif_payload {
        add_exif(collector, &bytes[start..end], end - start);
    }
    if xmp_count > 0 {
        collector.add_category(Category::Xmp, Detail::Bytes(xmp_bytes));
    }
    if icc_count > 0 {
        collector.add_category(Category::Icc, Detail::Bytes(icc_bytes));
    }
    if text_bytes > 0 {
        collector.add_category(Category::Text, Detail::Names(text_names));
    }
    if let Some(time) = time_text {
        collector.add_category(Category::Time, Detail::Bytes(7));
        collector.add_field(Group::Other, "exif.date_modified", time);
    }
    Ok(PngScan {
        removed,
        color_space,
    })
}

pub(super) fn scan_png(
    bytes: &[u8],
    collector: &mut Collector,
) -> Result<Vec<(usize, usize)>, Issue> {
    let scan = scan_png_chunks(bytes, collector)?;
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: "PNG".into(),
    });
    if let Some(color_space) = scan.color_space {
        collector.container.push(ContainerInfo {
            label_key: "exif.container_color",
            value: color_space,
        });
    }
    Ok(scan.removed)
}
