use crate::tools::{Issue, TEXT_LIMIT, decode};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};

pub fn process(
    input: &str,
    reverse: bool,
    encoding: i32,
    url_safe: bool,
    pad: bool,
    columns: usize,
) -> Result<String, Issue> {
    let engine = match (url_safe, pad) {
        (false, true) => STANDARD,
        (false, false) => STANDARD_NO_PAD,
        (true, true) => URL_SAFE,
        (true, false) => URL_SAFE_NO_PAD,
    };
    if reverse {
        let raw = input.replace(['\n', '\r'], "");
        let bytes = engine.decode(&raw).map_err(|e| {
            use base64::DecodeError::*;
            let (pos, key) = match e {
                InvalidByte(i, _) | InvalidLastSymbol(i, _) => (i, "codec.symbol"),
                InvalidLength(i) => (i, "codec.length"),
                InvalidPadding => (raw.len(), "codec.padding"),
            };
            let index = input
                .char_indices()
                .filter(|(_, c)| !matches!(c, '\r' | '\n'))
                .nth(pos)
                .map_or(input.len(), |(i, _)| i);
            Issue::new(key).with("pos", input[..index].chars().count() + 1)
        })?;
        decode(&bytes, encoding)
    } else {
        let bytes = super::encode_text(input, encoding)?;
        let size = base64::encoded_len(bytes.len(), pad).ok_or_else(|| Issue::new("tool.limit"))?;
        let breaks = size.saturating_sub(1).checked_div(columns).unwrap_or(0);
        if size.saturating_add(breaks) > TEXT_LIMIT {
            return Err(Issue::new("tool.limit"));
        }
        let data = engine.encode(bytes);
        if columns == 0 {
            return Ok(data);
        }
        let mut output = String::with_capacity(data.len());
        for line in data.as_bytes().chunks(columns) {
            if !output.is_empty() {
                output.push('\n');
            }
            output.extend(line.iter().map(|&byte| char::from(byte)));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_markers_and_wrapped_output_budget() {
        for text in ["\u{feff}abc", "\u{fffe}中文"] {
            let encoded = process(text, false, 3, false, true, 0).unwrap();
            assert_eq!(process(&encoded, true, 3, false, true, 0).unwrap(), text);
        }
        let text = "a".repeat(TEXT_LIMIT / 4 * 3);
        assert_eq!(
            process(&text, false, 0, false, true, 76).unwrap_err().key(),
            "tool.limit"
        );
    }

    #[test]
    fn strict_alphabet_and_padding() {
        for bad in ["AA=A", "Zg=", "Zg===", "Zh==", "Zg", "AA__", "Z g==", "A"] {
            assert!(process(bad, true, 0, false, true, 0).is_err(), "{bad}");
        }
        assert!(process("/w==", true, 0, false, true, 0).is_err());
        let s = "中文 + 🚀".repeat(20);
        let encoded = process(&s, false, 2, true, false, 64).unwrap();
        assert_eq!(encoded.lines().next().unwrap().len(), 64);
        assert_eq!(process(&encoded, true, 2, true, false, 0).unwrap(), s);
    }
}
