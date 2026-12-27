use crate::tools::image::codec::{self, Format, Metadata, Options};
use image::{Rgba, RgbaImage};

pub(crate) fn sample(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([
            (x * 255 / width.max(1)) as u8,
            (y * 255 / height.max(1)) as u8,
            if (x + y) % 2 == 0 { 40 } else { 200 },
            255,
        ])
    })
}

pub(crate) fn icc() -> Vec<u8> {
    b"fixture-icc-profile-0123456789".to_vec()
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    data: Vec<u8>,
}

impl Entry {
    fn ascii(tag: u16, text: &str) -> Self {
        let mut data = text.as_bytes().to_vec();
        data.push(0);
        Self {
            tag,
            kind: 2,
            count: data.len() as u32,
            data,
        }
    }

    fn short(tag: u16, values: &[u16]) -> Self {
        let data = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        Self {
            tag,
            kind: 3,
            count: values.len() as u32,
            data,
        }
    }

    fn long(tag: u16, value: u32) -> Self {
        Self {
            tag,
            kind: 4,
            count: 1,
            data: value.to_le_bytes().to_vec(),
        }
    }

    fn rational(tag: u16, values: &[(u32, u32)]) -> Self {
        let data = values
            .iter()
            .flat_map(|(numerator, denominator)| {
                let mut bytes = Vec::new();
                bytes.extend_from_slice(&numerator.to_le_bytes());
                bytes.extend_from_slice(&denominator.to_le_bytes());
                bytes
            })
            .collect();
        Self {
            tag,
            kind: 5,
            count: values.len() as u32,
            data,
        }
    }

    fn undefined(tag: u16, bytes: &[u8]) -> Self {
        Self {
            tag,
            kind: 7,
            count: bytes.len() as u32,
            data: bytes.to_vec(),
        }
    }

    fn byte(tag: u16, values: &[u8]) -> Self {
        Self {
            tag,
            kind: 1,
            count: values.len() as u32,
            data: values.to_vec(),
        }
    }
}

fn ifd_size(entries: &[Entry]) -> usize {
    2 + entries.len() * 12
        + 4
        + entries
            .iter()
            .filter(|entry| entry.data.len() > 4)
            .map(|entry| entry.data.len() + (entry.data.len() & 1))
            .sum::<usize>()
}

fn write_ifd(
    out: &mut Vec<u8>,
    entries: &[Entry],
    start: usize,
    exif_offset: u32,
    gps_offset: u32,
) {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by_key(|entry| entry.tag);
    out.extend_from_slice(&(sorted.len() as u16).to_le_bytes());
    let mut data_offset = start + 2 + sorted.len() * 12 + 4;
    let mut data = Vec::new();
    for entry in &sorted {
        out.extend_from_slice(&entry.tag.to_le_bytes());
        out.extend_from_slice(&entry.kind.to_le_bytes());
        out.extend_from_slice(&entry.count.to_le_bytes());
        let value = if entry.tag == 0x8769 {
            exif_offset
        } else if entry.tag == 0x8825 {
            gps_offset
        } else if entry.data.len() <= 4 {
            let mut bytes = [0u8; 4];
            bytes[..entry.data.len()].copy_from_slice(&entry.data);
            u32::from_le_bytes(bytes)
        } else {
            let offset = data_offset as u32;
            data.extend_from_slice(&entry.data);
            if entry.data.len() & 1 == 1 {
                data.push(0);
            }
            data_offset += entry.data.len() + (entry.data.len() & 1);
            offset
        };
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&data);
}

pub(crate) fn tiff(orientation: u16, gps: bool) -> Vec<u8> {
    tiff_with_comment(orientation, gps, "fixture comment")
}

fn tiff_with_comment(orientation: u16, gps: bool, comment: &str) -> Vec<u8> {
    let mut main = vec![
        Entry::ascii(0x010E, "Fixture description"),
        Entry::ascii(0x010F, "Casurea"),
        Entry::ascii(0x0110, "FixtureCam X1"),
        Entry::short(0x0112, &[orientation]),
        Entry::ascii(0x0131, "Casurea Tools Test"),
        Entry::ascii(0x0132, "2026:01:02 03:04:05"),
        Entry::ascii(0x013B, "Example Author"),
        Entry::ascii(0x8298, "Example Copyright"),
        Entry::long(0x8769, 0),
    ];
    let exif = vec![
        Entry::rational(0x829A, &[(1, 125)]),
        Entry::rational(0x829D, &[(28, 10)]),
        Entry::short(0x8827, &[200]),
        Entry::ascii(0x9003, "2026:01:02 03:04:05"),
        Entry::rational(0x920A, &[(50, 1)]),
        Entry::undefined(
            0x9286,
            &[b"ASCII\0\0\0".as_slice(), comment.as_bytes()].concat(),
        ),
        Entry::ascii(0xA431, "SN-0001"),
        Entry::ascii(0xA434, "Fixture 50mm F1.8"),
    ];
    let mut gps_entries = Vec::new();
    if gps {
        main.push(Entry::long(0x8825, 0));
        gps_entries = vec![
            Entry::ascii(0x0001, "N"),
            Entry::rational(0x0002, &[(31, 1), (13, 1), (4800, 100)]),
            Entry::ascii(0x0003, "E"),
            Entry::rational(0x0004, &[(121, 1), (28, 1), (1200, 100)]),
            Entry::byte(0x0005, &[0]),
            Entry::rational(0x0006, &[(1200, 10)]),
        ];
    }
    let main_offset = 8usize;
    let exif_offset = main_offset + ifd_size(&main);
    let gps_offset = exif_offset + ifd_size(&exif);
    let mut out = Vec::new();
    out.extend_from_slice(b"II*\0");
    out.extend_from_slice(&(main_offset as u32).to_le_bytes());
    write_ifd(
        &mut out,
        &main,
        main_offset,
        exif_offset as u32,
        gps_offset as u32,
    );
    write_ifd(&mut out, &exif, exif_offset, 0, 0);
    if gps {
        write_ifd(&mut out, &gps_entries, gps_offset, 0, 0);
    }
    out
}

fn encode_with(
    format: Format,
    image: &RgbaImage,
    exif: Option<Vec<u8>>,
    icc: Option<Vec<u8>>,
) -> Vec<u8> {
    let options = Options {
        format,
        quality: 95,
        compression: 1,
        width: None,
        height: None,
        keep_ratio: true,
        background: [255; 3],
        ico_sizes: Vec::new(),
        keep_metadata: true,
    };
    codec::encode(image, &options, &Metadata { icc, exif }).unwrap()
}

fn jpeg_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xFF, marker];
    segment.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    segment.extend_from_slice(payload);
    segment
}

pub(crate) fn jpeg(orientation: u16, gps: bool) -> Vec<u8> {
    let mut bytes = encode_with(
        Format::Jpeg,
        &sample(64, 48),
        Some(tiff(orientation, gps)),
        Some(icc()),
    );
    let mut extra = jpeg_segment(
        0xE1,
        b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta>fixture</x:xmpmeta>",
    );
    extra.extend_from_slice(&jpeg_segment(0xED, b"Photoshop 3.0\0fixture iptc"));
    extra.extend_from_slice(&jpeg_segment(0xFE, b"fixture jpeg comment"));
    bytes.splice(2..2, extra);
    bytes
}

pub(crate) fn jpeg_with_other_apps() -> Vec<u8> {
    let mut bytes = encode_with(Format::Jpeg, &sample(16, 16), None, None);
    let mut extra = jpeg_segment(0xE3, b"CustomApp\0payload");
    extra.extend_from_slice(&jpeg_segment(0xE4, &[0, 1, 2, 3]));
    bytes.splice(2..2, extra);
    bytes
}

pub(crate) fn jpeg_with_long_comment() -> Vec<u8> {
    let comment = "这是一段较长的 EXIF 用户注释，用于验证元数据列表在长文本下自动换行并撑开行高，不会与下一行重叠。".repeat(3);
    encode_with(
        Format::Jpeg,
        &sample(64, 48),
        Some(tiff_with_comment(1, false, &comment)),
        None,
    )
}

pub(crate) fn jpeg_with_large_comment() -> Vec<u8> {
    let mut bytes = encode_with(Format::Jpeg, &sample(8, 8), None, None);
    let payload = vec![b'a'; 65_000];
    let segment = jpeg_segment(0xFE, &payload);
    let mut extra = Vec::new();
    for _ in 0..70 {
        extra.extend_from_slice(&segment);
    }
    bytes.splice(2..2, extra);
    bytes
}

pub(crate) fn png(orientation: u16) -> Vec<u8> {
    encode_with(
        Format::Png,
        &sample(64, 48),
        Some(tiff(orientation, false)),
        Some(icc()),
    )
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(12 + data.len());
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    chunk.extend_from_slice(&crc.finalize().to_be_bytes());
    chunk
}

fn insert_png_chunk(bytes: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let iend = bytes.len() - 12;
    let chunk = png_chunk(kind, data);
    bytes.splice(iend..iend, chunk);
}

pub(crate) fn png_with_text() -> Vec<u8> {
    let mut bytes = png(1);
    insert_png_chunk(&mut bytes, b"tEXt", b"Author\0Example Author");
    insert_png_chunk(&mut bytes, b"tEXt", b"Comment\0fixture comment");
    let mut compressed = Vec::new();
    {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(&mut compressed, flate2::Compression::default());
        encoder.write_all(b"Fixture description").unwrap();
        encoder.finish().unwrap();
    }
    let mut ztxt = b"Description\0\0".to_vec();
    ztxt.extend_from_slice(&compressed);
    insert_png_chunk(&mut bytes, b"zTXt", &ztxt);
    let mut itxt = b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta>fixture</x:xmpmeta>".to_vec();
    itxt[21] = 0;
    insert_png_chunk(&mut bytes, b"iTXt", &itxt);
    insert_png_chunk(&mut bytes, b"tIME", &[0x07, 0xEA, 1, 2, 3, 4, 5]);
    bytes
}

pub(crate) fn webp(orientation: u16) -> Vec<u8> {
    encode_with(
        Format::WebP,
        &sample(64, 48),
        Some(tiff(orientation, false)),
        Some(icc()),
    )
}

pub(crate) fn gif() -> Vec<u8> {
    let mut bytes = encode_with(Format::Gif, &sample(64, 48), None, None);
    let trailer = bytes.pop().unwrap();
    let comment = b"fixture gif comment";
    bytes.extend_from_slice(&[0x21, 0xFE, comment.len() as u8]);
    bytes.extend_from_slice(comment);
    bytes.push(0);
    let xmp = b"<x:xmpmeta>fixture</x:xmpmeta>";
    bytes.extend_from_slice(&[0x21, 0xFF, 11]);
    bytes.extend_from_slice(b"XMP DataXMP");
    bytes.push(xmp.len() as u8);
    bytes.extend_from_slice(xmp);
    bytes.push(0);
    bytes.push(trailer);
    bytes
}

pub(crate) fn tga() -> Vec<u8> {
    let mut bytes = encode_with(Format::Tga, &sample(64, 48), None, None);
    let id = b"fixture tga id";
    bytes[0] = id.len() as u8;
    bytes.splice(18..18, id.iter().copied());
    bytes
}

pub(crate) fn ico() -> Vec<u8> {
    let png = encode_with(Format::Png, &sample(16, 16), Some(tiff(1, false)), None);
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    let mut entry = [0u8; 16];
    entry[0] = 16;
    entry[1] = 16;
    entry[4..6].copy_from_slice(&1u16.to_le_bytes());
    entry[6..8].copy_from_slice(&32u16.to_le_bytes());
    entry[8..12].copy_from_slice(&(png.len() as u32).to_le_bytes());
    entry[12..16].copy_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(&entry);
    out.extend_from_slice(&png);
    out
}

pub(crate) fn bmp() -> Vec<u8> {
    encode_with(Format::Bmp, &sample(64, 48), None, None)
}

pub(crate) fn bmp_with_icc() -> Vec<u8> {
    let base = bmp();
    let pixel_offset = u32::from_le_bytes(base[10..14].try_into().unwrap()) as usize;
    let width = i32::from_le_bytes(base[18..22].try_into().unwrap());
    let height = i32::from_le_bytes(base[22..26].try_into().unwrap());
    let bpp = u16::from_le_bytes(base[28..30].try_into().unwrap());
    let pixels = &base[pixel_offset..];
    let profile = icc();
    let profile_offset = 14 + 124 + pixels.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((14 + 124 + pixels.len() + profile.len()) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((14 + 124) as u32).to_le_bytes());
    let mut header = vec![0u8; 124];
    header[0..4].copy_from_slice(&124u32.to_le_bytes());
    header[4..8].copy_from_slice(&width.to_le_bytes());
    header[8..12].copy_from_slice(&height.to_le_bytes());
    header[12..14].copy_from_slice(&1u16.to_le_bytes());
    header[14..16].copy_from_slice(&bpp.to_le_bytes());
    header[20..24].copy_from_slice(&(pixels.len() as u32).to_le_bytes());
    header[56..60].copy_from_slice(&0x4D42_4544u32.to_le_bytes());
    header[112..116].copy_from_slice(&(profile_offset as u32).to_le_bytes());
    header[116..120].copy_from_slice(&(profile.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(pixels);
    out.extend_from_slice(&profile);
    out
}

pub(crate) fn tiff_file() -> Vec<u8> {
    encode_with(Format::Tiff, &sample(64, 48), None, Some(icc()))
}

pub(crate) fn qoi() -> Vec<u8> {
    encode_with(Format::Qoi, &sample(64, 48), None, None)
}
