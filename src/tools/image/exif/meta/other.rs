use super::exif::add_exif;
use super::{Category, Collector, ContainerInfo, Detail, Group, clean_text};
use crate::tools::Issue;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn scan_bmp(bytes: &[u8], collector: &mut Collector) -> Result<(), Issue> {
    if bytes.get(..2) != Some(b"BM") || bytes.len() < 26 {
        return Err(Issue::new("image.corrupt"));
    }
    let header_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]) as usize;
    let version = match header_size {
        12 => "BMP OS/2",
        40 | 52 | 56 => "BMP V3",
        108 => "BMP V4",
        124 => "BMP V5",
        _ => "BMP",
    };
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: version.into(),
    });
    if header_size >= 124 && bytes.len() >= 14 + 124 {
        let cstype = u32::from_le_bytes([bytes[70], bytes[71], bytes[72], bytes[73]]);
        let profile_offset =
            u32::from_le_bytes([bytes[126], bytes[127], bytes[128], bytes[129]]) as usize;
        let profile_size =
            u32::from_le_bytes([bytes[130], bytes[131], bytes[132], bytes[133]]) as usize;
        if cstype == 0x4D42_4544
            && profile_size > 0
            && profile_offset
                .checked_add(profile_size)
                .is_some_and(|end| end <= bytes.len())
        {
            collector.charge(profile_size)?;
            collector.add_category(Category::Icc, Detail::Bytes(profile_size));
        }
    }
    Ok(())
}

fn tiff_value_size(kind: u16, count: u32) -> usize {
    let unit = match kind {
        1 | 2 | 6 | 7 => 1usize,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 1,
    };
    (count as usize).saturating_mul(unit)
}

pub(super) fn scan_tiff(bytes: &[u8], collector: &mut Collector) -> Result<(), Issue> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Err(Issue::new("image.corrupt")),
    };
    let word = |offset: usize| -> Option<u16> {
        let value: [u8; 2] = bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(value)
        } else {
            u16::from_be_bytes(value)
        })
    };
    let dword = |offset: usize| -> Option<u32> {
        let value: [u8; 4] = bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(value)
        } else {
            u32::from_be_bytes(value)
        })
    };
    let ifd = dword(4).ok_or_else(|| Issue::new("image.corrupt"))? as usize;
    let count = word(ifd).ok_or_else(|| Issue::new("image.corrupt"))? as usize;
    let mut tags = BTreeSet::new();
    let mut sizes: BTreeMap<u16, usize> = BTreeMap::new();
    for index in 0..count {
        let entry = ifd
            .checked_add(2 + index * 12)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        let tag = word(entry).ok_or_else(|| Issue::new("image.corrupt"))?;
        let kind = word(entry + 2).ok_or_else(|| Issue::new("image.corrupt"))?;
        let value_count = dword(entry + 4).ok_or_else(|| Issue::new("image.corrupt"))?;
        tags.insert(tag);
        sizes.insert(tag, tiff_value_size(kind, value_count));
    }
    let has_exif = [271u16, 272, 274, 306, 34665, 34853]
        .iter()
        .any(|tag| tags.contains(tag));
    if has_exif {
        add_exif(collector, bytes, 0);
    }
    if tags.contains(&700) {
        let size = sizes.get(&700).copied().unwrap_or(0);
        collector.charge(size)?;
        collector.add_category(Category::Xmp, Detail::Bytes(size));
    }
    let iptc_size: usize = [33723u16, 34377]
        .iter()
        .filter(|tag| tags.contains(tag))
        .map(|tag| sizes.get(tag).copied().unwrap_or(0))
        .sum();
    if iptc_size > 0 || tags.contains(&33723) || tags.contains(&34377) {
        collector.charge(iptc_size)?;
        collector.add_category(Category::Iptc, Detail::Bytes(iptc_size));
    }
    if tags.contains(&34675) {
        let size = sizes.get(&34675).copied().unwrap_or(0);
        collector.charge(size)?;
        collector.add_category(Category::Icc, Detail::Bytes(size));
    }
    let text_tags: Vec<u16> = [270u16, 305, 315, 33432]
        .into_iter()
        .filter(|tag| tags.contains(tag))
        .collect();
    if !text_tags.is_empty() {
        let size: usize = text_tags
            .iter()
            .map(|tag| sizes.get(tag).copied().unwrap_or(0))
            .sum();
        collector.charge(size)?;
        collector.add_category(Category::Text, Detail::Bytes(size));
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: format!("TIFF · {}", if little { "II" } else { "MM" }),
    });
    Ok(())
}

pub(super) fn scan_tga(bytes: &[u8], collector: &mut Collector) -> Result<(), Issue> {
    if bytes.len() < 18 {
        return Err(Issue::new("image.corrupt"));
    }
    let id_length = bytes[0] as usize;
    let image_type = bytes[2];
    let mut format = String::from("TGA");
    if matches!(image_type, 9..=11) {
        format.push_str(" · RLE");
    }
    let mut text_names = Vec::new();
    let mut text_bytes = 0usize;
    if id_length > 0
        && let Some(end) = 18usize.checked_add(id_length)
        && end <= bytes.len()
    {
        collector.charge(id_length)?;
        let text = clean_text(&bytes[18..end]);
        if !text.is_empty() {
            text_bytes += id_length;
            text_names.push("Image ID".into());
            collector.add_field(Group::Other, "exif.image_id", text);
        }
    }
    let mut time_text = None;
    if bytes.len() >= 26 && &bytes[bytes.len() - 18..] == b"TRUEVISION-XFILE.\0" {
        format.push_str(" · TGA 2.0");
        let footer = bytes.len() - 26;
        let extension_offset = u32::from_le_bytes([
            bytes[footer],
            bytes[footer + 1],
            bytes[footer + 2],
            bytes[footer + 3],
        ]) as usize;
        if extension_offset > 0
            && extension_offset
                .checked_add(495)
                .is_some_and(|end| end <= bytes.len())
        {
            let extension = &bytes[extension_offset..extension_offset + 495];
            let author = clean_text(&extension[2..43]);
            let comments = clean_text(&extension[43..367]);
            let job = clean_text(&extension[379..420]);
            let software = clean_text(&extension[426..467]);
            let month = u16::from_le_bytes([extension[367], extension[368]]);
            let day = u16::from_le_bytes([extension[369], extension[370]]);
            let year = u16::from_le_bytes([extension[371], extension[372]]);
            let hour = u16::from_le_bytes([extension[373], extension[374]]);
            let minute = u16::from_le_bytes([extension[375], extension[376]]);
            let second = u16::from_le_bytes([extension[377], extension[378]]);
            if !author.is_empty() {
                collector.charge(author.len())?;
                text_bytes += author.len();
                text_names.push("Author".into());
                collector.add_field(Group::Other, "exif.artist", author);
            }
            if !software.is_empty() {
                collector.charge(software.len())?;
                text_bytes += software.len();
                text_names.push("Software".into());
                collector.add_field(Group::Other, "exif.software", software);
            }
            if !job.is_empty() {
                collector.charge(job.len())?;
                text_bytes += job.len();
                text_names.push("Job".into());
                collector.add_field(Group::Other, "exif.job", job);
            }
            if !comments.is_empty() {
                collector.charge(comments.len())?;
                collector.add_category(Category::Comment, Detail::Bytes(comments.len()));
                collector.add_field(Group::Other, "exif.comment", comments);
            }
            if year != 0 || month != 0 || day != 0 || hour != 0 || minute != 0 || second != 0 {
                time_text = Some(format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
                ));
            }
        }
    }
    if text_bytes > 0 {
        collector.add_category(Category::Text, Detail::Names(text_names));
    }
    if let Some(time) = time_text {
        collector.add_category(Category::Time, Detail::Bytes(12));
        collector.add_field(Group::Other, "exif.date_modified", time);
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: format,
    });
    Ok(())
}

pub(super) fn scan_qoi(bytes: &[u8], collector: &mut Collector) -> Result<(), Issue> {
    if bytes.get(..4) != Some(b"qoif") {
        return Err(Issue::new("image.corrupt"));
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: "QOI".into(),
    });
    Ok(())
}
