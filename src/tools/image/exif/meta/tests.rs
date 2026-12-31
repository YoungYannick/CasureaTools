use super::*;
use crate::tools::image::codec;
use crate::tools::image::exif::fixtures;

fn clean_lossless(bytes: &[u8], format: Format, method: Method) -> (Discovery, Discovery) {
    let decoded = codec::decode(bytes).unwrap();
    let before = discover(bytes, format).unwrap();
    let cleaned = clean(bytes, format, &decoded, &before).unwrap();
    assert_eq!(cleaned.method, method);
    assert!(!cleaned.lossy);
    assert_eq!(cleaned.removed, before.removed());
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, format).unwrap();
    assert!(!after.has_removable());
    (before, after)
}

fn field(discovery: &Discovery, label_key: &str) -> Option<String> {
    discovery
        .fields
        .iter()
        .find(|field| field.label_key == label_key)
        .map(|field| match &field.value {
            FieldValue::Text(text) => text.clone(),
            FieldValue::Orientation(value) => value.to_string(),
        })
}

#[test]
fn discovers_jpeg_metadata_and_strips_container_without_reencoding() {
    let (discovery, after) =
        clean_lossless(&fixtures::jpeg(1, true), Format::Jpeg, Method::Container);
    assert_eq!(
        discovery.removed(),
        [
            Category::Exif,
            Category::Xmp,
            Category::Iptc,
            Category::Icc,
            Category::Comment
        ]
    );
    assert_eq!(discovery.orientation, 1);
    for (key, expected) in [
        ("exif.make", "Casurea"),
        ("exif.model", "FixtureCam X1"),
        ("exif.lens_model", "Fixture 50mm F1.8"),
        ("exif.serial", "SN-0001"),
        ("exif.iso", "200"),
        ("exif.date_taken", "2026:01:02 03:04:05"),
        ("exif.gps", "31.2300° N, 121.4700° E"),
        ("exif.altitude", "120.0 m"),
        ("exif.comment", "fixture comment"),
    ] {
        assert_eq!(field(&discovery, key).as_deref(), Some(expected), "{key}");
    }
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_format" && info.value.starts_with("JPEG"))
    );

    assert!(field(&after, "exif.make").is_none());
}

#[test]
fn lists_unrecognized_jpeg_app_segments() {
    let bytes = fixtures::jpeg_with_other_apps();
    let discovery = discover(&bytes, Format::Jpeg).unwrap();
    let others = discovery
        .container
        .iter()
        .filter(|info| info.label_key == "exif.container_other_segments")
        .map(|info| info.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(others.len(), 2);
    assert!(others[0].starts_with("APP3 · CustomApp"), "{:?}", others);
    assert!(others[1].starts_with("APP4 · "), "{:?}", others);
    assert!(!discovery.has_removable());
}

#[test]
fn reencodes_oriented_jpeg_and_applies_visual_orientation() {
    let bytes = fixtures::jpeg(6, false);
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::Jpeg).unwrap();
    assert_eq!(discovery.orientation, 6);
    assert_eq!(field(&discovery, "exif.orientation").as_deref(), Some("6"));
    assert_eq!(decoded.best_layer().dimensions(), (48, 64));

    let cleaned = clean(&bytes, Format::Jpeg, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Reencoded);
    assert!(cleaned.lossy);
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer().dimensions(), (48, 64));
    let after = discover(&cleaned.bytes, Format::Jpeg).unwrap();
    assert!(!after.has_removable());
    assert_eq!(after.orientation, 1);
}

#[test]
fn discovers_png_chunks_and_strips_without_reencoding() {
    let (discovery, _) = clean_lossless(&fixtures::png_with_text(), Format::Png, Method::Container);
    assert_eq!(
        discovery.removed(),
        [
            Category::Exif,
            Category::Xmp,
            Category::Icc,
            Category::Text,
            Category::Time
        ]
    );
    for (key, expected) in [
        ("exif.artist", "Example Author"),
        ("exif.comment", "fixture comment"),
        ("exif.description", "Fixture description"),
    ] {
        assert_eq!(field(&discovery, key).as_deref(), Some(expected), "{key}");
    }
    let dates = discovery
        .fields
        .iter()
        .filter(|field| field.label_key == "exif.date_modified")
        .filter_map(|field| match &field.value {
            FieldValue::Text(text) => Some(text.as_str()),
            FieldValue::Orientation(_) => None,
        })
        .collect::<Vec<_>>();
    assert!(dates.contains(&"2026:01:02 03:04:05"), "{dates:?}");
    assert!(dates.contains(&"2026-01-02 03:04:05"), "{dates:?}");
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_format" && info.value == "PNG")
    );
}

#[test]
fn discovers_webp_chunks_and_strips_container() {
    let (discovery, _) = clean_lossless(&fixtures::webp(1), Format::WebP, Method::Container);
    assert_eq!(discovery.removed(), [Category::Exif, Category::Icc]);
    assert_eq!(field(&discovery, "exif.make").as_deref(), Some("Casurea"));
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_format" && info.value.starts_with("WebP"))
    );
}

#[test]
fn discovers_gif_extensions_and_strips_container() {
    let (discovery, _) = clean_lossless(&fixtures::gif(), Format::Gif, Method::Container);
    assert_eq!(discovery.removed(), [Category::Xmp, Category::Comment]);
    assert_eq!(
        field(&discovery, "exif.comment").as_deref(),
        Some("fixture gif comment")
    );
}

#[test]
fn verification_rejects_loss_of_a_secondary_icon_layer() {
    let bytes = fixtures::ico();
    let mut expected = codec::decode(&bytes).unwrap();
    expected.layers.insert(0, RgbaImage::new(1, 1));
    assert_eq!(
        verify(&bytes, &expected, true).unwrap_err().key(),
        "exif.verify_failed"
    );
}

#[test]
fn discovers_ico_png_layer_and_strips_container() {
    let (discovery, _) = clean_lossless(&fixtures::ico(), Format::Ico, Method::Container);
    assert_eq!(discovery.removed(), [Category::Exif]);
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_layers" && info.value == "1")
    );
}

#[test]
fn reencodes_tiff_bmp_and_tga_and_rejects_qoi() {
    for (bytes, format, category) in [
        (fixtures::tiff_file(), Format::Tiff, Category::Icc),
        (fixtures::bmp_with_icc(), Format::Bmp, Category::Icc),
        (fixtures::tga(), Format::Tga, Category::Text),
    ] {
        let (discovery, _) = clean_lossless(&bytes, format, Method::Reencoded);
        assert_eq!(discovery.removed(), [category], "{format:?}");
    }

    for (bytes, format) in [
        (fixtures::bmp(), Format::Bmp),
        (fixtures::qoi(), Format::Qoi),
    ] {
        let decoded = codec::decode(&bytes).unwrap();
        let discovery = discover(&bytes, format).unwrap();
        assert!(!discovery.has_removable());
        assert_eq!(
            clean(&bytes, format, &decoded, &discovery)
                .err()
                .map(|issue| issue.key()),
            Some("exif.nothing")
        );
    }
}

#[test]
fn rejects_corrupt_inputs_and_oversized_metadata() {
    for (format, bytes) in [
        (Format::Jpeg, &[0xff, 0xd8][..]),
        (Format::Png, b"not a png"),
        (Format::WebP, b""),
        (Format::Gif, b""),
        (Format::Bmp, b""),
        (Format::Ico, b""),
        (Format::Tiff, b""),
        (Format::Tga, b""),
        (Format::Qoi, b""),
    ] {
        assert_eq!(
            discover(bytes, format).unwrap_err().key(),
            "image.corrupt",
            "{format:?}"
        );
    }
    assert_eq!(
        discover(&fixtures::jpeg_with_large_comment(), Format::Jpeg)
            .unwrap_err()
            .key(),
        "exif.limit"
    );
}
