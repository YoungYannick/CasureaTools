use super::png::scan_png_chunks;
use super::{Collector, ContainerInfo, strip_ranges};
use crate::tools::Issue;

struct IcoEntry {
    header: [u8; 16],
    payload_start: usize,
    payload_end: usize,
    png: bool,
    removed: Vec<(usize, usize)>,
}

pub(super) struct IcoPlan {
    entries: Vec<IcoEntry>,
}

pub(super) fn scan_ico(bytes: &[u8], collector: &mut Collector) -> Result<IcoPlan, Issue> {
    if bytes.get(..4) != Some(&[0, 0, 1, 0]) || bytes.len() < 6 {
        return Err(Issue::new("image.corrupt"));
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if count == 0 || count > 256 {
        return Err(Issue::new("image.corrupt"));
    }
    let directory_end = 6 + count * 16;
    if directory_end > bytes.len() {
        return Err(Issue::new("image.corrupt"));
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let header_start = 6 + index * 16;
        let header: [u8; 16] = bytes[header_start..header_start + 16]
            .try_into()
            .map_err(|_| Issue::new("image.corrupt"))?;
        let size = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
        let offset = u32::from_le_bytes([header[12], header[13], header[14], header[15]]) as usize;
        let payload_end = offset
            .checked_add(size)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        if offset < directory_end || size == 0 || payload_end > bytes.len() {
            return Err(Issue::new("image.corrupt"));
        }
        let payload = &bytes[offset..payload_end];
        let png = payload.starts_with(b"\x89PNG\r\n\x1a\n");
        let removed = if png {
            scan_png_chunks(payload, collector)?.removed
        } else {
            Vec::new()
        };
        entries.push(IcoEntry {
            header,
            payload_start: offset,
            payload_end,
            png,
            removed,
        });
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: "ICO".into(),
    });
    collector.container.push(ContainerInfo {
        label_key: "exif.container_layers",
        value: count.to_string(),
    });
    Ok(IcoPlan { entries })
}

pub(super) fn strip_ico(bytes: &[u8], plan: &IcoPlan) -> Result<Vec<u8>, Issue> {
    let mut payloads = Vec::with_capacity(plan.entries.len());
    for entry in &plan.entries {
        let payload = &bytes[entry.payload_start..entry.payload_end];
        let stripped = if entry.png {
            strip_ranges(payload, &entry.removed)
        } else {
            payload.to_vec()
        };
        payloads.push(stripped);
    }
    let mut output = Vec::new();
    output.extend_from_slice(&bytes[..6]);
    let mut offset = 6 + plan.entries.len() * 16;
    for (entry, payload) in plan.entries.iter().zip(&payloads) {
        let mut header = entry.header;
        let size = u32::try_from(payload.len()).map_err(|_| Issue::new("exif.limit"))?;
        let offset_value = u32::try_from(offset).map_err(|_| Issue::new("exif.limit"))?;
        header[8..12].copy_from_slice(&size.to_le_bytes());
        header[12..16].copy_from_slice(&offset_value.to_le_bytes());
        output.extend_from_slice(&header);
        offset = offset
            .checked_add(payload.len())
            .ok_or_else(|| Issue::new("exif.limit"))?;
    }
    for payload in &payloads {
        output.extend_from_slice(payload);
    }
    Ok(output)
}
