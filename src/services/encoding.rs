use crate::tools::Issue;
use encoding_rs::{DecoderResult, EncoderResult, GB18030, GBK, UTF_8, UTF_16BE, UTF_16LE};

pub const NAMES: [&str; 4] = ["UTF-8", "GBK", "GB18030", "UTF-16"];

fn invalid(key: &'static str, pos: usize) -> Issue {
    Issue::new(key).with("pos", pos + 1)
}

pub fn encode(text: &str, encoding: i32) -> Result<Vec<u8>, Issue> {
    let charset = match encoding {
        0 => return Ok(text.as_bytes().to_vec()),
        1 => GBK,
        2 => GB18030,
        // 无 BOM 时默认小端序，按码元写出，避免平台字节序影响结果
        3 => return Ok(text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
        _ => return Err(Issue::new("tool.invalid")),
    };
    let mut encoder = charset.new_encoder();
    let mut bytes = Vec::with_capacity(
        encoder
            .max_buffer_length_from_utf8_if_no_unmappables(text.len())
            .ok_or(Issue::new("tool.limit"))?,
    );
    let (result, read) =
        encoder.encode_from_utf8_to_vec_without_replacement(text, &mut bytes, true);
    match result {
        EncoderResult::InputEmpty => Ok(bytes),
        EncoderResult::Unmappable(c) => Err(invalid(
            "tool.unmapped",
            text[..read - c.len_utf8()].chars().count(),
        )),
        EncoderResult::OutputFull => Err(Issue::new("tool.limit")),
    }
}

pub fn decode(bytes: &[u8], encoding: i32) -> Result<String, Issue> {
    decode_with_limit(bytes, encoding, None, "tool.limit")
}

pub(crate) fn decode_with_limit(
    bytes: &[u8],
    encoding: i32,
    limit: Option<usize>,
    limit_key: &'static str,
) -> Result<String, Issue> {
    let (charset, start) = match encoding {
        0 => (UTF_8, 0),
        1 => (GBK, 0),
        2 => (GB18030, 0),
        3 if bytes.starts_with(&[0xfe, 0xff]) => (UTF_16BE, 2),
        3 => (UTF_16LE, usize::from(bytes.starts_with(&[0xff, 0xfe])) * 2),
        _ => return Err(Issue::new("tool.invalid")),
    };
    // encoding_rs 为浏览器兼容将 GBK 与 GB18030 共用解码器，禁止四字节序列混入 GBK
    if encoding == 1 {
        let mut i = 0;
        while i < bytes.len() {
            if (0x81..=0xfe).contains(&bytes[i]) {
                if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                    return Err(invalid("tool.bytes", i));
                }
                i += 1;
            }
            i += 1;
        }
    }
    let mut decoder = charset.new_decoder_without_bom_handling();
    let capacity = decoder
        .max_utf8_buffer_length_without_replacement(bytes.len())
        .ok_or(Issue::new(limit_key))?;
    let capacity = limit.map_or(capacity, |limit| capacity.min(limit.saturating_add(4)));
    let mut text = String::with_capacity(capacity);
    let (result, read) =
        decoder.decode_to_string_without_replacement(&bytes[start..], &mut text, true);
    if limit.is_some_and(|limit| text.len() > limit) {
        return Err(Issue::new(limit_key));
    }
    match result {
        DecoderResult::InputEmpty => Ok(text),
        DecoderResult::Malformed(length, after) => Err(invalid(
            "tool.bytes",
            start + read - usize::from(length) - usize::from(after),
        )),
        DecoderResult::OutputFull => Err(Issue::new(limit_key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_codecs_and_positions() {
        for enc in 0..4 {
            let s = if enc == 1 { "中文+" } else { "中文+🦀" };
            assert_eq!(decode(&encode(s, enc).unwrap(), enc).unwrap(), s);
        }
        assert_eq!(decode(&[0xfe, 0xff, 0, 65], 3).unwrap(), "A");
        assert!(decode(&[65, 0, 0], 3).is_err());
        assert!(decode(&[0x80], 0).is_err());
        assert!(encode("汉🦀", 1).is_err());
        assert!(decode(&encode("🦀", 2).unwrap(), 1).is_err());
    }

    #[test]
    fn bounded_decode_keeps_strictness_bom_and_limit_key() {
        let bytes = encode("中文", 1).unwrap();
        assert_eq!(
            decode_with_limit(&bytes, 1, Some(6), "gzip.text_limit").unwrap(),
            "中文"
        );
        assert_eq!(
            decode_with_limit(&[0xfe, 0xff, 0, 65], 3, Some(1), "gzip.text_limit").unwrap(),
            "A"
        );
        assert_eq!(
            decode_with_limit(&[b'a'; 10], 0, Some(4), "gzip.text_limit")
                .unwrap_err()
                .key(),
            "gzip.text_limit"
        );
        assert_eq!(
            decode_with_limit(&[0x80], 0, None, "tool.limit")
                .unwrap_err()
                .key(),
            "tool.bytes"
        );
    }
}
