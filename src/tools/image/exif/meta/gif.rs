use super::{Category, Collector, ContainerInfo, Detail, Group, clean_text};
use crate::tools::Issue;

pub(super) fn scan_gif(
    bytes: &[u8],
    collector: &mut Collector,
) -> Result<Vec<(usize, usize)>, Issue> {
    if bytes.len() < 13 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Err(Issue::new("image.corrupt"));
    }
    let packed = bytes[10];
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        let table_size = 3usize << ((packed & 0x07) + 1);
        pos = pos
            .checked_add(table_size)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        if pos > bytes.len() {
            return Err(Issue::new("image.corrupt"));
        }
    }
    let mut removed = Vec::new();
    let mut comments = Vec::new();
    let mut comment_bytes = 0usize;
    let mut xmp_bytes = 0usize;
    let mut xmp_count = 0usize;
    let mut loop_ext = false;
    let mut trailer = None;
    while pos < bytes.len() {
        let start = pos;
        match bytes[pos] {
            0x3B => {
                trailer = Some(pos);
                break;
            }
            0x21 => {
                let Some(&label) = bytes.get(pos + 1) else {
                    return Err(Issue::new("image.corrupt"));
                };
                pos += 2;
                let mut data = Vec::new();
                let mut first = true;
                let mut identifier = String::new();
                loop {
                    let Some(&length) = bytes.get(pos) else {
                        return Err(Issue::new("image.corrupt"));
                    };
                    pos += 1;
                    if length == 0 {
                        break;
                    }
                    let end = pos
                        .checked_add(length as usize)
                        .ok_or_else(|| Issue::new("image.corrupt"))?;
                    let Some(block) = bytes.get(pos..end) else {
                        return Err(Issue::new("image.corrupt"));
                    };
                    if label == 0xFF && first {
                        identifier = String::from_utf8_lossy(block).into_owned();
                    }
                    if label == 0xFE || (label == 0xFF && identifier.starts_with("XMP DataXMP")) {
                        data.extend_from_slice(block);
                    }
                    first = false;
                    pos = end;
                }
                let end = pos;
                match label {
                    0xFE => {
                        collector.charge(data.len())?;
                        comment_bytes += data.len();
                        let text = clean_text(&data);
                        if !text.is_empty() {
                            comments.push(text);
                        }
                        removed.push((start, end));
                    }
                    0xFF if identifier.starts_with("XMP DataXMP") => {
                        collector.charge(data.len())?;
                        xmp_bytes += data.len();
                        xmp_count += 1;
                        removed.push((start, end));
                    }
                    0xFF if identifier.starts_with("NETSCAPE2.0") => loop_ext = true,
                    _ => {}
                }
            }
            0x2C => {
                let descriptor_end = pos
                    .checked_add(10)
                    .ok_or_else(|| Issue::new("image.corrupt"))?;
                if descriptor_end > bytes.len() {
                    return Err(Issue::new("image.corrupt"));
                }
                let packed = bytes[pos + 9];
                pos = descriptor_end;
                if packed & 0x80 != 0 {
                    let table_size = 3usize << ((packed & 0x07) + 1);
                    pos = pos
                        .checked_add(table_size)
                        .ok_or_else(|| Issue::new("image.corrupt"))?;
                    if pos > bytes.len() {
                        return Err(Issue::new("image.corrupt"));
                    }
                }
                pos = pos
                    .checked_add(1)
                    .ok_or_else(|| Issue::new("image.corrupt"))?;
                if pos > bytes.len() {
                    return Err(Issue::new("image.corrupt"));
                }
                loop {
                    let Some(&length) = bytes.get(pos) else {
                        return Err(Issue::new("image.corrupt"));
                    };
                    pos += 1;
                    if length == 0 {
                        break;
                    }
                    pos = pos
                        .checked_add(length as usize)
                        .ok_or_else(|| Issue::new("image.corrupt"))?;
                    if pos > bytes.len() {
                        return Err(Issue::new("image.corrupt"));
                    }
                }
            }
            _ => return Err(Issue::new("image.corrupt")),
        }
    }
    if trailer.is_none() {
        return Err(Issue::new("image.corrupt"));
    }
    if comment_bytes > 0 {
        collector.add_category(Category::Comment, Detail::Bytes(comment_bytes));
        for comment in comments {
            collector.add_field(Group::Other, "exif.comment", comment);
        }
    }
    if xmp_count > 0 {
        collector.add_category(Category::Xmp, Detail::Bytes(xmp_bytes));
    }
    let mut format = String::from("GIF");
    if loop_ext {
        format.push_str(" · NETSCAPE2.0");
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: format,
    });
    Ok(removed)
}
