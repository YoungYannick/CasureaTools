use super::exif::add_exif;
use super::{Category, Collector, ContainerInfo, Detail};
use crate::tools::Issue;

pub(super) struct WebpPlan {
    removed: Vec<(usize, usize)>,
    vp8x_payload: Option<usize>,
}

pub(super) fn scan_webp(bytes: &[u8], collector: &mut Collector) -> Result<WebpPlan, Issue> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(Issue::new("image.corrupt"));
    }
    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let riff_end = 8usize
        .checked_add(riff_size)
        .ok_or_else(|| Issue::new("image.corrupt"))?;
    if riff_end != bytes.len() {
        return Err(Issue::new("image.corrupt"));
    }
    let mut removed = Vec::new();
    let mut vp8x_payload = None;
    let mut exif_payload: Option<(usize, usize)> = None;
    let mut xmp_bytes = 0usize;
    let mut xmp_count = 0usize;
    let mut icc_bytes = 0usize;
    let mut icc_count = 0usize;
    let mut codec = "WebP";
    let mut pos = 12usize;
    while pos < riff_end {
        let Some(header) = bytes.get(pos..pos + 8) else {
            return Err(Issue::new("image.corrupt"));
        };
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(size)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        let padded_end = payload_end
            .checked_add(size & 1)
            .ok_or_else(|| Issue::new("image.corrupt"))?;
        if padded_end > riff_end {
            return Err(Issue::new("image.corrupt"));
        }
        let payload = &bytes[payload_start..payload_end];
        match &header[..4] {
            b"EXIF" => {
                collector.charge(size)?;
                exif_payload = Some((payload_start, payload_end));
                removed.push((pos, padded_end));
            }
            b"XMP " => {
                collector.charge(size)?;
                xmp_bytes += size;
                xmp_count += 1;
                removed.push((pos, padded_end));
            }
            b"ICCP" => {
                collector.charge(size)?;
                icc_bytes += size;
                icc_count += 1;
                removed.push((pos, padded_end));
            }
            b"VP8X" => {
                vp8x_payload = Some(payload_start);
                if payload.len() >= 10 {
                    codec = "WebP · VP8X";
                }
            }
            b"VP8 " => codec = "WebP · VP8",
            b"VP8L" => codec = "WebP · VP8L",
            _ => {}
        }
        pos = padded_end;
    }
    if let Some((start, end)) = exif_payload {
        let payload = &bytes[start..end];
        let tiff = payload.strip_prefix(b"Exif\0\0").unwrap_or(payload);
        add_exif(collector, tiff, payload.len());
    }
    if xmp_count > 0 {
        collector.add_category(Category::Xmp, Detail::Bytes(xmp_bytes));
    }
    if icc_count > 0 {
        collector.add_category(Category::Icc, Detail::Bytes(icc_bytes));
    }
    collector.container.push(ContainerInfo {
        label_key: "exif.container_format",
        value: codec.into(),
    });
    Ok(WebpPlan {
        removed,
        vp8x_payload,
    })
}

pub(super) fn strip_webp(bytes: &[u8], plan: &WebpPlan) -> Result<Vec<u8>, Issue> {
    let mut chunks = Vec::new();
    let mut pos = 12usize;
    while pos < bytes.len() {
        let header = &bytes[pos..pos + 8];
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let padded_end = pos + 8 + size + (size & 1);
        if plan.removed.iter().any(|(start, _)| *start == pos) {
            pos = padded_end;
            continue;
        }
        if plan.vp8x_payload == Some(pos + 8) && size >= 1 {
            let mut payload = bytes[pos + 8..pos + 8 + size].to_vec();
            payload[0] &= !0x2C;
            chunks.extend_from_slice(&header[..4]);
            chunks.extend_from_slice(&(size as u32).to_le_bytes());
            chunks.extend_from_slice(&payload);
            if size & 1 == 1 {
                chunks.push(0);
            }
        } else {
            chunks.extend_from_slice(&bytes[pos..padded_end]);
        }
        pos = padded_end;
    }
    let riff_size = u32::try_from(4 + chunks.len()).map_err(|_| Issue::new("exif.limit"))?;
    let mut output = Vec::with_capacity(8 + chunks.len());
    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&riff_size.to_le_bytes());
    output.extend_from_slice(b"WEBP");
    output.extend_from_slice(&chunks);
    Ok(output)
}
