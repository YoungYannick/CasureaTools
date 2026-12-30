use crate::tools::Issue;
use image::{
    AnimationDecoder, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError,
    ImageFormat, ImageReader, Limits, Rgb, RgbImage, RgbaImage,
    codecs::{
        bmp::BmpEncoder,
        gif::{GifDecoder, GifEncoder},
        ico::{IcoEncoder, IcoFrame},
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngDecoder, PngEncoder},
        qoi::QoiEncoder,
        tga::TgaEncoder,
        tiff::TiffEncoder,
        webp::{WebPDecoder, WebPEncoder},
    },
    imageops::{self, FilterType},
    metadata::Orientation,
};
use std::{
    collections::BTreeSet,
    io::{self, Cursor, Read, Seek, SeekFrom, Write},
    num::NonZeroU64,
};

pub const FILE_LIMIT: usize = 64 * 1024 * 1024;
pub const EDGE_LIMIT: u32 = 8192;
pub const PIXEL_LIMIT: u64 = 16 * 1024 * 1024;
pub const ALLOCATION_LIMIT: u64 = 128 * 1024 * 1024;
const METADATA_LIMIT: usize = 4 * 1024 * 1024;
const ICO_LAYER_LIMIT: usize = 256;

// 格式编号与界面选项和已保存偏好的顺序保持一致
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg = 0,
    Png = 1,
    WebP = 2,
    Bmp = 3,
    Ico = 4,
    Gif = 5,
    Tiff = 6,
    Tga = 7,
    Qoi = 8,
}

impl Format {
    pub const ALL: [Self; 9] = [
        Self::Jpeg,
        Self::Png,
        Self::WebP,
        Self::Bmp,
        Self::Ico,
        Self::Gif,
        Self::Tiff,
        Self::Tga,
        Self::Qoi,
    ];

    pub fn index(self) -> i32 {
        self as i32
    }

    pub fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Gif => "GIF",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
            Self::Qoi => "QOI",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Gif => "gif",
            Self::Tiff => "tiff",
            Self::Tga => "tga",
            Self::Qoi => "qoi",
        }
    }

    pub fn supports_metadata(self) -> bool {
        matches!(self, Self::Jpeg | Self::Png | Self::WebP | Self::Tiff)
    }

    fn image_format(self) -> ImageFormat {
        match self {
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Png => ImageFormat::Png,
            Self::WebP => ImageFormat::WebP,
            Self::Bmp => ImageFormat::Bmp,
            Self::Ico => ImageFormat::Ico,
            Self::Gif => ImageFormat::Gif,
            Self::Tiff => ImageFormat::Tiff,
            Self::Tga => ImageFormat::Tga,
            Self::Qoi => ImageFormat::Qoi,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Metadata {
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
}

pub struct Decoded {
    pub format: Format,
    pub layers: Vec<RgbaImage>,
    pub metadata: Metadata,
}

impl Decoded {
    pub fn best_layer(&self) -> &RgbaImage {
        self.layers
            .iter()
            .max_by_key(|layer| u64::from(layer.width()) * u64::from(layer.height()))
            .expect("decoded image must contain at least one layer")
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub format: Format,
    pub quality: u8,
    pub compression: u8,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub keep_ratio: bool,
    pub background: [u8; 3],
    pub ico_sizes: Vec<u32>,
    pub keep_metadata: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            format: Format::Png,
            quality: 85,
            compression: 1,
            width: None,
            height: None,
            keep_ratio: true,
            background: [255; 3],
            ico_sizes: vec![16, 24, 32, 48, 64, 128, 256],
            keep_metadata: false,
        }
    }
}

fn limit() -> Issue {
    Issue::new("image.limits")
        .with("edge", EDGE_LIMIT)
        .with("pixels", PIXEL_LIMIT)
        .with("memory", ALLOCATION_LIMIT / 1024 / 1024)
}

fn error(err: ImageError) -> Issue {
    match err {
        ImageError::Limits(_) => limit(),
        ImageError::Unsupported(_) => Issue::new("image.unsupported"),
        _ => Issue::new("image.corrupt"),
    }
}

fn check_size(width: u32, height: u32) -> Result<(), Issue> {
    if width == 0 || height == 0 {
        return Err(Issue::new("image.corrupt"));
    }
    if width.max(height) > EDGE_LIMIT || u64::from(width) * u64::from(height) > PIXEL_LIMIT {
        return Err(limit());
    }
    Ok(())
}

fn corrupt() -> Issue {
    Issue::new("image.corrupt")
}

fn read_field<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], Issue> {
    bytes
        .get(offset..)
        .and_then(|tail| tail.first_chunk())
        .copied()
        .ok_or_else(corrupt)
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(ALLOCATION_LIMIT);
    limits.max_image_width = Some(EDGE_LIMIT);
    limits.max_image_height = Some(EDGE_LIMIT);
    limits
}

fn metadata(decoder: &mut dyn ImageDecoder) -> Result<Metadata, Issue> {
    let result = Metadata {
        icc: decoder.icc_profile().map_err(error)?,
        exif: decoder.exif_metadata().map_err(error)?,
    };
    if result.icc.as_ref().map_or(0, Vec::len) + result.exif.as_ref().map_or(0, Vec::len)
        > METADATA_LIMIT
    {
        return Err(limit());
    }
    Ok(result)
}

fn png_metadata_preflight(bytes: &[u8]) -> Result<(), Issue> {
    if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") {
        return Err(corrupt());
    }
    let mut offset = 8usize;
    let mut metadata_bytes = 0usize;
    let mut buffer = [0; 8192];
    while offset < bytes.len() {
        let header_end = offset.checked_add(8).ok_or_else(corrupt)?;
        let header = bytes.get(offset..header_end).ok_or_else(corrupt)?;
        let length = u32::from_be_bytes(read_field(header, 0)?) as usize;
        let payload_end = header_end.checked_add(length).ok_or_else(corrupt)?;
        let end = payload_end.checked_add(4).ok_or_else(corrupt)?;
        let payload = bytes.get(header_end..payload_end).ok_or_else(corrupt)?;
        bytes.get(payload_end..end).ok_or_else(corrupt)?;
        match &header[4..] {
            b"iCCP" => {
                let name_end = payload
                    .iter()
                    .position(|byte| *byte == 0)
                    .ok_or_else(corrupt)?;
                if !(1..=79).contains(&name_end) || payload.get(name_end + 1) != Some(&0) {
                    return Err(corrupt());
                }
                // 流式预检避免 PNG 库在读取元数据时先展开超限 ICC
                let mut profile = flate2::read::ZlibDecoder::new(&payload[name_end + 2..]);
                loop {
                    let read = profile.read(&mut buffer).map_err(|_| corrupt())?;
                    if read == 0 {
                        break;
                    }
                    metadata_bytes = metadata_bytes.checked_add(read).ok_or_else(limit)?;
                    if metadata_bytes > METADATA_LIMIT {
                        return Err(limit());
                    }
                }
            }
            b"eXIf" => {
                metadata_bytes = metadata_bytes.checked_add(length).ok_or_else(limit)?;
                if metadata_bytes > METADATA_LIMIT {
                    return Err(limit());
                }
            }
            b"IEND" => {
                if length != 0 || end != bytes.len() {
                    return Err(corrupt());
                }
                return Ok(());
            }
            _ => {}
        }
        offset = end;
    }
    Err(corrupt())
}

fn gif_single_frame(bytes: &[u8]) -> Result<(), Issue> {
    let issue = |err| match err {
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => limit(),
        _ => Issue::new("image.corrupt"),
    };
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let allocation = NonZeroU64::new(ALLOCATION_LIMIT).ok_or_else(limit)?;
    options.set_memory_limit(gif::MemoryLimit::Bytes(allocation));
    let mut decoder = options.read_info(Cursor::new(bytes)).map_err(issue)?;
    check_size(u32::from(decoder.width()), u32::from(decoder.height()))?;
    if decoder.next_frame_info().map_err(issue)?.is_none() {
        return Err(Issue::new("image.corrupt"));
    }
    if decoder.next_frame_info().map_err(issue)?.is_some() {
        return Err(Issue::new("image.animated"));
    }
    Ok(())
}

fn tiff_single_page(bytes: &[u8]) -> Result<(), Issue> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        Some(b"II+\0" | b"MM\0+") => return Err(Issue::new("image.unsupported")),
        _ => return Err(corrupt()),
    };
    let word = if little {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    let dword = if little {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    };
    let offset = dword(read_field(bytes, 4)?) as usize;
    let count = word(read_field(bytes, offset)?) as usize;
    let next = offset.checked_add(2 + 12 * count).ok_or_else(corrupt)?;
    if dword(read_field(bytes, next)?) != 0 {
        return Err(Issue::new("image.multiframe"));
    }
    Ok(())
}

fn webp_metadata_preflight(bytes: &[u8]) -> Result<(), Issue> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(corrupt());
    }
    let riff_size = u32::from_le_bytes(read_field(bytes, 4)?) as usize;
    let riff_end = 8usize.checked_add(riff_size).ok_or_else(corrupt)?;
    if riff_end != bytes.len() {
        return Err(corrupt());
    }
    let mut metadata_size = 0usize;
    let mut position = 12usize;
    while position < riff_end {
        let header_end = position.checked_add(8).ok_or_else(corrupt)?;
        let header = bytes.get(position..header_end).ok_or_else(corrupt)?;
        let chunk_size = u32::from_le_bytes(read_field(header, 4)?) as usize;
        let chunk_end = header_end.checked_add(chunk_size).ok_or_else(corrupt)?;
        let padded_end = chunk_end.checked_add(chunk_size & 1).ok_or_else(corrupt)?;
        if padded_end > riff_end {
            return Err(corrupt());
        }
        if &header[..4] == b"ICCP" || &header[..4] == b"EXIF" {
            metadata_size = metadata_size.checked_add(chunk_size).ok_or_else(limit)?;
            if metadata_size > METADATA_LIMIT {
                return Err(limit());
            }
        }
        position = padded_end;
    }
    Ok(())
}

fn tiff_metadata(bytes: &[u8]) -> Result<Metadata, Issue> {
    use tiff::tags::{Tag, Type};

    let issue = |err| match err {
        tiff::TiffError::LimitsExceeded => limit(),
        tiff::TiffError::UnsupportedError(_) => Issue::new("image.unsupported"),
        _ => Issue::new("image.corrupt"),
    };
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = ALLOCATION_LIMIT as usize;
    limits.intermediate_buffer_size = METADATA_LIMIT;
    limits.ifd_value_size = METADATA_LIMIT;
    let mut decoder = tiff::decoder::Decoder::new(Cursor::new(bytes))
        .map_err(issue)?
        .with_limits(limits);
    let mut directory = decoder.image_ifd();
    let Some(entry) = directory.directory().get(Tag::IccProfile) else {
        return Ok(Metadata::default());
    };
    if !matches!(entry.field_type(), Type::BYTE | Type::UNDEFINED) {
        return Err(Issue::new("image.corrupt"));
    }
    let length = usize::try_from(entry.count()).map_err(|_| limit())?;
    if length > METADATA_LIMIT {
        return Err(limit());
    }
    if length > bytes.len() {
        return Err(Issue::new("image.corrupt"));
    }
    if length == 0 {
        return Ok(Metadata::default());
    }
    // 使用有界原始字节 API，避免 image 将 ICC 读取错误吞成无元数据
    let mut icc = vec![0; length];
    if directory
        .find_tag_bytes(Tag::IccProfile, &mut icc, 0)
        .map_err(issue)?
        != Some(length)
    {
        return Err(Issue::new("image.corrupt"));
    }
    Ok(Metadata {
        icc: Some(icc),
        exif: None,
    })
}

fn decode_static(bytes: &[u8], format: Format) -> Result<(RgbaImage, Metadata), Issue> {
    let input = Cursor::new(bytes);
    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        Format::Png => {
            png_metadata_preflight(bytes)?;
            let png = PngDecoder::with_limits(input, limits()).map_err(error)?;
            if png.is_apng().map_err(error)? {
                return Err(Issue::new("image.animated"));
            }
            Box::new(png)
        }
        Format::WebP => {
            webp_metadata_preflight(bytes)?;
            let webp = WebPDecoder::new(input).map_err(error)?;
            if webp.has_animation() {
                return Err(Issue::new("image.animated"));
            }
            Box::new(webp)
        }
        Format::Gif => {
            gif_single_frame(bytes)?;
            let mut gif = GifDecoder::new(input).map_err(error)?;
            check_size(gif.dimensions().0, gif.dimensions().1)?;
            gif.set_limits(limits()).map_err(error)?;
            let metadata = metadata(&mut gif)?;
            let mut frames = gif.into_frames();
            let first = frames
                .next()
                .ok_or_else(|| Issue::new("image.corrupt"))?
                .map_err(error)?;
            return Ok((first.into_buffer(), metadata));
        }
        _ => {
            if format == Format::Tiff {
                tiff_single_page(bytes)?;
            }
            let mut reader = ImageReader::with_format(input, format.image_format());
            reader.limits(limits());
            Box::new(reader.into_decoder().map_err(error)?)
        }
    };
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    if decoder
        .total_bytes()
        .saturating_add(u64::from(width) * u64::from(height) * 4)
        > ALLOCATION_LIMIT
    {
        return Err(limit());
    }
    let mut limits = limits();
    limits.reserve(decoder.total_bytes()).map_err(error)?;
    decoder.set_limits(limits).map_err(error)?;
    let mut metadata = if format == Format::Tiff {
        tiff_metadata(bytes)?
    } else {
        metadata(decoder.as_mut())?
    };
    let orientation = match metadata
        .exif
        .as_mut()
        .and_then(|exif| Orientation::remove_from_exif_chunk(exif))
    {
        Some(orientation) => orientation,
        None => decoder.orientation().map_err(error)?,
    };
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(error)?;
    decoded.apply_orientation(orientation);
    Ok((decoded.into_rgba8(), metadata))
}

pub(super) fn ico_entries(bytes: &[u8]) -> Result<&[[u8; 16]], Issue> {
    if bytes.get(..4) != Some(&[0, 0, 1, 0]) {
        return Err(corrupt());
    }
    let count = u16::from_le_bytes(read_field(bytes, 4)?) as usize;
    if count == 0 {
        return Err(corrupt());
    }
    if count > ICO_LAYER_LIMIT {
        return Err(limit());
    }
    let directory_end = 6 + count * 16;
    let entries = bytes
        .get(6..directory_end)
        .ok_or_else(corrupt)?
        .as_chunks::<16>()
        .0;
    let mut expanded = directory_end;
    for entry in entries {
        let size = u32::from_le_bytes(read_field(entry, 8)?) as usize;
        let offset = u32::from_le_bytes(read_field(entry, 12)?) as usize;
        if offset < directory_end
            || size == 0
            || offset.checked_add(size).is_none_or(|end| end > bytes.len())
        {
            return Err(corrupt());
        }
        expanded = expanded.checked_add(size).ok_or_else(limit)?;
        if expanded > FILE_LIMIT {
            return Err(limit());
        }
    }
    Ok(entries)
}

fn ico_layers(bytes: &[u8]) -> Result<Vec<RgbaImage>, Issue> {
    let entries = ico_entries(bytes)?;
    let count = entries.len();
    let mut layers = Vec::with_capacity(count);
    let mut total_pixels = 0;
    for entry in entries {
        let width = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        let height = if entry[1] == 0 {
            256
        } else {
            u32::from(entry[1])
        };
        total_pixels += u64::from(width) * u64::from(height);
        if total_pixels > PIXEL_LIMIT {
            return Err(limit());
        }
        let size = u32::from_le_bytes(read_field(entry, 8)?) as usize;
        let offset = u32::from_le_bytes(read_field(entry, 12)?) as usize;
        let payload = &bytes[offset..offset + size];
        // 只重建单项目录，PNG 与 BMP 像素仍交给 image 的 ICO 解码器验证
        let mut isolated = Vec::with_capacity(22 + size);
        isolated.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
        isolated.extend_from_slice(entry);
        isolated[18..22].copy_from_slice(&22u32.to_le_bytes());
        isolated.extend_from_slice(payload);
        if image::guess_format(payload).ok() == Some(ImageFormat::Png) {
            png_metadata_preflight(payload)?;
            let png = PngDecoder::with_limits(Cursor::new(payload), limits()).map_err(error)?;
            if png.is_apng().map_err(error)? {
                return Err(Issue::new("image.animated"));
            }
        }
        let (pixels, _) = decode_static(&isolated, Format::Ico)?;
        if pixels.dimensions() != (width, height) {
            return Err(corrupt());
        }
        layers.push(pixels);
    }
    Ok(layers)
}

pub fn decode(bytes: &[u8]) -> Result<Decoded, Issue> {
    if bytes.len() > FILE_LIMIT {
        return Err(Issue::new("image.large").with("max", FILE_LIMIT / 1024 / 1024));
    }
    let guessed = image::guess_format(bytes).ok().or_else(|| {
        // TGA 没有固定文件头，限制候选字段后再交给原生解码器完整校验
        let header = bytes.get(..18)?;
        (matches!(header[2], 1 | 2 | 3 | 9 | 10 | 11)
            && header[1] <= 1
            && matches!(header[16], 8 | 16 | 24 | 32))
        .then_some(ImageFormat::Tga)
    });
    let format = Format::ALL
        .into_iter()
        .find(|format| Some(format.image_format()) == guessed)
        .ok_or_else(|| Issue::new("image.unsupported"))?;
    if format == Format::Ico {
        return Ok(Decoded {
            format,
            layers: ico_layers(bytes)?,
            metadata: Metadata::default(),
        });
    }
    let (pixels, metadata) = decode_static(bytes, format)?;
    Ok(Decoded {
        format,
        layers: vec![pixels],
        metadata,
    })
}

fn fit(width: u32, height: u32, target_width: u32, target_height: u32) -> (u32, u32) {
    if u64::from(target_width) * u64::from(height) <= u64::from(target_height) * u64::from(width) {
        (
            target_width,
            ((u64::from(height) * u64::from(target_width) / u64::from(width)) as u32).max(1),
        )
    } else {
        (
            ((u64::from(width) * u64::from(target_height) / u64::from(height)) as u32).max(1),
            target_height,
        )
    }
}

fn resized(source: &RgbaImage, options: &Options) -> Result<RgbaImage, Issue> {
    let (width, height) = source.dimensions();
    check_size(width, height)?;
    if options.width == Some(0) || options.height == Some(0) {
        return Err(Issue::new("image.resize_invalid"));
    }
    let (target_width, target_height) = if options.keep_ratio {
        match (options.width, options.height) {
            (Some(w), Some(h)) => fit(width, height, w, h),
            (Some(w), None) => (
                w,
                ((u64::from(height) * u64::from(w) / u64::from(width)) as u32).max(1),
            ),
            (None, Some(h)) => (
                ((u64::from(width) * u64::from(h) / u64::from(height)) as u32).max(1),
                h,
            ),
            _ => (width, height),
        }
    } else {
        (
            options.width.unwrap_or(width),
            options.height.unwrap_or(height),
        )
    };
    check_size(target_width, target_height)?;
    Ok(if (width, height) == (target_width, target_height) {
        source.clone()
    } else {
        imageops::resize(source, target_width, target_height, FilterType::Lanczos3)
    })
}

pub fn composite(source: &RgbaImage, background: [u8; 3]) -> RgbImage {
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let pixel = source.get_pixel(x, y).0;
        let alpha = u32::from(pixel[3]);
        Rgb(std::array::from_fn(|i| {
            ((u32::from(pixel[i]) * alpha + u32::from(background[i]) * (255 - alpha) + 127) / 255)
                as u8
        }))
    })
}

fn preserve(
    encoder: &mut impl ImageEncoder,
    metadata: &Metadata,
    options: &Options,
) -> Result<(), Issue> {
    if options.keep_metadata {
        let issue =
            || Issue::new("image.metadata_unsupported").with("format", options.format.label());
        if let Some(icc) = metadata.icc.as_ref().filter(|value| !value.is_empty()) {
            encoder.set_icc_profile(icc.clone()).map_err(|_| issue())?;
        }
        if let Some(exif) = metadata.exif.as_ref().filter(|value| !value.is_empty()) {
            encoder
                .set_exif_metadata(exif.clone())
                .map_err(|_| issue())?;
        }
    }
    Ok(())
}

struct Output(Cursor<Vec<u8>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.position().saturating_add(bytes.len() as u64) > FILE_LIMIT as u64 {
            return Err(io::Error::other("image.output_limit"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Seek for Output {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let old = self.0.position();
        let new = self.0.seek(position)?;
        if new > FILE_LIMIT as u64 {
            self.0.set_position(old);
            Err(io::Error::other("image.output_limit"))
        } else {
            Ok(new)
        }
    }
}

pub fn encode(
    source: &RgbaImage,
    options: &Options,
    metadata: &Metadata,
) -> Result<Vec<u8>, Issue> {
    if !(1..=100).contains(&options.quality) || options.compression > 2 {
        return Err(Issue::new("image.parameters"));
    }
    if options.keep_metadata
        && metadata.icc.as_ref().map_or(0, Vec::len) + metadata.exif.as_ref().map_or(0, Vec::len)
            > METADATA_LIMIT
    {
        return Err(limit());
    }
    if options.keep_metadata
        && !options.format.supports_metadata()
        && (metadata.icc.as_ref().is_some_and(|v| !v.is_empty())
            || metadata.exif.as_ref().is_some_and(|v| !v.is_empty()))
    {
        return Err(Issue::new("image.metadata_unsupported").with("format", options.format.label()));
    }
    let pixels = resized(source, options)?;
    let (width, height) = pixels.dimensions();
    let color = ExtendedColorType::Rgba8;
    let mut output = Output(Cursor::new(Vec::new()));
    let encoded = match options.format {
        Format::Jpeg => {
            let rgb = composite(&pixels, options.background);
            let mut encoder = JpegEncoder::new_with_quality(&mut output, options.quality);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)
        }
        Format::Png => {
            let mut encoder = PngEncoder::new_with_quality(
                &mut output,
                match options.compression {
                    0 => CompressionType::Fast,
                    2 => CompressionType::Best,
                    _ => CompressionType::Default,
                },
                PngFilter::Adaptive,
            );
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::WebP => {
            let mut encoder = WebPEncoder::new_lossless(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::Bmp => {
            let mut encoder = BmpEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::Ico => {
            let sizes: BTreeSet<_> = options.ico_sizes.iter().copied().collect();
            if sizes.is_empty() || sizes.iter().any(|size| !(1..=256).contains(size)) {
                return Err(Issue::new("image.ico_sizes_invalid"));
            }
            let mut frames = Vec::with_capacity(sizes.len());
            // 各规格独立从输入图缩放，避免连续缩放累积失真
            for size in sizes {
                let (w, h) = fit(pixels.width(), pixels.height(), size, size);
                let scaled = imageops::resize(&pixels, w, h, FilterType::Lanczos3);
                let mut square = RgbaImage::new(size, size);
                imageops::overlay(
                    &mut square,
                    &scaled,
                    i64::from((size - w) / 2),
                    i64::from((size - h) / 2),
                );
                frames.push(IcoFrame::as_png(square.as_raw(), size, size, color).map_err(error)?);
            }
            let mut encoder = IcoEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.encode_images(&frames)
        }
        Format::Gif => {
            let mut encoder = GifEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::Tiff => {
            let mut encoder = TiffEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::Tga => {
            let mut encoder = TgaEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
        Format::Qoi => {
            let mut encoder = QoiEncoder::new(&mut output);
            preserve(&mut encoder, metadata, options)?;
            encoder.write_image(pixels.as_raw(), width, height, color)
        }
    };
    encoded.map_err(|_| Issue::new("image.encode"))?;
    Ok(output.0.into_inner())
}

pub fn self_check() -> Result<(), Issue> {
    let source = RgbaImage::from_pixel(13, 7, image::Rgba([54, 112, 169, 255]));
    for format in Format::ALL {
        let options = Options {
            format,
            ico_sizes: vec![16, 32, 256],
            ..Options::default()
        };
        let encoded = encode(&source, &options, &Metadata::default())?;
        let decoded = decode(&encoded)?;
        if decoded.format != format || Format::from_index(format.index()) != Some(format) {
            return Err(Issue::new("image.encode"));
        }
        let expected = if format == Format::Ico {
            (256, 256)
        } else {
            source.dimensions()
        };
        if decoded.best_layer().dimensions() != expected
            || (format == Format::Ico && decoded.layers.len() != 3)
        {
            return Err(Issue::new("image.encode"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "codec_tests.rs"]
mod tests;
