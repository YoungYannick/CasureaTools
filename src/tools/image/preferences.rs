use super::codec;
use super::files;
use super::present::options;
use crate::services::config::{ImageSettings, ToolPreferences};
use crate::tools::model;
use crate::{AppWindow, ImageBatch, ImageOptions};
use image::RgbaImage;
use slint::ComponentHandle;
use std::path::Path;

fn from_settings(s: &ImageSettings) -> ImageOptions {
    ImageOptions {
        format: i32::from(s.format),
        quality: s.quality.to_string().into(),
        compression: i32::from(s.compression),
        resize: s.resize,
        width: if s.width == 0 {
            String::new()
        } else {
            s.width.to_string()
        }
        .into(),
        height: if s.height == 0 {
            String::new()
        } else {
            s.height.to_string()
        }
        .into(),
        keep_ratio: s.keep_ratio,
        background: i32::from(s.background),
        keep_metadata: s.keep_metadata,
        suffix: s.suffix.as_str().into(),
        same_directory: s.same_directory,
        ico16: s.ico_sizes.contains(&16),
        ico24: s.ico_sizes.contains(&24),
        ico32: s.ico_sizes.contains(&32),
        ico48: s.ico_sizes.contains(&48),
        ico64: s.ico_sizes.contains(&64),
        ico128: s.ico_sizes.contains(&128),
        ico256: s.ico_sizes.contains(&256),
        custom_sizes: s.custom_sizes.as_str().into(),
    }
}

pub fn sync_preferences(app: &AppWindow, p: &ToolPreferences) {
    app.global::<ImageBatch>().set_options(model(vec![
        from_settings(&p.image_compress),
        from_settings(&p.image_convert),
    ]));
    app.global::<ImageBatch>().invoke_settings();
}

pub fn update_preferences(app: &AppWindow, p: &mut ToolPreferences) {
    for (i, s) in [&mut p.image_compress, &mut p.image_convert]
        .into_iter()
        .enumerate()
    {
        let o = options(app, i);
        if let Ok(v) = o.quality.trim().parse::<u8>()
            && (1..=100).contains(&v)
        {
            s.quality = v;
        }
        if (0..=8).contains(&o.format) {
            s.format = o.format as u8;
        }
        if (0..=2).contains(&o.compression) {
            s.compression = o.compression as u8;
        }
        for (input, value) in [(&o.width, &mut s.width), (&o.height, &mut s.height)] {
            if input.trim().is_empty() {
                *value = 0;
            } else if let Ok(n) = input.trim().parse::<u32>()
                && (1..=8192).contains(&n)
            {
                *value = n;
            }
        }
        s.resize = o.resize;
        s.keep_ratio = o.keep_ratio;
        s.background = u8::from(o.background == 1);
        s.keep_metadata = o.keep_metadata;
        s.same_directory = o.same_directory;
        if files::valid_suffix(&o.suffix) {
            s.suffix = o.suffix.to_string();
        }
        s.ico_sizes = [
            (o.ico16, 16),
            (o.ico24, 24),
            (o.ico32, 32),
            (o.ico48, 48),
            (o.ico64, 64),
            (o.ico128, 128),
            (o.ico256, 256),
        ]
        .into_iter()
        .filter_map(|(b, n)| b.then_some(n))
        .collect();
        if o.custom_sizes.len() <= 1024
            && o.custom_sizes
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .filter(|v| !v.is_empty())
                .all(|v| v.parse::<u16>().is_ok_and(|n| (1..=256).contains(&n)))
        {
            s.custom_sizes = o.custom_sizes.to_string();
        }
    }
}

pub fn self_check(work: &Path) -> Result<(), Box<dyn std::error::Error>> {
    codec::self_check().map_err(|e| e.key)?;
    std::fs::create_dir_all(work)?;
    let dir = tempfile::tempdir_in(work)?;
    let source = RgbaImage::from_fn(48, 32, |x, y| {
        let alpha = if !(8..40).contains(&x) || !(8..24).contains(&y) {
            255
        } else {
            [0, 64, 128, 192][((x - 8) / 8) as usize]
        };
        image::Rgba([(x * 5) as u8, (y * 7) as u8, 128, alpha])
    });
    let mut icc = vec![0; 132];
    icc[..4].copy_from_slice(&132u32.to_be_bytes());
    icc[16..20].copy_from_slice(b"RGB ");
    icc[36..40].copy_from_slice(b"acsp");
    let metadata = codec::Metadata {
        icc: Some(icc),
        exif: Some(b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec()),
    };
    let reopen = |name: &str,
                  settings: &codec::Options,
                  metadata: &codec::Metadata|
     -> Result<codec::Decoded, Box<dyn std::error::Error>> {
        let format = settings.format;
        let bytes = codec::encode(&source, settings, metadata)
            .map_err(|e| format!("image.self_check.encode:{}:{}", format.label(), e.key))?;
        let path = dir.path().join(format!("{name}.{}", format.extension()));
        std::fs::write(&path, &bytes)?;
        let stored = std::fs::read(path)?;
        if stored != bytes {
            return Err(format!("image.self_check.write_bytes:{}", format.label()).into());
        }
        let decoded = codec::decode(&stored)
            .map_err(|e| format!("image.self_check.decode:{}:{}", format.label(), e.key))?;
        if decoded.format != format {
            return Err(format!("image.self_check.format:{}", format.label()).into());
        }
        Ok(decoded)
    };
    let mut formats = Vec::new();
    for format in codec::Format::ALL {
        let settings = codec::Options {
            format,
            quality: 100,
            ico_sizes: vec![16, 32, 256],
            ..Default::default()
        };
        let reopened = reopen("fixture", &settings, &metadata)?;
        if reopened.metadata.icc.is_some() || reopened.metadata.exif.is_some() {
            return Err(format!("image.self_check.strip_metadata:{}", format.label()).into());
        }
        if format == codec::Format::Ico {
            let dims: Vec<_> = reopened.layers.iter().map(|p| p.dimensions()).collect();
            if dims != [(16, 16), (32, 32), (256, 256)] {
                return Err("image.self_check.ico_layers".into());
            }
            for layer in &reopened.layers {
                let size = layer.width();
                let height = source.height() * size / source.width();
                let top = (size - height) / 2;
                let expected = image::imageops::resize(
                    &source,
                    size,
                    height,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut bounds = (size, size, 0, 0);
                let mut intermediate = false;
                for (x, y, pixel) in layer.enumerate_pixels() {
                    let alpha = if (top..top + height).contains(&y) {
                        expected[(x, y - top)][3]
                    } else {
                        0
                    };
                    if pixel[3] != alpha {
                        return Err(format!("image.self_check.ico_alpha:{size}").into());
                    }
                    intermediate |= (1..255).contains(&pixel[3]);
                    if pixel[3] > 0 {
                        bounds.0 = bounds.0.min(x);
                        bounds.1 = bounds.1.min(y);
                        bounds.2 = bounds.2.max(x);
                        bounds.3 = bounds.3.max(y);
                    }
                }
                if !intermediate
                    || bounds.0.abs_diff(size - bounds.2 - 1) > 1
                    || bounds.1.abs_diff(size - bounds.3 - 1) > 1
                    || bounds.1 == 0
                {
                    return Err(format!("image.self_check.ico_padding:{size}").into());
                }
            }
        } else {
            let layer = reopened.best_layer();
            if reopened.layers.len() != 1 || layer.dimensions() != source.dimensions() {
                return Err(format!("image.self_check.dimensions:{}", format.label()).into());
            }
            let alpha_passed = match format {
                codec::Format::Jpeg => {
                    layer.pixels().all(|p| p[3] == 255)
                        && layer[(12, 12)].0[..3]
                            .iter()
                            .all(|value| value.abs_diff(255) <= 5)
                }
                codec::Format::Gif => {
                    layer.pixels().all(|p| matches!(p[3], 0 | 255))
                        && layer[(12, 12)][3] == 0
                        && layer[(4, 4)][3] == 255
                }
                _ => source
                    .pixels()
                    .zip(layer.pixels())
                    .all(|(expected, actual)| expected[3] == actual[3]),
            };
            if !alpha_passed {
                return Err(format!("image.self_check.alpha:{}", format.label()).into());
            }
        }
        let retention = codec::Options {
            keep_metadata: true,
            ..settings.clone()
        };
        let metadata_scope = if format.supports_metadata() {
            let retained_metadata = codec::Metadata {
                icc: metadata.icc.clone(),
                exif: if format == codec::Format::Tiff {
                    None
                } else {
                    metadata.exif.clone()
                },
            };
            let retained = reopen("metadata", &retention, &retained_metadata)?;
            if retained.metadata.icc != retained_metadata.icc
                || retained.metadata.exif != retained_metadata.exif
            {
                return Err(format!("image.self_check.keep_metadata:{}", format.label()).into());
            }
            if format == codec::Format::Tiff {
                if codec::encode(&source, &retention, &metadata)
                    .err()
                    .is_none_or(|e| e.key != "image.metadata_unsupported")
                {
                    return Err("image.self_check.tiff_exif_rejected".into());
                }
                "ICC only"
            } else {
                "ICC / EXIF"
            }
        } else {
            if codec::encode(&source, &retention, &metadata)
                .err()
                .is_none_or(|e| e.key != "image.metadata_unsupported")
            {
                return Err(
                    format!("image.self_check.metadata_rejected:{}", format.label()).into(),
                );
            }
            "none"
        };
        formats.push(serde_json::json!({
            "format": format.label(),
            "read": true,
            "write": true,
            "reopen": true,
            "alpha": match format {
                codec::Format::Jpeg => "none; white background",
                codec::Format::Gif => "binary",
                _ => "8-bit",
            },
            "alpha_verified": true,
            "metadata": metadata_scope,
            "metadata_verified": true,
            "limitations": "static images; RGBA8 processing; unsupported metadata fails when retention is enabled",
            "parameters": match format {
                codec::Format::Jpeg => "quality 1-100; solid background",
                codec::Format::Png => "lossless; compression 0-2",
                codec::Format::WebP => "lossless",
                codec::Format::Ico => "PNG layers; 1-256 px",
                _ => "static",
            },
        }));
    }
    let report = serde_json::json!({"passed":true,"formats":formats,"ico_layers":true});
    crate::tools::save(
        &work.join("image-capabilities.json"),
        &serde_json::to_vec_pretty(&report)?,
    )
    .map_err(|e| e.key)?;
    Ok(())
}
