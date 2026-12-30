mod exif;
mod gif;
mod ico;
mod jpeg;
mod other;
mod png;
#[cfg(test)]
mod tests;
mod webp;

use crate::tools::Issue;
use crate::tools::image::codec::{self, Format};
use gif::scan_gif;
use ico::{scan_ico, strip_ico};
use image::RgbaImage;
use jpeg::scan_jpeg;
use png::scan_png;
use std::collections::{BTreeMap, btree_map::Entry};
use std::io::Read;
use webp::{scan_webp, strip_webp};

pub const METADATA_LIMIT: usize = 4 * 1024 * 1024;
const TEXT_LIMIT: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Exif,
    Xmp,
    Iptc,
    Icc,
    Comment,
    Text,
    Time,
}

impl Category {
    pub fn key(self) -> &'static str {
        match self {
            Self::Exif => "exif.category_exif",
            Self::Xmp => "exif.category_xmp",
            Self::Iptc => "exif.category_iptc",
            Self::Icc => "exif.category_icc",
            Self::Comment => "exif.category_comment",
            Self::Text => "exif.category_text",
            Self::Time => "exif.category_time",
        }
    }

    pub fn class_key(self) -> &'static str {
        if self == Self::Icc {
            "exif.class_color"
        } else {
            "exif.class_privacy"
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Device,
    Capture,
    Location,
    Other,
}

impl Group {
    pub fn key(self) -> &'static str {
        match self {
            Self::Device => "exif.group_device",
            Self::Capture => "exif.group_capture",
            Self::Location => "exif.group_location",
            Self::Other => "exif.group_other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    Orientation(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetaField {
    pub group: Group,
    pub label_key: &'static str,
    pub value: FieldValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail {
    Fields(usize),
    Bytes(usize),
    Names(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryInfo {
    pub category: Category,
    pub detail: Detail,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerInfo {
    pub label_key: &'static str,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub categories: Vec<CategoryInfo>,
    pub fields: Vec<MetaField>,
    pub container: Vec<ContainerInfo>,
    pub orientation: u16,
}

impl Discovery {
    pub fn has_removable(&self) -> bool {
        !self.categories.is_empty()
    }

    pub fn removed(&self) -> Vec<Category> {
        self.categories.iter().map(|info| info.category).collect()
    }
}

#[derive(Default)]
struct Collector {
    categories: BTreeMap<Category, Detail>,
    fields: Vec<MetaField>,
    container: Vec<ContainerInfo>,
    orientation: u16,
    metadata_bytes: usize,
}

impl Collector {
    fn charge(&mut self, bytes: usize) -> Result<(), Issue> {
        let limit = || Issue::new("exif.limit").with("max", METADATA_LIMIT / 1024 / 1024);
        self.metadata_bytes = self.metadata_bytes.checked_add(bytes).ok_or_else(limit)?;
        if self.metadata_bytes > METADATA_LIMIT {
            return Err(limit());
        }
        Ok(())
    }

    fn add_category(&mut self, category: Category, detail: Detail) {
        match self.categories.entry(category) {
            Entry::Occupied(mut entry) => {
                let existing = entry.get_mut();
                *existing = match (existing.clone(), detail) {
                    (Detail::Bytes(a), Detail::Bytes(b)) => Detail::Bytes(a.saturating_add(b)),
                    (Detail::Fields(a), Detail::Fields(b)) => Detail::Fields(a.max(b)),
                    (Detail::Names(mut a), Detail::Names(b)) => {
                        for name in b {
                            if !a.contains(&name) {
                                a.push(name);
                            }
                        }
                        Detail::Names(a)
                    }
                    (existing, _) => existing,
                };
            }
            Entry::Vacant(entry) => {
                entry.insert(detail);
            }
        }
    }

    fn add_field(&mut self, group: Group, label_key: &'static str, value: String) {
        if !value.is_empty() {
            self.fields.push(MetaField {
                group,
                label_key,
                value: FieldValue::Text(value),
            });
        }
    }

    fn add_orientation(&mut self, orientation: u16) {
        if orientation > 1 && orientation <= 8 {
            self.orientation = orientation;
            self.fields.push(MetaField {
                group: Group::Location,
                label_key: "exif.orientation",
                value: FieldValue::Orientation(orientation),
            });
        }
    }

    fn finish(self) -> Discovery {
        Discovery {
            categories: self
                .categories
                .into_iter()
                .map(|(category, detail)| CategoryInfo { category, detail })
                .collect(),
            fields: self.fields,
            container: self.container,
            orientation: self.orientation.max(1),
        }
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut result: String = text.chars().take(max).collect();
        result.push('…');
        result
    }
}

fn clean_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    truncate_chars(trimmed, TEXT_LIMIT)
}

fn decode_latin1(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}

fn inflate_limited(bytes: &[u8]) -> Option<String> {
    let mut decoder = flate2::read::ZlibDecoder::new(bytes);
    let mut output = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = decoder.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        if output.len() + read > METADATA_LIMIT {
            return None;
        }
        output.extend_from_slice(&buffer[..read]);
    }
    Some(decode_latin1(&output))
}

fn strip_ranges(bytes: &[u8], ranges: &[(usize, usize)]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut cursor = 0usize;
    for &(start, end) in ranges {
        if start < cursor || end > bytes.len() || start > end {
            continue;
        }
        output.extend_from_slice(&bytes[cursor..start]);
        cursor = end;
    }
    output.extend_from_slice(&bytes[cursor..]);
    output
}

pub fn discover(bytes: &[u8], format: Format) -> Result<Discovery, Issue> {
    let mut collector = Collector::default();
    match format {
        Format::Jpeg => {
            scan_jpeg(bytes, &mut collector)?;
        }
        Format::Png => {
            scan_png(bytes, &mut collector)?;
        }
        Format::WebP => {
            scan_webp(bytes, &mut collector)?;
        }
        Format::Gif => {
            scan_gif(bytes, &mut collector)?;
        }
        Format::Bmp => {
            other::scan_bmp(bytes, &mut collector)?;
        }
        Format::Ico => {
            scan_ico(bytes, &mut collector)?;
        }
        Format::Tiff => {
            other::scan_tiff(bytes, &mut collector)?;
        }
        Format::Tga => {
            other::scan_tga(bytes, &mut collector)?;
        }
        Format::Qoi => {
            other::scan_qoi(bytes, &mut collector)?;
        }
    }
    Ok(collector.finish())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Container,
    Reencoded,
}

pub struct Cleaned {
    pub bytes: Vec<u8>,
    pub method: Method,
    pub lossy: bool,
    pub removed: Vec<Category>,
}

fn reencode(source: &RgbaImage, format: Format, quality: u8) -> Result<Vec<u8>, Issue> {
    let options = codec::Options {
        format,
        quality,
        compression: 1,
        width: None,
        height: None,
        keep_ratio: true,
        background: [255; 3],
        ico_sizes: Vec::new(),
        keep_metadata: false,
    };
    codec::encode(source, &options, &codec::Metadata::default())
}

fn verify(bytes: &[u8], expected: &codec::Decoded, exact: bool) -> Result<(), Issue> {
    let decoded = codec::decode(bytes).map_err(|_| Issue::new("exif.verify_failed"))?;
    if decoded.format != expected.format
        || decoded.layers.len() != expected.layers.len()
        || decoded
            .layers
            .iter()
            .zip(&expected.layers)
            .any(|(actual, original)| {
                actual.dimensions() != original.dimensions() || (exact && actual != original)
            })
    {
        return Err(Issue::new("exif.verify_failed"));
    }
    Ok(())
}

pub fn clean(
    bytes: &[u8],
    format: Format,
    decoded: &codec::Decoded,
    discovery: &Discovery,
) -> Result<Cleaned, Issue> {
    if !discovery.has_removable() {
        return Err(Issue::new("exif.nothing"));
    }
    let removed = discovery.removed();
    let orientation = discovery.orientation;
    let source = decoded.best_layer();
    let container = |stripped: Vec<u8>| -> Result<Cleaned, Issue> {
        verify(&stripped, decoded, true)?;
        Ok(Cleaned {
            bytes: stripped,
            method: Method::Container,
            lossy: false,
            removed: removed.clone(),
        })
    };
    let reencoded = |format: Format, quality: u8, lossy: bool| -> Result<Cleaned, Issue> {
        let bytes = reencode(source, format, quality)?;
        verify(&bytes, decoded, !lossy)?;
        Ok(Cleaned {
            bytes,
            method: Method::Reencoded,
            lossy,
            removed: removed.clone(),
        })
    };
    match format {
        Format::Jpeg if orientation <= 1 => {
            let mut collector = Collector::default();
            let ranges = scan_jpeg(bytes, &mut collector)?;
            container(strip_ranges(bytes, &ranges))
        }
        Format::Png if orientation <= 1 => {
            let mut collector = Collector::default();
            let ranges = scan_png(bytes, &mut collector)?;
            container(strip_ranges(bytes, &ranges))
        }
        Format::WebP if orientation <= 1 => {
            let mut collector = Collector::default();
            let plan = scan_webp(bytes, &mut collector)?;
            container(strip_webp(bytes, &plan)?)
        }
        Format::Gif => {
            let mut collector = Collector::default();
            let ranges = scan_gif(bytes, &mut collector)?;
            container(strip_ranges(bytes, &ranges))
        }
        Format::Ico => {
            if orientation > 1 {
                return Err(Issue::new("exif.orientation_unsupported"));
            }
            let mut collector = Collector::default();
            let plan = scan_ico(bytes, &mut collector)?;
            container(strip_ico(bytes, &plan)?)
        }
        Format::Jpeg => reencoded(Format::Jpeg, 95, true),
        Format::Png => reencoded(Format::Png, 85, false),
        Format::WebP => reencoded(Format::WebP, 85, false),
        Format::Tiff | Format::Bmp | Format::Tga => reencoded(format, 85, false),
        Format::Qoi => Err(Issue::new("exif.nothing")),
    }
}
