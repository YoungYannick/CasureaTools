use crate::tools::{Issue, TEXT_LIMIT, decode, encode};
const HEX: &[u8; 16] = b"0123456789ABCDEF";

pub fn process(input: &str, reverse: bool, encoding: i32, mode: i32) -> Result<String, Issue> {
    let form = mode == 2;
    if !reverse {
        let mut out = String::new();
        for b in super::encode_text(input, encoding)? {
            if form && b == b' ' {
                out.push('+');
            } else if b.is_ascii_alphanumeric()
                || b"-._".contains(&b)
                || (if form { b == b'*' } else { b == b'~' })
                || (mode == 0 && b":/?#[]@!$&'()*+,;=".contains(&b))
            {
                out.push(b as char);
            } else {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
            if out.len() > TEXT_LIMIT {
                return Err(Issue::new("tool.limit"));
            }
        }
        return Ok(out);
    }
    let mut bytes = vec![];
    let mut iter = input.chars().enumerate();
    while let Some((pos, c)) = iter.next() {
        match c {
            '%' => {
                let mut digit = || {
                    iter.next()
                        .and_then(|(_, c)| c.to_digit(16))
                        .ok_or_else(|| Issue::new("codec.percent").with("pos", pos + 1))
                };
                bytes.push((digit()? * 16 + digit()?) as u8);
            }
            '+' if form => bytes.push(b' '),
            c if c.is_ascii() => bytes.push(c as u8),
            c => bytes.extend(
                encode(c.encode_utf8(&mut [0; 4]), encoding)
                    .map_err(|_| Issue::new("tool.unmapped").with("pos", pos + 1))?,
            ),
        }
    }
    decode(&bytes, encoding)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forms_and_components_are_distinct() {
        let raw = "\u{fffe}中文";
        let encoded = process(raw, false, 3, 1).unwrap();
        assert_eq!(process(&encoded, true, 3, 1).unwrap(), raw);
        assert_eq!(process("a +/", false, 0, 2).unwrap(), "a+%2B%2F");
        assert_eq!(process("a +/", false, 0, 1).unwrap(), "a%20%2B%2F");
        assert_eq!(
            process("https://a/?b=+", false, 0, 0).unwrap(),
            "https://a/?b=+"
        );
        assert_eq!(process("+%2B", true, 0, 1).unwrap(), "++");
        for enc in 0..4 {
            for mode in 0..3 {
                let raw = "中文 +?%";
                assert_eq!(
                    process(&process(raw, false, enc, mode).unwrap(), true, enc, mode).unwrap(),
                    raw
                );
            }
        }
        for bad in ["%1", "%zz", "%FF"] {
            assert!(process(bad, true, 0, 1).is_err());
        }
    }
}
