use super::{
    Category, Collector, Detail, FieldValue, Group, MetaField, TEXT_LIMIT, truncate_chars,
};

fn parse_exif(tiff: &[u8]) -> Option<exif::Exif> {
    exif::Reader::new().read_raw(tiff.to_vec()).ok()
}

fn orientation_of(exif: &exif::Exif) -> u16 {
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|field| match &field.value {
            exif::Value::Short(values) => values.first().copied(),
            _ => None,
        })
        .filter(|value| (1..=8).contains(value))
        .unwrap_or(1)
}

fn ascii(field: &exif::Field) -> Option<String> {
    let text = match &field.value {
        exif::Value::Ascii(values) => values
            .iter()
            .map(|value| String::from_utf8_lossy(value).into_owned())
            .collect::<Vec<_>>()
            .join(" "),
        _ => field.display_value().to_string(),
    };
    let text = text
        .trim_matches(|c: char| c == '\0' || c == '"' || c.is_whitespace())
        .to_string();
    (!text.is_empty()).then(|| truncate_chars(&text, TEXT_LIMIT))
}

fn user_comment(field: &exif::Field, little_endian: bool) -> Option<String> {
    let bytes = match &field.value {
        exif::Value::Undefined(bytes, _) => bytes.as_slice(),
        exif::Value::Byte(bytes) => bytes.as_slice(),
        _ => return ascii(field),
    };
    if bytes.len() < 8 {
        return ascii(field);
    }
    let (encoding, body) = bytes.split_at(8);
    let text = match encoding {
        b"ASCII\0\0\0" => String::from_utf8_lossy(body).into_owned(),
        b"UNICODE\0" => {
            let units: Vec<u16> = body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| {
                    if little_endian {
                        u16::from_le_bytes(*chunk)
                    } else {
                        u16::from_be_bytes(*chunk)
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    let text = text
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string();
    (!text.is_empty()).then(|| truncate_chars(&text, TEXT_LIMIT))
}

fn gps_coordinate(
    exif: &exif::Exif,
    tag: exif::Tag,
    reference: exif::Tag,
    positive: char,
    negative: char,
) -> Option<String> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    let values = match &field.value {
        exif::Value::Rational(values) if values.len() >= 3 => values,
        _ => return None,
    };
    let degrees = values[0].to_f64();
    let minutes = values[1].to_f64();
    let seconds = values[2].to_f64();
    if !degrees.is_finite() || !minutes.is_finite() || !seconds.is_finite() {
        return None;
    }
    let mut decimal = degrees + minutes / 60.0 + seconds / 3600.0;
    let hemisphere = exif
        .get_field(reference, exif::In::PRIMARY)
        .and_then(|field| match &field.value {
            exif::Value::Ascii(values) => values.first().and_then(|value| value.first()).copied(),
            _ => None,
        })
        .map(char::from);
    match hemisphere {
        Some(letter) if letter.eq_ignore_ascii_case(&negative) => {
            decimal = -decimal;
            Some(format!("{:.4}° {}", decimal.abs(), negative))
        }
        Some(letter) if letter.eq_ignore_ascii_case(&positive) => {
            Some(format!("{:.4}° {}", decimal.abs(), positive))
        }
        _ => Some(format!("{decimal:.4}°")),
    }
}

fn gps_altitude(exif: &exif::Exif) -> Option<String> {
    let field = exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY)?;
    let value = match &field.value {
        exif::Value::Rational(values) => values.first()?.to_f64(),
        _ => return None,
    };
    if !value.is_finite() {
        return None;
    }
    let below = exif
        .get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY)
        .and_then(|field| match &field.value {
            exif::Value::Byte(values) => values.first().copied(),
            _ => None,
        })
        == Some(1);
    let signed = if below { -value } else { value };
    Some(format!("{signed:.1} m"))
}

fn exif_fields(exif: &exif::Exif) -> Vec<MetaField> {
    let mut fields = Vec::new();
    let get = |tag: exif::Tag| exif.get_field(tag, exif::In::PRIMARY);
    let mut push = |group: Group, label_key: &'static str, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            fields.push(MetaField {
                group,
                label_key,
                value: FieldValue::Text(value),
            });
        }
    };
    push(
        Group::Device,
        "exif.make",
        get(exif::Tag::Make).and_then(ascii),
    );
    push(
        Group::Device,
        "exif.model",
        get(exif::Tag::Model).and_then(ascii),
    );
    push(
        Group::Device,
        "exif.lens_model",
        get(exif::Tag::LensModel).and_then(ascii),
    );
    push(
        Group::Device,
        "exif.serial",
        get(exif::Tag::BodySerialNumber).and_then(ascii),
    );
    push(
        Group::Capture,
        "exif.exposure",
        get(exif::Tag::ExposureTime).map(|field| format!("{} s", field.display_value())),
    );
    push(
        Group::Capture,
        "exif.fnumber",
        get(exif::Tag::FNumber).map(|field| format!("f/{}", field.display_value())),
    );
    push(
        Group::Capture,
        "exif.iso",
        get(exif::Tag::PhotographicSensitivity).map(|field| field.display_value().to_string()),
    );
    push(
        Group::Capture,
        "exif.focal",
        get(exif::Tag::FocalLength).map(|field| format!("{} mm", field.display_value())),
    );
    push(
        Group::Capture,
        "exif.date_taken",
        get(exif::Tag::DateTimeOriginal).and_then(ascii),
    );
    push(
        Group::Location,
        "exif.gps",
        match (
            gps_coordinate(
                exif,
                exif::Tag::GPSLatitude,
                exif::Tag::GPSLatitudeRef,
                'N',
                'S',
            ),
            gps_coordinate(
                exif,
                exif::Tag::GPSLongitude,
                exif::Tag::GPSLongitudeRef,
                'E',
                'W',
            ),
        ) {
            (Some(latitude), Some(longitude)) => Some(format!("{latitude}, {longitude}")),
            (Some(latitude), None) => Some(latitude),
            (None, Some(longitude)) => Some(longitude),
            (None, None) => None,
        },
    );
    push(Group::Location, "exif.altitude", gps_altitude(exif));
    push(
        Group::Other,
        "exif.artist",
        get(exif::Tag::Artist).and_then(ascii),
    );
    push(
        Group::Other,
        "exif.copyright",
        get(exif::Tag::Copyright).and_then(ascii),
    );
    push(
        Group::Other,
        "exif.software",
        get(exif::Tag::Software).and_then(ascii),
    );
    push(
        Group::Other,
        "exif.description",
        get(exif::Tag::ImageDescription).and_then(ascii),
    );
    push(
        Group::Other,
        "exif.date_modified",
        get(exif::Tag::DateTime).and_then(ascii),
    );
    push(
        Group::Other,
        "exif.comment",
        get(exif::Tag::UserComment).and_then(|field| user_comment(field, exif.little_endian())),
    );
    fields
}

pub(super) fn add_exif(collector: &mut Collector, tiff: &[u8], fallback_bytes: usize) {
    let parsed = parse_exif(tiff);
    let count = parsed.as_ref().map(|exif| exif.fields().len()).unwrap_or(0);
    if let Some(exif) = &parsed {
        collector.add_orientation(orientation_of(exif));
        let fields = exif_fields(exif);
        collector.fields.extend(fields);
    }
    collector.add_category(
        Category::Exif,
        if count > 0 {
            Detail::Fields(count)
        } else {
            Detail::Bytes(fallback_bytes)
        },
    );
}
