use crate::tools::{Issue, TEXT_LIMIT, codec::encode_text};
use base64::{Engine, engine::general_purpose::STANDARD};
use encoding_rs::{DecoderResult, GB18030, GBK, UTF_8, UTF_16BE, UTF_16LE};
use flate2::{Compression, GzBuilder, bufread::MultiGzDecoder};
use std::io::{Read, Write};

const BASE64_LIMIT: usize = 8 * 1024 * 1024;
const RAW_LIMIT: usize = TEXT_LIMIT * 2;
const GZIP_LIMIT: usize = BASE64_LIMIT / 4 * 3;

#[derive(Debug)]
pub(super) struct Output {
    pub text: String,
    pub plain_bytes: usize,
    pub gzip_bytes: usize,
    pub base64_chars: usize,
}

fn b64_error(error: base64::DecodeError, text: &str) -> Issue {
    use base64::DecodeError::*;
    let (pos, key) = match error {
        InvalidByte(pos, _) | InvalidLastSymbol(pos, _) => (pos, "codec.symbol"),
        InvalidLength(pos) => (pos, "codec.length"),
        InvalidPadding => (text.len(), "codec.padding"),
    };
    Issue::new(key).with(
        "pos",
        text[..text.floor_char_boundary(pos.min(text.len()))]
            .chars()
            .count()
            + 1,
    )
}

// 编码后字节与 UTF-8 文本分别限额，UTF-16 的合法字节数可达文本的两倍
fn decode_bounded(bytes: &[u8], encoding: i32) -> Result<String, Issue> {
    let (charset, start) = match encoding {
        0 => (UTF_8, 0),
        1 => (GBK, 0),
        2 => (GB18030, 0),
        3 if bytes.starts_with(&[0xfe, 0xff]) => (UTF_16BE, 2),
        3 => (UTF_16LE, usize::from(bytes.starts_with(&[0xff, 0xfe])) * 2),
        _ => return Err(Issue::new("tool.invalid")),
    };
    if encoding == 1 {
        let mut index = 0;
        while index < bytes.len() {
            if (0x81..=0xfe).contains(&bytes[index]) {
                if bytes.get(index + 1).is_some_and(u8::is_ascii_digit) {
                    return Err(Issue::new("tool.bytes").with("pos", index + 1));
                }
                index += 1;
            }
            index += 1;
        }
    }
    let mut decoder = charset.new_decoder_without_bom_handling();
    let capacity = decoder
        .max_utf8_buffer_length_without_replacement(bytes.len())
        .ok_or(Issue::new("gzip.text_limit"))?
        .min(TEXT_LIMIT + 4);
    let mut text = String::with_capacity(capacity);
    let (result, read) =
        decoder.decode_to_string_without_replacement(&bytes[start..], &mut text, true);
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("gzip.text_limit"));
    }
    match result {
        DecoderResult::InputEmpty => Ok(text),
        DecoderResult::Malformed(length, after) => Err(Issue::new("tool.bytes").with(
            "pos",
            start + read - usize::from(length) - usize::from(after) + 1,
        )),
        DecoderResult::OutputFull => Err(Issue::new("gzip.text_limit")),
    }
}

struct LimitedOutput(Vec<u8>);
impl Write for LimitedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > GZIP_LIMIT.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("gzip limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn process(
    input: &str,
    reverse: bool,
    encoding: i32,
    level: i32,
    mut check: impl FnMut() -> Result<(), Issue>,
) -> Result<Output, Issue> {
    check()?;
    if !(0..=3).contains(&encoding) {
        return Err(Issue::new("tool.invalid"));
    }
    if reverse {
        if input.len() > BASE64_LIMIT {
            return Err(Issue::new("gzip.base64_limit"));
        }
        let compressed = STANDARD
            .decode(input)
            .map_err(|error| b64_error(error, input))?;
        let mut decoder = MultiGzDecoder::new(compressed.as_slice());
        let mut bytes = Vec::new();
        let mut chunk = [0; 16 * 1024];
        // 逐块累计，不信任 gzip 尾部的 ISIZE，也不先完整展开后再判断
        let limit = match encoding {
            // UTF-16 的 BOM 不计入解码后文本，允许额外两个来源字节
            3 => RAW_LIMIT + 2,
            2 => RAW_LIMIT,
            _ => TEXT_LIMIT,
        };
        loop {
            check()?;
            let remaining = limit - bytes.len();
            let count = decoder
                .read(&mut chunk[..(remaining + 1).min(16 * 1024)])
                .map_err(|_| {
                    Issue::new("gzip.invalid_data")
                        .with("pos", compressed.len() - decoder.get_ref().len() + 1)
                })?;
            if count == 0 {
                break;
            }
            if count > remaining {
                return Err(Issue::new("gzip.text_limit"));
            }
            bytes.extend_from_slice(&chunk[..count]);
        }
        check()?;
        let text = decode_bounded(&bytes, encoding)?;
        Ok(Output {
            text,
            plain_bytes: bytes.len(),
            gzip_bytes: compressed.len(),
            base64_chars: input.len(),
        })
    } else {
        if input.len() > TEXT_LIMIT {
            return Err(Issue::new("gzip.text_limit"));
        }
        if !(1..=9).contains(&level) {
            return Err(Issue::new("gzip.level_invalid"));
        }
        let bytes = encode_text(input, encoding)?;
        check()?;
        let mut encoder = GzBuilder::new()
            .mtime(0)
            .operating_system(255)
            .write(LimitedOutput(Vec::new()), Compression::new(level as u32));
        for chunk in bytes.chunks(16 * 1024) {
            check()?;
            encoder
                .write_all(chunk)
                .map_err(|_| Issue::new("gzip.base64_limit"))?;
        }
        let compressed = encoder
            .finish()
            .map_err(|_| Issue::new("gzip.base64_limit"))?
            .0;
        check()?;
        let text = STANDARD.encode(&compressed);
        Ok(Output {
            base64_chars: text.len(),
            text,
            plain_bytes: bytes.len(),
            gzip_bytes: compressed.len(),
        })
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
