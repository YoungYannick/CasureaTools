use super::exif::add_exif;
use super::{Category, Collector, ContainerInfo, Detail, Group, clean_text};
use crate::tools::Issue;

fn app_segment(marker: u8, payload: &[u8]) -> String {
    let label = format!("APP{}", marker - 0xE0);
    let text: String = payload
        .iter()
        .copied()
        .take(32)
        .take_while(|&byte| (0x20..0x7F).contains(&byte))
        .map(char::from)
        .collect();
    let text = text.trim();
    if text.len() >= 3 {
        format!("{label} · {text} · {} B", payload.len())
    } else {
        format!("{label} · {} B", payload.len())
    }
}

pub(super) fn scan_jpeg(
    bytes: &[u8],
    collector: &mut Collector,
) -> Result<Vec<(usize, usize)>, Issue> {
    if bytes.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(Issue::new("image.corrupt"));
    }
    let mut removed = Vec::new();
    let mut pos = 2usize;
    let mut exif_payload: Option<(usize, usize)> = None;
    let mut icc_bytes = 0usize;
    let mut icc_chunks = 0usize;
    let mut xmp_bytes = 0usize;
    let mut xmp_count = 0usize;
    let mut iptc_bytes = 0usize;
    let mut iptc_count = 0usize;
    let mut comment_bytes = 0usize;
    let mut comments = Vec::new();
    let mut jfif: Option<String> = None;
    let mut adobe = false;
    let mut other_apps = Vec::new();
    let mut sos_start = None;
    while pos < bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }
        let marker_start = pos;
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else {
            break;
        };
        pos += 1;
        match marker {
            0x00 | 0xD8 => continue,
            0xD9 => break,
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let Some(length_bytes) = bytes.get(pos..pos + 2) else {
            break;
        };
        let length = u16::from_be_bytes([length_bytes[0], length_bytes[1]]) as usize;
        if length < 2 {
            break;
        }
        let payload_start = pos + 2;
        let Some(segment_end) = pos.checked_add(length) else {
            break;
        };
        if segment_end > bytes.len() {
            break;
        }
        let payload = &bytes[payload_start..segment_end];
        if marker == 0xDA {
            sos_start = Some(marker_start);
            break;
        }
        let mut remove = false;
        match marker {
            0xE0 => {
                if payload.starts_with(b"JFIF\0") && payload.len() >= 7 {
                    jfif = Some(format!("JFIF {}.{:02}", payload[5], payload[6]));
                } else {
                    other_apps.push(app_segment(marker, payload));
                }
            }
            0xE1 => {
                if payload.starts_with(b"Exif\0\0") {
                    collector.charge(payload.len())?;
                    exif_payload = Some((payload_start + 6, segment_end));
                    remove = true;
                } else if payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
                    || payload.starts_with(b"http://ns.adobe.com/xmp/extension/\0")
                {
                    collector.charge(payload.len())?;
                    xmp_bytes += payload.len();
                    xmp_count += 1;
                    remove = true;
                } else {
                    other_apps.push(app_segment(marker, payload));
                }
            }
            0xE2 => {
                if payload.starts_with(b"ICC_PROFILE\0") {
                    collector.charge(payload.len())?;
                    icc_bytes += payload.len().saturating_sub(14);
                    icc_chunks += 1;
                    remove = true;
                } else {
                    other_apps.push(app_segment(marker, payload));
                }
            }
            0xED => {
                if payload.starts_with(b"Photoshop 3.0\0") {
                    collector.charge(payload.len())?;
                    iptc_bytes += payload.len();
                    iptc_count += 1;
                    remove = true;
                } else {
                    other_apps.push(app_segment(marker, payload));
                }
            }
            0xEE => {
                if payload.starts_with(b"Adobe") {
                    adobe = true;
                } else {
                    other_apps.push(app_segment(marker, payload));
                }
            }
            0xFE => {
                collector.charge(payload.len())?;
                comment_bytes += payload.len();
                let text = clean_text(payload);
                if !text.is_empty() {
                    comments.push(text);
                }
                remove = true;
            }
            0xE3..=0xEC | 0xEF => other_apps.push(app_segment(marker, payload)),
            _ => {}
        }
        if remove {
            removed.push((marker_start, segment_end));
        }
        pos = segment_end;
    }
    if sos_start.is_none() {
        return Err(Issue::new("image.corrupt"));
    }
    if let Some((start, end)) = exif_payload {
        add_exif(collector, &bytes[start..end], end - start);
    }
    if xmp_count > 0 {
        collector.add_category(Category::Xmp, Detail::Bytes(xmp_bytes));
    }
    if iptc_count > 0 {
        collector.add_category(Category::Iptc, Detail::Bytes(iptc_bytes));
    }
    if icc_chunks > 0 {
        collector.add_category(Category::Icc, Detail::Bytes(icc_bytes));
    }
    if comment_bytes > 0 {
        collector.add_category(Category::Comment, Detail::Bytes(comment_bytes));
        for comment in comments {
            collector.add_field(Group::Other, "exif.comment", comment);
        }
    }
    let mut format = String::from("JPEG");
    if let Some(jfif) = jfif {
        format.push_str(&format!(" · {jfif}"));
    }
    if adobe {
        format.push_str(" · Adobe APP14");
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: format,
    });
    for item in other_apps {
        collector.container.push(ContainerInfo {
            label_key: "exif.container_other_segments",
            value: item,
        });
    }
    Ok(removed)
}
