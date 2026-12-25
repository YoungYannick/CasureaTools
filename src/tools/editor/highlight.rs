use slint::{Color, StyledText};
use std::fmt::Write;
use std::ops::Range;

// 识别当前映射项的键，字符串内部与网址里的冒号不应被识别为分隔符
pub(super) fn key_prefix(line: &str) -> &str {
    let body = line.trim_start_matches([' ', '\t', '{', '[', '-']);
    let rest = if let Some(delimiter @ ('"' | '\'')) = body.chars().next() {
        let mut escaped = false;
        let mut closing = None;
        for (i, ch) in body.char_indices().skip(1) {
            if !escaped && ch == delimiter {
                closing = Some(i + 1);
                break;
            }
            escaped = !escaped && ch == '\\';
        }
        let Some(end) = closing else { return "" };
        body[end..].trim_start()
    } else {
        if body.starts_with('#') {
            return "";
        }
        let Some(colon) = body.find(':') else {
            return "";
        };
        if colon == 0
            || body[..colon].contains(['{', '}', '[', ']', ','])
            || body[colon + 1..].starts_with(|ch: char| !ch.is_whitespace())
        {
            return "";
        }
        &body[colon..]
    };
    if !rest.starts_with(':') {
        return "";
    }
    &line[..line.len() - rest.len()]
}

// 只记录键在原文中的字节范围，不为每个键复制前面所有内容
pub(super) fn inline_keys(line: &str) -> Vec<Range<usize>> {
    const MAX_INLINE_BYTES: usize = 1024;
    const MAX_KEYS: usize = 24;
    if line.len() > MAX_INLINE_BYTES || !line.contains([',', '{']) {
        return Vec::new();
    }
    let mut keys = Vec::new();
    let mut quote = None;
    let mut chars = line.char_indices().peekable();
    let mut start = Some(0);
    while let Some((offset, ch)) = chars.next() {
        if let Some(pos) = start.take() {
            let body = line[pos..].trim_start_matches([' ', '\t', '-']);
            if !body.starts_with(['{', '[']) {
                let key = key_prefix(body).trim_end();
                if !key.is_empty() {
                    let begin = line.len() - body.len();
                    keys.push(begin..begin + key.len());
                    if keys.len() == MAX_KEYS {
                        break;
                    }
                }
            }
        }
        match (quote, ch) {
            (Some('"'), '\\') => {
                chars.next();
            }
            (Some('\''), '\'') if chars.next_if(|(_, c)| *c == '\'').is_some() => (),
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '{' | ',') => start = Some(offset + 1),
            (None, '#') if offset == 0 || line[..offset].ends_with(char::is_whitespace) => break,
            _ => (),
        }
    }
    keys
}

// 将用户输入作为字面值处理，保留首尾空白，避免把文档中的标记解释为样式或链接
fn literal(markup: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_ascii_punctuation() || c.is_ascii_whitespace() {
            let _ = write!(markup, "&#{};", c as u32);
        } else {
            markup.push(c);
        }
    }
}

pub(super) fn highlight(line: &str, ink: Color) -> StyledText {
    let plain = || StyledText::from_plain_text(line);
    if line.len() > 4096 {
        return plain();
    }
    let mut keys = inline_keys(line);
    if keys.is_empty() {
        let key = key_prefix(line);
        if key.is_empty() {
            return plain();
        }
        keys.push(0..key.len());
    }
    let mut markup = String::new();
    let mut start = 0;
    for key in keys {
        literal(&mut markup, &line[start..key.start]);
        let _ = write!(
            markup,
            "<font color=\"#{:06x}\">**",
            ink.as_argb_encoded() & 0xffffff
        );
        literal(&mut markup, &line[key.clone()]);
        markup.push_str("**</font>");
        start = key.end;
    }
    literal(&mut markup, &line[start..]);
    StyledText::from_markdown(&markup).unwrap_or_else(|_| plain())
}
