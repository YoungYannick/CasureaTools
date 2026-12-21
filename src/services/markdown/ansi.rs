const MAX_SGR_PARAMETERS: usize = 32;
const MAX_SEGMENTS: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct AnsiSpan {
    pub text: String,
    pub foreground: Option<[u8; 3]>,
    pub background: Option<[u8; 3]>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    pub hidden: bool,
    pub strike: bool,
    pub overline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct State {
    foreground: Option<[u8; 3]>,
    background: Option<[u8; 3]>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
    hidden: bool,
    strike: bool,
    overline: bool,
}

#[derive(Default)]
struct Line {
    spans: Vec<AnsiSpan>,
}

impl Line {
    fn push(&mut self, text: &str, state: State) -> bool {
        if text.is_empty() {
            return true;
        }
        if let Some(last) = self.spans.last_mut()
            && span_state(last) == state
        {
            last.text.push_str(text);
            return true;
        }
        if self.spans.len() >= MAX_SEGMENTS {
            return false;
        }
        self.spans.push(AnsiSpan {
            text: text.to_owned(),
            foreground: state.foreground,
            background: state.background,
            bold: state.bold,
            dim: state.dim,
            italic: state.italic,
            underline: state.underline,
            inverse: state.inverse,
            hidden: state.hidden,
            strike: state.strike,
            overline: state.overline,
        });
        true
    }
}

fn span_state(span: &AnsiSpan) -> State {
    State {
        foreground: span.foreground,
        background: span.background,
        bold: span.bold,
        dim: span.dim,
        italic: span.italic,
        underline: span.underline,
        inverse: span.inverse,
        hidden: span.hidden,
        strike: span.strike,
        overline: span.overline,
    }
}

/// 将 SGR 文本转换为静态样式片段，未知或非 SGR 控制序列只作为可检查文本保留
pub(super) fn parse(source: &str) -> Result<Vec<Vec<AnsiSpan>>, ()> {
    let mut lines = vec![Line::default()];
    let mut state = State::default();
    let mut plain = String::new();
    let mut index = 0;
    let mut segments = 0;

    let flush = |plain: &mut String, lines: &mut [Line], state: State| -> Result<(), ()> {
        let line = lines.last_mut().ok_or(())?;
        if !plain.is_empty() {
            if !line.push(plain, state) {
                return Err(());
            }
            *plain = String::new();
        }
        Ok(())
    };

    while index < source.len() {
        let remainder = &source[index..];
        let marker = if remainder.starts_with('\u{1b}') {
            Some(("\\x1b", 1))
        } else if remainder.starts_with("\\x1b") {
            Some(("\\x1b", 4))
        } else {
            None
        };
        let Some((display, marker_len)) = marker else {
            let character = remainder.chars().next().ok_or(())?;
            index += character.len_utf8();
            if character == '\n' {
                flush(&mut plain, &mut lines, state)?;
                if lines.len() >= MAX_SEGMENTS {
                    return Err(());
                }
                lines.push(Line::default());
            } else if character == '\r' {
                if !remainder.starts_with("\r\n") {
                    flush(&mut plain, &mut lines, state)?;
                    if lines.len() >= MAX_SEGMENTS {
                        return Err(());
                    }
                    lines.push(Line::default());
                }
            } else if character.is_control() && character != '\t' {
                plain.push_str(&format!("\\u{{{:x}}}", character as u32));
            } else {
                plain.push(character);
            }
            continue;
        };

        let after = index + marker_len;
        if !source[after..].starts_with('[') {
            index += marker_len;
            plain.push_str(display);
            continue;
        }
        let parameter_start = after + 1;
        let mut end = parameter_start;
        let bytes = source.as_bytes();
        while end < source.len()
            && bytes[end].is_ascii()
            && !(0x40..=0x7e).contains(&bytes[end])
            && end - parameter_start <= 64
        {
            end += 1;
        }
        if end >= source.len() || !bytes[end].is_ascii() {
            index += marker_len;
            plain.push_str(display);
            continue;
        }
        let final_byte = bytes[end];
        let original = &source[index..=end];
        index = end + 1;
        if final_byte != b'm' {
            flush(&mut plain, &mut lines, state)?;
            let line = lines.last_mut().ok_or(())?;
            let visible = original.replacen('\u{1b}', "\\x1b", 1);
            if !line.push(&visible, state) {
                return Err(());
            }
            continue;
        }
        let parameters = &source[parameter_start..end];
        let Some(next) = parse_sgr(parameters, state) else {
            plain.push_str(&original.replacen('\u{1b}', "\\x1b", 1));
            continue;
        };
        flush(&mut plain, &mut lines, state)?;
        state = next;
        segments += 1;
        if segments > MAX_SEGMENTS {
            return Err(());
        }
    }
    flush(&mut plain, &mut lines, state)?;
    if lines.len() > 1 && lines.last().is_some_and(|line| line.spans.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    Ok(lines.into_iter().map(|line| line.spans).collect())
}

fn parse_sgr(parameters: &str, mut state: State) -> Option<State> {
    if parameters.len() > MAX_SGR_PARAMETERS * 4
        || parameters
            .bytes()
            .any(|byte| !byte.is_ascii_digit() && byte != b';')
    {
        return None;
    }
    let parameters = if parameters.is_empty() {
        vec![0]
    } else {
        parameters
            .split(';')
            .map(|value| value.parse::<u16>().ok())
            .collect::<Option<Vec<_>>>()?
    };
    if parameters.len() > MAX_SGR_PARAMETERS {
        return None;
    }
    let mut index = 0;
    while index < parameters.len() {
        let code = parameters[index];
        index += 1;
        match code {
            0 => state = State::default(),
            1 => state.bold = true,
            2 => state.dim = true,
            3 => state.italic = true,
            4 => state.underline = true,
            5 | 6 => {}
            7 => state.inverse = true,
            8 => state.hidden = true,
            9 => state.strike = true,
            22 => {
                state.bold = false;
                state.dim = false;
            }
            23 => state.italic = false,
            24 => state.underline = false,
            27 => state.inverse = false,
            28 => state.hidden = false,
            29 => state.strike = false,
            30..=37 => state.foreground = Some(STANDARD[(code - 30) as usize]),
            38 | 48 => {
                let foreground = code == 38;
                let mode = *parameters.get(index)?;
                index += 1;
                let color = match mode {
                    5 => {
                        let value = *parameters.get(index)?;
                        index += 1;
                        if value > 255 {
                            return None;
                        }
                        indexed(value as u8)?
                    }
                    2 => {
                        let red = *parameters.get(index)?;
                        let green = *parameters.get(index + 1)?;
                        let blue = *parameters.get(index + 2)?;
                        index += 3;
                        if red > 255 || green > 255 || blue > 255 {
                            return None;
                        }
                        [red as u8, green as u8, blue as u8]
                    }
                    _ => return None,
                };
                if foreground {
                    state.foreground = Some(color);
                } else {
                    state.background = Some(color);
                }
            }
            39 => state.foreground = None,
            40..=47 => state.background = Some(STANDARD[(code - 40) as usize]),
            49 => state.background = None,
            53 => state.overline = true,
            55 => state.overline = false,
            90..=97 => state.foreground = Some(BRIGHT[(code - 90) as usize]),
            100..=107 => state.background = Some(BRIGHT[(code - 100) as usize]),
            _ => return None,
        }
    }
    Some(state)
}

const STANDARD: [[u8; 3]; 8] = [
    [0, 0, 0],
    [205, 49, 49],
    [13, 188, 121],
    [229, 229, 16],
    [36, 114, 200],
    [188, 63, 188],
    [17, 168, 205],
    [229, 229, 229],
];

const BRIGHT: [[u8; 3]; 8] = [
    [102, 102, 102],
    [241, 76, 76],
    [35, 209, 139],
    [245, 245, 67],
    [59, 142, 234],
    [214, 112, 214],
    [41, 184, 219],
    [255, 255, 255],
];

fn indexed(value: u8) -> Option<[u8; 3]> {
    if value < 16 {
        return Some(if value < 8 {
            STANDARD[value as usize]
        } else {
            BRIGHT[(value - 8) as usize]
        });
    }
    if value < 232 {
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        let value = value - 16;
        return Some([
            LEVELS[(value / 36) as usize],
            LEVELS[((value / 6) % 6) as usize],
            LEVELS[(value % 6) as usize],
        ]);
    }
    let level = 8 + (value - 232) * 10;
    Some([level, level, level])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Vec<AnsiSpan>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|span| span.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn parses_actual_and_literal_escape_without_changing_the_visible_text() {
        let actual = "\u{1b}[1;38;5;141m粗体\u{1b}[0m普通";
        let literal = "\\x1b[1;38;5;141m粗体\\x1b[0m普通";
        for source in [actual, literal] {
            let lines = parse(source).unwrap();
            assert_eq!(text(&lines), ["粗体普通"]);
            let first = &lines[0][0];
            assert!(first.bold);
            assert_eq!(first.foreground, Some([175, 135, 255]));
            assert!(!lines[0][1].bold);
            assert_eq!(lines[0][1].foreground, None);
        }
    }

    #[test]
    fn colors_styles_and_static_blink_handling_are_bounded() {
        let lines = parse(
            "\\x1b[2;3;4;7;8;9;53;38;2;1;2;3;48;5;196;5;6m样式\\x1b[22;23;24;27;28;29;39;49;55m恢复",
        )
        .unwrap();
        let styled = &lines[0][0];
        assert!(styled.dim && styled.italic && styled.underline && styled.inverse);
        assert!(styled.hidden && styled.strike && styled.overline);
        assert_eq!(styled.foreground, Some([1, 2, 3]));
        assert_eq!(styled.background, Some([255, 0, 0]));
        let plain = &lines[0][1];
        assert!(!plain.bold && !plain.dim && !plain.italic && !plain.underline);
        assert!(!plain.inverse && !plain.hidden && !plain.strike && !plain.overline);
    }

    #[test]
    fn unsupported_and_cursor_sequences_remain_visible() {
        let lines = parse("a\\x1b[2Jb\\x1b[99mc\\x1b[31").unwrap();
        assert_eq!(text(&lines), ["a\\x1b[2Jb\\x1b[99mc\\x1b[31"]);
        assert_eq!(lines[0].len(), 1);
        let actual = parse("a\u{1b}[99mb\u{1b}[31").unwrap();
        assert_eq!(text(&actual), ["a\\x1b[99mb\\x1b[31"]);
    }

    #[test]
    fn palette_contains_standard_bright_indexed_and_grayscale_values() {
        let lines =
            parse("\\x1b[31;41mA\\x1b[91;101mB\\x1b[38;5;16;48;5;232mC\\x1b[38;5;255mD").unwrap();
        assert_eq!(lines[0][0].foreground, Some([205, 49, 49]));
        assert_eq!(lines[0][1].foreground, Some([241, 76, 76]));
        assert_eq!(lines[0][2].foreground, Some([0, 0, 0]));
        assert_eq!(lines[0][2].background, Some([8, 8, 8]));
        assert_eq!(lines[0][3].foreground, Some([238, 238, 238]));
    }
}
