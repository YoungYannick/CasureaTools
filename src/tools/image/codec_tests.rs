use super::*;
use image::{Frame, Rgba};

fn sample() -> RgbaImage {
    RgbaImage::from_fn(13, 7, |x, y| {
        Rgba([x as u8 * 7, y as u8 * 13, 180, if x < 3 { 0 } else { 128 }])
    })
}

fn round_trip(source: &RgbaImage, options: &Options) -> Decoded {
    let bytes = encode(source, options, &Metadata::default()).unwrap();
    decode(&bytes).unwrap()
}

#[test]
fn saved_format_indices_keep_their_original_meaning() {
    let labels = [
        "JPEG", "PNG", "WebP", "BMP", "ICO", "GIF", "TIFF", "TGA", "QOI",
    ];
    for (index, label) in labels.into_iter().enumerate() {
        let format = Format::from_index(index as i32).unwrap();
        assert_eq!(format.label(), label);
        assert_eq!(format.index(), index as i32);
    }
    assert_eq!(Format::from_index(-1), None);
    assert_eq!(Format::from_index(9), None);
}

#[test]
fn reads_writes_and_reopens_every_registered_format() {
    self_check().unwrap();
    let source = sample();
    for format in [
        Format::Png,
        Format::WebP,
        Format::Bmp,
        Format::Tiff,
        Format::Tga,
        Format::Qoi,
    ] {
        let options = Options {
            format,
            ..Options::default()
        };
        let decoded = round_trip(&source, &options);
        assert_eq!(decoded.format, format);
        assert_eq!(decoded.best_layer(), &source, "{}", format.label());
    }
}

#[test]
fn ico_keeps_independent_layers_and_centers_transparent_padding() {
    let source = RgbaImage::from_pixel(7, 3, Rgba([180, 20, 50, 255]));
    let mut options = Options {
        format: Format::Ico,
        ico_sizes: vec![16, 32, 16, 256, 17],
        ..Options::default()
    };
    let decoded = round_trip(&source, &options);
    assert_eq!(decoded.layers.len(), 4);
    assert_eq!(
        decoded
            .layers
            .iter()
            .map(RgbaImage::dimensions)
            .collect::<Vec<_>>(),
        [(16, 16), (17, 17), (32, 32), (256, 256)]
    );
    for layer in &decoded.layers {
        let visible: Vec<_> = (0..layer.height())
            .filter(|y| layer[(layer.width() / 2, *y)][3] != 0)
            .collect();
        let top = visible[0];
        let bottom = layer.height() - visible.last().unwrap() - 1;
        assert!(top.abs_diff(bottom) <= 1);
        assert!(top > 0);
        assert_eq!(round_trip(layer, &Options::default()).best_layer(), layer);
    }
    for sizes in [vec![], vec![0], vec![257]] {
        options.ico_sizes = sizes;
        assert_eq!(
            encode(&source, &options, &Metadata::default())
                .unwrap_err()
                .key,
            "image.ico_sizes_invalid"
        );
    }
    options.ico_sizes = vec![24];
    assert_eq!(round_trip(&source, &options).layers.len(), 1);
}

#[test]
fn alpha_is_composited_and_resize_respects_the_selected_mode() {
    let source = RgbaImage::from_pixel(4, 2, Rgba([200, 0, 0, 128]));
    assert_eq!(composite(&source, [255; 3])[(0, 0)].0, [227, 127, 127]);
    let mut options = Options {
        width: Some(12),
        height: Some(12),
        ..Options::default()
    };
    let dimensions = |options: &Options| round_trip(&source, options).best_layer().dimensions();
    assert_eq!(dimensions(&options), (12, 6));
    options.keep_ratio = false;
    assert_eq!(dimensions(&options), (12, 12));
    for (width, expected) in [
        (0, "image.resize_invalid"),
        (EDGE_LIMIT + 1, "image.limits"),
    ] {
        options.width = Some(width);
        let error = encode(&source, &options, &Metadata::default()).unwrap_err();
        assert_eq!(error.key, expected);
    }
    options = Options {
        format: Format::Jpeg,
        quality: 100,
        background: [255; 3],
        ..Options::default()
    };
    let decoded = round_trip(&source, &options);
    let pixel = decoded.best_layer()[(0, 0)];
    assert_eq!(pixel[3], 255);
    for (value, expected) in pixel.0[..3].iter().zip([227u8, 127, 127]) {
        assert!(value.abs_diff(expected) <= 3);
    }
}

#[test]
fn rejects_animation_corruption_and_excessive_dimensions() {
    let source = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
    let mut animated = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut animated);
        encoder.encode_frame(Frame::new(source.clone())).unwrap();
        encoder.encode_frame(Frame::new(source)).unwrap();
    }
    assert_eq!(decode(&animated).err().unwrap().key, "image.animated");
    let mut animated_png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut animated_png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_animated(2, 0).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 255]).unwrap();
        writer.write_image_data(&[4, 5, 6, 255]).unwrap();
    }
    assert_eq!(decode(&animated_png).err().unwrap().key, "image.animated");
    assert_eq!(
        decode(b"unrecognized").err().unwrap().key,
        "image.unsupported"
    );
    let corrupted = [137, 80, 78, 71, 13, 10, 26, 10];
    assert_eq!(decode(&corrupted).err().unwrap().key, "image.corrupt");
    assert_eq!(check_size(0, 1).unwrap_err().key, "image.corrupt");
    for (width, height) in [(EDGE_LIMIT + 1, 1), (EDGE_LIMIT, EDGE_LIMIT)] {
        assert_eq!(check_size(width, height).unwrap_err().key, "image.limits");
    }
    let ico = [0, 0, 1, 0, 1, 0];
    assert_eq!(decode(&ico).err().unwrap().key, "image.corrupt");
}

#[test]
fn metadata_is_preserved_or_removed_and_unsupported_retention_is_explicit() {
    let source = sample();
    let mut icc = vec![0; 132];
    icc[..4].copy_from_slice(&132u32.to_be_bytes());
    icc[16..20].copy_from_slice(b"RGB ");
    icc[36..40].copy_from_slice(b"acsp");
    let metadata = Metadata {
        exif: Some(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()),
        icc: Some(icc),
    };
    for format in [Format::Jpeg, Format::Png, Format::WebP] {
        let mut options = Options {
            format,
            keep_metadata: true,
            ..Options::default()
        };
        let bytes = encode(&source, &options, &metadata).unwrap();
        let preserved = decode(&bytes).unwrap().metadata;
        assert_eq!(preserved.exif, metadata.exif);
        assert_eq!(preserved.icc, metadata.icc);
        options.keep_metadata = false;
        let stripped = encode(&source, &options, &metadata).unwrap();
        let stripped = decode(&stripped).unwrap().metadata;
        assert!(stripped.exif.is_none());
        assert!(stripped.icc.is_none());
    }
    for format in [
        Format::Bmp,
        Format::Ico,
        Format::Gif,
        Format::Tiff,
        Format::Tga,
        Format::Qoi,
    ] {
        let options = Options {
            format,
            keep_metadata: true,
            ..Options::default()
        };
        assert_eq!(
            encode(&source, &options, &metadata).err().unwrap().key,
            "image.metadata_unsupported"
        );
    }
    let options = Options {
        format: Format::Tiff,
        keep_metadata: true,
        ..Options::default()
    };
    let tiff_metadata = Metadata {
        icc: metadata.icc.clone(),
        exif: None,
    };
    let encoded = encode(&source, &options, &tiff_metadata).unwrap();
    assert_eq!(decode(&encoded).unwrap().metadata.icc, metadata.icc);
}

#[test]
fn tiff_icc_read_is_independent_of_pixel_budget_and_rejects_invalid_entries() {
    let source = RgbaImage::from_pixel(1, 1, Rgba([10, 20, 30, 128]));
    let metadata = Metadata {
        icc: Some(vec![7; 132]),
        exif: None,
    };
    let mut options = Options {
        format: Format::Tiff,
        keep_metadata: true,
        ..Options::default()
    };
    let bytes = encode(&source, &options, &metadata).unwrap();
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.metadata.icc, metadata.icc);
    assert_eq!(decoded.best_layer(), &source);
    options.keep_metadata = false;
    let stripped = encode(&source, &options, &metadata).unwrap();
    assert!(decode(&stripped).unwrap().metadata.icc.is_none());
    let directory = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(bytes[directory..directory + 2].try_into().unwrap()) as usize;
    let entry = (directory + 2..directory + 2 + count * 12)
        .step_by(12)
        .find(|offset| u16::from_le_bytes(bytes[*offset..*offset + 2].try_into().unwrap()) == 34675)
        .unwrap();
    let mut oversized = bytes.clone();
    oversized[entry + 4..entry + 8].copy_from_slice(&((METADATA_LIMIT + 1) as u32).to_le_bytes());
    assert_eq!(decode(&oversized).err().unwrap().key, "image.limits");
    let mut invalid_type = bytes.clone();
    invalid_type[entry + 2..entry + 4].copy_from_slice(&3u16.to_le_bytes());
    assert_eq!(decode(&invalid_type).err().unwrap().key, "image.corrupt");
    let mut invalid_offset = bytes;
    let end = invalid_offset.len() as u32;
    invalid_offset[entry + 8..entry + 12].copy_from_slice(&end.to_le_bytes());
    assert_eq!(decode(&invalid_offset).err().unwrap().key, "image.corrupt");
    options.keep_metadata = true;
    let oversized = Metadata {
        icc: Some(vec![0; METADATA_LIMIT + 1]),
        exif: None,
    };
    assert_eq!(
        encode(&source, &options, &oversized).err().unwrap().key,
        "image.limits"
    );
}

#[test]
fn tiff_directory_fields_require_complete_values_in_both_byte_orders() {
    for header in [b"II*\0\x08\0\0\0\x01\0", b"MM\0*\0\0\0\x08\0\x01"] {
        let mut bytes = header.to_vec();
        // 一个 12 字节目录项，末尾为 4 字节的下一页偏移
        bytes.extend_from_slice(&[0; 16]);
        assert!(tiff_single_page(&bytes).is_ok());
        for end in 4..bytes.len() {
            let issue = tiff_single_page(&bytes[..end]).unwrap_err();
            assert_eq!(issue.key, "image.corrupt", "{header:?} {end}");
        }
        bytes[4..8].fill(0xff);
        assert_eq!(tiff_single_page(&bytes).unwrap_err().key, "image.corrupt");
    }
}

#[test]
fn rejects_multipage_tiff_instead_of_flattening_to_the_first_page() {
    let source = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
    let options = Options {
        format: Format::Tiff,
        ..Options::default()
    };
    let mut bytes = encode(&source, &options, &Metadata::default()).unwrap();
    assert_eq!(&bytes[..4], b"II*\0");
    let directory = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let entries = u16::from_le_bytes(bytes[directory..directory + 2].try_into().unwrap()) as usize;
    let next = directory + 2 + 12 * entries;
    bytes[next..next + 4].copy_from_slice(&(directory as u32).to_le_bytes());
    assert_eq!(decode(&bytes).err().unwrap().key, "image.multiframe");
}

#[test]
fn exif_orientation_is_applied_once_even_when_metadata_is_retained() {
    let source = RgbaImage::from_fn(3, 2, |x, y| Rgba([x as u8 * 40, y as u8 * 40, 180, 255]));
    let metadata = Metadata {
        exif: Some(vec![
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ]),
        icc: None,
    };
    let options = Options {
        keep_metadata: true,
        ..Options::default()
    };
    let encoded = encode(&source, &options, &metadata).unwrap();
    let normalized = decode(&encoded).unwrap();
    assert_eq!(normalized.best_layer().dimensions(), (2, 3));
    assert_eq!(
        Orientation::from_exif_chunk(normalized.metadata.exif.as_ref().unwrap()),
        Some(Orientation::NoTransforms),
    );
    for keep_metadata in [false, true] {
        let options = Options {
            keep_metadata,
            ..Options::default()
        };
        let encoded = encode(normalized.best_layer(), &options, &normalized.metadata).unwrap();
        assert_eq!(
            decode(&encoded).unwrap().best_layer(),
            normalized.best_layer()
        );
    }
}

fn webp_with_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(b"WEBP");
    for (kind, payload) in chunks {
        bytes.extend_from_slice(*kind);
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        if payload.len() & 1 != 0 {
            bytes.push(0);
        }
    }
    let riff_size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
    bytes
}

#[test]
fn webp_metadata_preflight_rejects_oversized_metadata() {
    let oversized = vec![0; METADATA_LIMIT + 1];
    let half = &oversized[..METADATA_LIMIT / 2 + 1];
    for chunks in [
        &[(b"ICCP", oversized.as_slice())][..],
        &[(b"ICCP", half), (b"EXIF", half)],
    ] {
        let webp = webp_with_chunks(chunks);
        assert_eq!(
            webp_metadata_preflight(&webp).unwrap_err().key,
            "image.limits"
        );
    }
}

#[test]
fn webp_metadata_preflight_rejects_invalid_riff_chunk_boundaries() {
    let mut oversized_chunk = webp_with_chunks(&[]);
    oversized_chunk[4..8].copy_from_slice(&12u32.to_le_bytes());
    oversized_chunk.extend_from_slice(b"VP8 ");
    oversized_chunk.extend_from_slice(&u32::MAX.to_le_bytes());

    let mut missing_padding = webp_with_chunks(&[(b"JUNK", &[1])]);
    missing_padding.pop();
    let riff_size = (missing_padding.len() - 8) as u32;
    missing_padding[4..8].copy_from_slice(&riff_size.to_le_bytes());

    let mut mismatched_riff = webp_with_chunks(&[]);
    mismatched_riff[4..8].copy_from_slice(&5u32.to_le_bytes());
    for (case, bytes) in [
        ("chunk size", oversized_chunk),
        ("padding", missing_padding),
        ("RIFF size", mismatched_riff),
    ] {
        let error = webp_metadata_preflight(&bytes).unwrap_err();
        assert_eq!(error.key, "image.corrupt", "{case}");
    }
}

#[test]
fn gif_preserves_transparency_and_detects_animation_before_decoding_second_frame() {
    let source = RgbaImage::from_fn(2, 1, |x, _| {
        if x == 0 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([20, 40, 60, 255])
        }
    });
    let options = Options {
        format: Format::Gif,
        ..Options::default()
    };
    assert_eq!(round_trip(&source, &options).best_layer(), &source);

    // 有效的单像素帧后接损坏的 LZW 帧，仍应按两个帧头识别动画
    let header = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff";
    let descriptor = b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02";
    let mut corrupt_static = header.to_vec();
    corrupt_static.extend_from_slice(descriptor);
    corrupt_static.extend_from_slice(&[0xff, 0xff, 0, 0x3b]);
    assert_eq!(decode(&corrupt_static).err().unwrap().key, "image.corrupt");

    let mut animated = header.to_vec();
    animated.extend_from_slice(descriptor);
    animated.extend_from_slice(&[0x44, 0x01, 0]);
    animated.extend_from_slice(descriptor);
    animated.extend_from_slice(&[0xff, 0xff, 0, 0x3b]);
    assert_eq!(decode(&animated).err().unwrap().key, "image.animated");
}

fn png_with_metadata(icc_size: usize, exif: &[u8]) -> Vec<u8> {
    let mut info = png::Info::with_size(1, 1);
    info.color_type = png::ColorType::Rgba;
    if icc_size != 0 {
        let mut profile = vec![0; icc_size];
        profile[..4].copy_from_slice(&(icc_size as u32).to_be_bytes());
        profile[16..20].copy_from_slice(b"RGB ");
        profile[36..40].copy_from_slice(b"acsp");
        info.icc_profile = Some(profile.into());
    }
    if !exif.is_empty() {
        info.exif_metadata = Some(exif.into());
    }
    let mut bytes = Vec::new();
    {
        let encoder = png::Encoder::with_info(&mut bytes, info).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[10, 20, 30, 255]).unwrap();
    }
    bytes
}

#[test]
fn png_metadata_limit_counts_decompressed_icc_and_exif_together() {
    let exif = b"II*\0\x08\0\0\0\0\0\0\0\0\0";
    let boundary = png_with_metadata(METADATA_LIMIT - exif.len(), exif);
    assert!(boundary.len() < METADATA_LIMIT / 100);
    let decoded = decode(&boundary).unwrap();
    assert_eq!(
        decoded.metadata.icc.as_ref().unwrap().len()
            + decoded.metadata.exif.as_ref().unwrap().len(),
        METADATA_LIMIT
    );
    let oversized = png_with_metadata(METADATA_LIMIT - exif.len() + 1, exif);
    assert!(oversized.len() < METADATA_LIMIT / 100);
    assert_eq!(decode(&oversized).err().unwrap().key, "image.limits");
}

#[test]
fn ico_counts_shared_payloads_before_decoding_or_rebuilding_layers() {
    let mut bytes = vec![0, 0, 1, 0, 0, 1];
    let offset = 6 + ICO_LAYER_LIMIT * 16;
    let size = FILE_LIMIT / ICO_LAYER_LIMIT;
    for _ in 0..ICO_LAYER_LIMIT {
        bytes.extend_from_slice(&[1, 1, 0, 0, 1, 0, 32, 0]);
        bytes.extend_from_slice(&(size as u32).to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
    }
    bytes.resize(offset + size, 0);
    assert_eq!(decode(&bytes).err().unwrap().key(), "image.limits");
}

#[test]
fn oversized_png_metadata_is_rejected_directly_and_inside_ico() {
    let png = png_with_metadata(METADATA_LIMIT + 1, &[]);
    assert!(png.len() < METADATA_LIMIT / 100);
    assert_eq!(decode(&png).err().unwrap().key, "image.limits");
    let mut ico = vec![0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    assert_eq!(decode(&ico).err().unwrap().key, "image.limits");
}

#[test]
fn png_metadata_preflight_rejects_invalid_chunk_boundaries_and_trailing_bytes() {
    let bytes = png_with_metadata(0, &[]);
    let mut oversized_chunk = bytes.clone();
    oversized_chunk[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    let mut truncated = bytes.clone();
    truncated.pop();
    let mut trailing = bytes;
    trailing.push(0);
    for (case, bytes) in [
        ("size", oversized_chunk),
        ("truncated", truncated),
        ("trailing", trailing),
    ] {
        let error = png_metadata_preflight(&bytes).unwrap_err();
        assert_eq!(error.key, "image.corrupt", "{case}");
    }
}
