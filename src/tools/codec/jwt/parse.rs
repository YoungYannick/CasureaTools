use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Local, Utc};
use serde_json::Value;

pub const MAX_TOKEN_BYTES: usize = 64 * 1024;
pub const MAX_PART_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    Missing,
    Time { utc: String, local: String },
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub iat: Claim,
    pub nbf: Claim,
    pub exp: Claim,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub header: String,
    pub payload: String,
    pub raw_header: String,
    pub raw_payload: String,
    pub signature: String,
    pub claims: Claims,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reencoded {
    pub token: String,
    pub header_segment: String,
    pub payload_segment: String,
    pub claims: Claims,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JwtError {
    Segments(usize),
    EmptyPart(&'static str),
    InvalidChar {
        part: &'static str,
        pos: usize,
    },
    InvalidPadding {
        part: &'static str,
        pos: usize,
    },
    InvalidLength {
        part: &'static str,
    },
    InvalidUtf8 {
        part: &'static str,
    },
    InvalidJson {
        part: &'static str,
        line: usize,
        column: usize,
    },
    NotObject {
        part: &'static str,
    },
    TooLong {
        part: &'static str,
    },
}

fn decode_base64url(part: &'static str, raw: &str) -> Result<Vec<u8>, JwtError> {
    let mut padding = 0usize;
    let mut seen_padding = false;
    let mut length = 0usize;
    for (index, ch) in raw.chars().enumerate() {
        let pos = index + 1;
        if ch == '=' {
            seen_padding = true;
            padding += 1;
            if padding > 2 {
                return Err(JwtError::InvalidPadding { part, pos });
            }
            continue;
        }
        if seen_padding {
            return Err(JwtError::InvalidPadding { part, pos });
        }
        if !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
            return Err(JwtError::InvalidChar { part, pos });
        }
        length += 1;
    }
    if padding > 0
        && (length.is_multiple_of(4) || length % 4 == 1 || !(length + padding).is_multiple_of(4))
    {
        return Err(JwtError::InvalidPadding {
            part,
            pos: length + 1,
        });
    }
    if length % 4 == 1 {
        return Err(JwtError::InvalidLength { part });
    }
    let trimmed = &raw[..raw.len() - padding];
    URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|error| match error {
            base64::DecodeError::InvalidLastSymbol(index, _) => JwtError::InvalidChar {
                part,
                pos: index + 1,
            },
            _ => JwtError::InvalidLength { part },
        })
}

fn parse_part(part: &'static str, raw: &str) -> Result<(Value, String), JwtError> {
    if raw.is_empty() {
        return Err(JwtError::EmptyPart(part));
    }
    let bytes = decode_base64url(part, raw)?;
    let text = String::from_utf8(bytes).map_err(|_| JwtError::InvalidUtf8 { part })?;
    let value: Value = serde_json::from_str(&text).map_err(|error| JwtError::InvalidJson {
        part,
        line: error.line(),
        column: error.column(),
    })?;
    if !value.is_object() {
        return Err(JwtError::NotObject { part });
    }
    Ok((value, text))
}

fn format_time(dt: DateTime<Utc>) -> Claim {
    let base = dt.format("%Y-%m-%d %H:%M:%S").to_string();
    let utc = if dt.timestamp_subsec_nanos() == 0 {
        base
    } else {
        format!("{base}.{:03}", dt.timestamp_subsec_millis())
    };
    let local = dt.with_timezone(&Local);
    let local_base = local.format("%Y-%m-%d %H:%M:%S").to_string();
    let local_time = if local.timestamp_subsec_nanos() == 0 {
        local_base
    } else {
        format!("{local_base}.{:03}", local.timestamp_subsec_millis())
    };
    Claim::Time {
        utc: format!("{utc} UTC"),
        local: format!("{local_time} {}", local.offset()),
    }
}

fn claim_time(value: Option<&Value>, raw: Option<&str>) -> Claim {
    let Some(value) = value else {
        return Claim::Missing;
    };
    let raw_text = || {
        raw.map(str::to_owned)
            .unwrap_or_else(|| serde_json::to_string(value).unwrap_or_default())
    };
    let Value::Number(number) = value else {
        return Claim::Raw(raw_text());
    };
    let instant = if let Some(seconds) = number.as_i64() {
        DateTime::from_timestamp(seconds, 0)
    } else if let Some(seconds) = number.as_u64() {
        i64::try_from(seconds)
            .ok()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
    } else if let Some(seconds) = number.as_f64() {
        if !seconds.is_finite() || seconds.abs() > 1e15 {
            None
        } else {
            let whole = seconds.floor();
            let mut secs = whole as i64;
            let mut nanos = ((seconds - whole) * 1e9).round() as u32;
            if nanos >= 1_000_000_000 {
                secs = secs.saturating_add(1);
                nanos = 0;
            }
            DateTime::from_timestamp(secs, nanos)
        }
    } else {
        None
    };
    match instant {
        Some(dt) => format_time(dt),
        None => Claim::Raw(raw_text()),
    }
}

fn claims_from(payload: &Value, payload_text: &str) -> Claims {
    let raw = serde_json::from_str::<
        std::collections::HashMap<String, Box<serde_json::value::RawValue>>,
    >(payload_text)
    .ok();
    let raw_of = |key: &str| {
        raw.as_ref()
            .and_then(|map| map.get(key))
            .map(|value| value.get())
    };
    Claims {
        iat: claim_time(payload.get("iat"), raw_of("iat")),
        nbf: claim_time(payload.get("nbf"), raw_of("nbf")),
        exp: claim_time(payload.get("exp"), raw_of("exp")),
    }
}

fn pretty(value: &Value, original: String) -> String {
    let mut buffer = vec![0; MAX_PART_BYTES];
    let mut writer = std::io::Cursor::new(buffer.as_mut_slice());
    if serde_json::to_writer_pretty(&mut writer, value).is_err() {
        return original;
    }
    let size = writer.position() as usize;
    buffer.truncate(size);
    let significant = |byte: &u8| !byte.is_ascii_whitespace();
    if buffer
        .iter()
        .copied()
        .filter(significant)
        .eq(original.bytes().filter(significant))
    {
        String::from_utf8(buffer).unwrap_or(original)
    } else {
        original
    }
}

pub fn decode(token: &str) -> Result<Decoded, JwtError> {
    if token.len() > MAX_TOKEN_BYTES {
        return Err(JwtError::TooLong { part: "Token" });
    }
    let token = token.trim();
    let parts = token.split('.').collect::<Vec<_>>();
    if parts.len() != 3 {
        return Err(JwtError::Segments(parts.len()));
    }
    let raw_header = parts[0];
    let raw_payload = parts[1];
    let signature = parts[2];
    let (header, header_text) = parse_part("Header", raw_header)?;
    let (payload, payload_text) = parse_part("Payload", raw_payload)?;
    let claims = claims_from(&payload, &payload_text);
    let formatted_header = pretty(&header, header_text.clone());
    let formatted_payload = pretty(&payload, payload_text.clone());
    let encoded_size = formatted_header.len().saturating_mul(4).div_ceil(3)
        + formatted_payload.len().saturating_mul(4).div_ceil(3)
        + signature.len()
        + 2;
    let (header, payload) = if encoded_size > MAX_TOKEN_BYTES {
        (header_text, payload_text)
    } else {
        (formatted_header, formatted_payload)
    };
    Ok(Decoded {
        header,
        payload,
        raw_header: raw_header.to_owned(),
        raw_payload: raw_payload.to_owned(),
        signature: signature.to_owned(),
        claims,
    })
}

pub fn reencode(
    header_text: &str,
    payload_text: &str,
    signature: &str,
) -> Result<Reencoded, JwtError> {
    if header_text.len() > MAX_PART_BYTES {
        return Err(JwtError::TooLong { part: "Header" });
    }
    if payload_text.len() > MAX_PART_BYTES {
        return Err(JwtError::TooLong { part: "Payload" });
    }
    if signature.len() > MAX_PART_BYTES {
        return Err(JwtError::TooLong { part: "Signature" });
    }
    let header: Value =
        serde_json::from_str(header_text).map_err(|error| JwtError::InvalidJson {
            part: "Header",
            line: error.line(),
            column: error.column(),
        })?;
    if !header.is_object() {
        return Err(JwtError::NotObject { part: "Header" });
    }
    let payload: Value =
        serde_json::from_str(payload_text).map_err(|error| JwtError::InvalidJson {
            part: "Payload",
            line: error.line(),
            column: error.column(),
        })?;
    if !payload.is_object() {
        return Err(JwtError::NotObject { part: "Payload" });
    }
    let header_segment = URL_SAFE_NO_PAD.encode(header_text.as_bytes());
    let payload_segment = URL_SAFE_NO_PAD.encode(payload_text.as_bytes());
    let token = format!("{header_segment}.{payload_segment}.{signature}");
    if token.len() > MAX_TOKEN_BYTES {
        return Err(JwtError::TooLong { part: "Token" });
    }
    Ok(Reencoded {
        token,
        header_segment,
        payload_segment,
        claims: claims_from(&payload, payload_text),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(header: &str, payload: &str, signature: &str) -> String {
        format!(
            "{}.{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(payload),
            signature
        )
    }

    #[test]
    fn decodes_segments_and_keeps_signature_verbatim() {
        let raw = token(
            r#"{"alg":"HS256","typ":"JWT"}"#,
            r#"{"sub":"developer","name":"Casurea","exp":1799999999}"#,
            "4f8vQ1x7_c9e2",
        );
        let decoded = decode(&raw).unwrap();
        assert!(decoded.header.contains("\"alg\": \"HS256\""));
        assert!(decoded.payload.contains("\"sub\": \"developer\""));
        assert_eq!(decoded.signature, "4f8vQ1x7_c9e2");
        match &decoded.claims.exp {
            Claim::Time { utc, local } => {
                assert_eq!(utc, "2027-01-15 07:59:59 UTC");
                assert!(local.contains("2027-01-1"), "{local}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(decoded.claims.iat, Claim::Missing);
        assert_eq!(decoded.claims.nbf, Claim::Missing);
    }

    #[test]
    fn tolerates_missing_padding_and_rejects_invalid_segments() {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#);
        let payload = URL_SAFE_NO_PAD.encode(r#"{"sub":"a"}"#);
        let padded = format!("{header}=.{payload}.sig");
        assert!(decode(&padded).is_ok());
        assert_eq!(decode("a.b"), Err(JwtError::Segments(2)));
        assert_eq!(decode("a.b.c.d"), Err(JwtError::Segments(4)));
        assert_eq!(decode(".b.c"), Err(JwtError::EmptyPart("Header")));
        assert_eq!(
            decode(&format!("{header}..c")),
            Err(JwtError::EmptyPart("Payload"))
        );
        assert_eq!(
            decode("ab+c.b.c"),
            Err(JwtError::InvalidChar {
                part: "Header",
                pos: 3
            })
        );
        assert_eq!(
            decode("a=.b.c"),
            Err(JwtError::InvalidPadding {
                part: "Header",
                pos: 2
            })
        );
        assert_eq!(
            decode("abc==.b.c"),
            Err(JwtError::InvalidPadding {
                part: "Header",
                pos: 4
            })
        );
        assert_eq!(
            decode("a.b.c"),
            Err(JwtError::InvalidLength { part: "Header" })
        );
        let bad_utf8 = URL_SAFE_NO_PAD.encode([0xff, 0xfe]);
        assert_eq!(
            decode(&format!("{bad_utf8}.e30.c")),
            Err(JwtError::InvalidUtf8 { part: "Header" })
        );
        let bad_json = URL_SAFE_NO_PAD.encode("{");
        assert!(matches!(
            decode(&format!("{bad_json}.e30.c")),
            Err(JwtError::InvalidJson {
                part: "Header",
                line: 1,
                ..
            })
        ));
        let array = URL_SAFE_NO_PAD.encode("[1,2]");
        assert_eq!(
            decode(&format!("{array}.e30.c")),
            Err(JwtError::NotObject { part: "Header" })
        );
    }

    #[test]
    fn time_claims_keep_original_values_when_not_parseable() {
        let raw = token(
            r#"{"alg":"HS256"}"#,
            r#"{"iat":"2026-01-01","nbf":99999999999999999999,"exp":1.5}"#,
            "sig",
        );
        let decoded = decode(&raw).unwrap();
        assert_eq!(decoded.claims.iat, Claim::Raw("\"2026-01-01\"".into()));
        assert_eq!(
            decoded.claims.nbf,
            Claim::Raw("99999999999999999999".into())
        );
        assert!(matches!(decoded.claims.exp, Claim::Time { .. }));
    }

    #[test]
    fn reencode_validates_json_and_preserves_signature() {
        let raw = token(r#"{"alg":"HS256"}"#, r#"{"sub":"a"}"#, "keep-me");
        let decoded = decode(&raw).unwrap();
        let edited = decoded.payload.replace("\"a\"", "\"b\"");
        let encoded = reencode(&decoded.header, &edited, &decoded.signature).unwrap();
        assert!(encoded.token.ends_with(".keep-me"));
        let again = decode(&encoded.token).unwrap();
        assert!(again.payload.contains("\"sub\": \"b\""));
        assert_eq!(again.signature, "keep-me");
        assert!(matches!(
            reencode("{", &decoded.payload, "sig"),
            Err(JwtError::InvalidJson { part: "Header", .. })
        ));
        assert_eq!(
            reencode("[1]", &decoded.payload, "sig"),
            Err(JwtError::NotObject { part: "Header" })
        );
        assert_eq!(
            reencode(&decoded.header, "null", "sig"),
            Err(JwtError::NotObject { part: "Payload" })
        );
    }

    #[test]
    fn editing_preserves_large_numbers_duplicate_fields_and_oversized_indentation() {
        let nested = format!("{{\"a\":[{}0]}}", "1,".repeat(15_000));
        let expanded = format!("{{\"a\":[{}0]}}", "1,".repeat(8_000));
        for data in [
            r#"{"n":99999999999999999999}"#,
            r#"{"x":1,"x":2}"#,
            &nested,
            &expanded,
        ] {
            let raw = token("{}", data, "sig");
            let decoded = decode(&raw).unwrap();
            assert_eq!(decoded.payload, data);
            assert_eq!(
                reencode(&decoded.header, &decoded.payload, "sig")
                    .unwrap()
                    .token,
                raw
            );
        }
    }

    #[test]
    fn rejects_inputs_over_limit() {
        let long = "a".repeat(MAX_TOKEN_BYTES + 1);
        assert_eq!(decode(&long), Err(JwtError::TooLong { part: "Token" }));
        let at_limit = "a".repeat(MAX_TOKEN_BYTES);
        assert_eq!(decode(&at_limit), Err(JwtError::Segments(1)));
        let raw = token(r#"{"alg":"HS256"}"#, r#"{"sub":"a"}"#, "sig");
        let decoded = decode(&raw).unwrap();
        let long_header = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_PART_BYTES));
        assert_eq!(
            reencode(&long_header, &decoded.payload, &decoded.signature),
            Err(JwtError::TooLong { part: "Header" })
        );
        let long_payload = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_PART_BYTES));
        assert_eq!(
            reencode(&decoded.header, &long_payload, &decoded.signature),
            Err(JwtError::TooLong { part: "Payload" })
        );
        let long_signature = "s".repeat(MAX_PART_BYTES + 1);
        assert_eq!(
            reencode(&decoded.header, &decoded.payload, &long_signature),
            Err(JwtError::TooLong { part: "Signature" })
        );
        let big_header = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_PART_BYTES - 16));
        let big_payload = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_PART_BYTES - 16));
        assert_eq!(
            reencode(&big_header, &big_payload, &decoded.signature),
            Err(JwtError::TooLong { part: "Token" })
        );
    }
}
