use super::*;
use crate::tools::image::codec;
use crate::tools::image::exif::fixtures;

fn categories(discovery: &Discovery) -> Vec<Category> {
    discovery.removed()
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
    let bytes = fixtures::jpeg(1, true);
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::Jpeg).unwrap();
    assert_eq!(
        categories(&discovery),
        vec![
            Category::Exif,
            Category::Xmp,
            Category::Iptc,
            Category::Icc,
            Category::Comment
        ]
    );
    assert_eq!(discovery.orientation, 1);
    assert_eq!(field(&discovery, "exif.make").as_deref(), Some("Casurea"));
    assert_eq!(
        field(&discovery, "exif.model").as_deref(),
        Some("FixtureCam X1")
    );
    assert_eq!(
        field(&discovery, "exif.lens_model").as_deref(),
        Some("Fixture 50mm F1.8")
    );
    assert_eq!(field(&discovery, "exif.serial").as_deref(), Some("SN-0001"));
    assert_eq!(field(&discovery, "exif.iso").as_deref(), Some("200"));
    assert_eq!(
        field(&discovery, "exif.date_taken").as_deref(),
        Some("2026:01:02 03:04:05")
    );
    assert_eq!(
        field(&discovery, "exif.gps").as_deref(),
        Some("31.2300° N, 121.4700° E")
    );
    assert_eq!(
        field(&discovery, "exif.altitude").as_deref(),
        Some("120.0 m")
    );
    assert_eq!(
        field(&discovery, "exif.comment").as_deref(),
        Some("fixture comment")
    );
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_format" && info.value.starts_with("JPEG"))
    );

    let cleaned = clean(&bytes, Format::Jpeg, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Container);
    assert!(!cleaned.lossy);
    assert_eq!(cleaned.removed, categories(&discovery));
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, Format::Jpeg).unwrap();
    assert!(!after.has_removable());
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
    let bytes = fixtures::png_with_text();
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::Png).unwrap();
    assert_eq!(
        categories(&discovery),
        vec![
            Category::Exif,
            Category::Xmp,
            Category::Icc,
            Category::Text,
            Category::Time
        ]
    );
    assert_eq!(
        field(&discovery, "exif.artist").as_deref(),
        Some("Example Author")
    );
    assert_eq!(
        field(&discovery, "exif.comment").as_deref(),
        Some("fixture comment")
    );
    assert_eq!(
        field(&discovery, "exif.description").as_deref(),
        Some("Fixture description")
    );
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

    let cleaned = clean(&bytes, Format::Png, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Container);
    assert!(!cleaned.lossy);
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, Format::Png).unwrap();
    assert!(!after.has_removable());
}

#[test]
fn discovers_webp_chunks_and_strips_container() {
    let bytes = fixtures::webp(1);
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::WebP).unwrap();
    assert_eq!(categories(&discovery), vec![Category::Exif, Category::Icc]);
    assert_eq!(field(&discovery, "exif.make").as_deref(), Some("Casurea"));
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_format" && info.value.starts_with("WebP"))
    );

    let cleaned = clean(&bytes, Format::WebP, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Container);
    assert!(!cleaned.lossy);
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, Format::WebP).unwrap();
    assert!(!after.has_removable());
}

#[test]
fn discovers_gif_extensions_and_strips_container() {
    let bytes = fixtures::gif();
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::Gif).unwrap();
    assert_eq!(
        categories(&discovery),
        vec![Category::Xmp, Category::Comment]
    );
    assert_eq!(
        field(&discovery, "exif.comment").as_deref(),
        Some("fixture gif comment")
    );

    let cleaned = clean(&bytes, Format::Gif, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Container);
    assert!(!cleaned.lossy);
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, Format::Gif).unwrap();
    assert!(!after.has_removable());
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
    let bytes = fixtures::ico();
    let decoded = codec::decode(&bytes).unwrap();
    let discovery = discover(&bytes, Format::Ico).unwrap();
    assert_eq!(categories(&discovery), vec![Category::Exif]);
    assert!(
        discovery
            .container
            .iter()
            .any(|info| info.label_key == "exif.container_layers" && info.value == "1")
    );

    let cleaned = clean(&bytes, Format::Ico, &decoded, &discovery).unwrap();
    assert_eq!(cleaned.method, Method::Container);
    assert!(!cleaned.lossy);
    let reopened = codec::decode(&cleaned.bytes).unwrap();
    assert_eq!(reopened.best_layer(), decoded.best_layer());
    let after = discover(&cleaned.bytes, Format::Ico).unwrap();
    assert!(!after.has_removable());
}

#[test]
fn reencodes_tiff_bmp_and_tga_and_rejects_qoi() {
    for (bytes, format, category) in [
        (fixtures::tiff_file(), Format::Tiff, Category::Icc),
        (fixtures::bmp_with_icc(), Format::Bmp, Category::Icc),
        (fixtures::tga(), Format::Tga, Category::Text),
    ] {
        let decoded = codec::decode(&bytes).unwrap();
        let discovery = discover(&bytes, format).unwrap();
        assert_eq!(categories(&discovery), vec![category]);
        let cleaned = clean(&bytes, format, &decoded, &discovery).unwrap();
        assert_eq!(cleaned.method, Method::Reencoded);
        assert!(!cleaned.lossy);
        let reopened = codec::decode(&cleaned.bytes).unwrap();
        assert_eq!(reopened.best_layer(), decoded.best_layer());
        let after = discover(&cleaned.bytes, format).unwrap();
        assert!(!after.has_removable());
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
    assert_eq!(
        discover(&[0xFF, 0xD8], Format::Jpeg)
            .err()
            .map(|issue| issue.key()),
        Some("image.corrupt")
    );
    assert_eq!(
        discover(b"not a png", Format::Png)
            .err()
            .map(|issue| issue.key()),
        Some("image.corrupt")
    );
    for format in [
        Format::WebP,
        Format::Gif,
        Format::Bmp,
        Format::Ico,
        Format::Tiff,
        Format::Tga,
        Format::Qoi,
    ] {
        assert_eq!(
            discover(b"", format).err().map(|issue| issue.key()),
            Some("image.corrupt"),
            "{format:?}"
        );
    }
    assert_eq!(
        discover(&fixtures::jpeg_with_large_comment(), Format::Jpeg)
            .err()
            .map(|issue| issue.key()),
        Some("exif.limit")
    );
}
