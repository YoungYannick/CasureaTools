use std::fmt;
use std::ops::BitOr;

// 全局快捷键的纯数据模型，解析、校验和显示不依赖系统 API
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CONTROL: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const SHIFT: Self = Self(4);
    pub const SUPER: Self = Self(8);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[cfg(test)]
    pub fn from_bits(bits: u8) -> Option<Self> {
        (bits & !0x0f == 0).then_some(Self(bits))
    }
}

impl BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Punctuation {
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    Backquote,
}

impl Punctuation {
    pub fn symbol(self) -> char {
        match self {
            Self::Minus => '-',
            Self::Equal => '=',
            Self::BracketLeft => '[',
            Self::BracketRight => ']',
            Self::Backslash => '\\',
            Self::Semicolon => ';',
            Self::Quote => '\'',
            Self::Comma => ',',
            Self::Period => '.',
            Self::Slash => '/',
            Self::Backquote => '`',
        }
    }

    pub fn from_symbol(symbol: char) -> Option<Self> {
        Some(match symbol {
            '-' => Self::Minus,
            '=' => Self::Equal,
            '[' => Self::BracketLeft,
            ']' => Self::BracketRight,
            '\\' => Self::Backslash,
            ';' => Self::Semicolon,
            '\'' => Self::Quote,
            ',' => Self::Comma,
            '.' => Self::Period,
            '/' => Self::Slash,
            '`' => Self::Backquote,
            _ => return None,
        })
    }

    pub fn virtual_key(self) -> u32 {
        match self {
            Self::Minus => 0xbd,
            Self::Equal => 0xbb,
            Self::BracketLeft => 0xdb,
            Self::BracketRight => 0xdd,
            Self::Backslash => 0xdc,
            Self::Semicolon => 0xba,
            Self::Quote => 0xde,
            Self::Comma => 0xbc,
            Self::Period => 0xbe,
            Self::Slash => 0xbf,
            Self::Backquote => 0xc0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Function(u8),
    Letter(u8),
    Digit(u8),
    Punctuation(Punctuation),
    Space,
    Tab,
    Enter,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
}

impl Key {
    pub fn is_function(self) -> bool {
        matches!(self, Self::Function(1..=12))
    }

    pub fn name(self) -> String {
        match self {
            Self::Function(number) => format!("F{number}"),
            Self::Letter(letter) => char::from(letter).to_string(),
            Self::Digit(digit) => char::from(digit).to_string(),
            Self::Punctuation(punctuation) => punctuation.symbol().to_string(),
            Self::Space => "Space".into(),
            Self::Tab => "Tab".into(),
            Self::Enter => "Enter".into(),
            Self::Backspace => "Backspace".into(),
            Self::Delete => "Delete".into(),
            Self::Insert => "Insert".into(),
            Self::Home => "Home".into(),
            Self::End => "End".into(),
            Self::PageUp => "PageUp".into(),
            Self::PageDown => "PageDown".into(),
            Self::Up => "Up".into(),
            Self::Down => "Down".into(),
            Self::Left => "Left".into(),
            Self::Right => "Right".into(),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let upper = text.to_ascii_uppercase();
        if let Some(number) = upper.strip_prefix('F')
            && let Ok(number) = number.parse::<u8>()
            && (1..=12).contains(&number)
            && number.to_string() == upper[1..]
        {
            return Some(Self::Function(number));
        }
        let mut chars = text.chars();
        if let (Some(symbol), None) = (chars.next(), chars.next()) {
            if symbol.is_ascii_alphabetic() {
                return Some(Self::Letter(symbol.to_ascii_uppercase() as u8));
            }
            if symbol.is_ascii_digit() {
                return Some(Self::Digit(symbol as u8));
            }
            if let Some(punctuation) = Punctuation::from_symbol(symbol) {
                return Some(Self::Punctuation(punctuation));
            }
        }
        Some(match upper.as_str() {
            "SPACE" => Self::Space,
            "TAB" => Self::Tab,
            "ENTER" => Self::Enter,
            "BACKSPACE" => Self::Backspace,
            "DELETE" => Self::Delete,
            "INSERT" => Self::Insert,
            "HOME" => Self::Home,
            "END" => Self::End,
            "PAGEUP" => Self::PageUp,
            "PAGEDOWN" => Self::PageDown,
            "UP" => Self::Up,
            "DOWN" => Self::Down,
            "LEFT" => Self::Left,
            "RIGHT" => Self::Right,
            _ => return None,
        })
    }

    pub fn virtual_key(self) -> u32 {
        match self {
            Self::Function(number) => 0x70 + u32::from(number - 1),
            Self::Letter(letter) => u32::from(letter),
            Self::Digit(digit) => u32::from(digit),
            Self::Punctuation(punctuation) => punctuation.virtual_key(),
            Self::Space => 0x20,
            Self::Tab => 0x09,
            Self::Enter => 0x0d,
            Self::Backspace => 0x08,
            Self::Delete => 0x2e,
            Self::Insert => 0x2d,
            Self::Home => 0x24,
            Self::End => 0x23,
            Self::PageUp => 0x21,
            Self::PageDown => 0x22,
            Self::Up => 0x26,
            Self::Down => 0x28,
            Self::Left => 0x25,
            Self::Right => 0x27,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyError {
    Invalid,
    Conflict,
    Unsupported,
    Failed,
}

impl HotkeyError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Invalid => "hotkey.invalid",
            Self::Conflict => "hotkey.conflict",
            Self::Unsupported => "hotkey.unsupported",
            Self::Failed => "hotkey.failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Hotkey {
    // 裸 F1 至 F12 可直接使用，其他按键必须至少包含一个修饰键
    pub fn new(modifiers: Modifiers, key: Key) -> Result<Self, HotkeyError> {
        if modifiers.is_empty() && !key.is_function() {
            return Err(HotkeyError::Invalid);
        }
        Ok(Self { modifiers, key })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut parts = text.split('+');
        let key = Key::parse(parts.next_back()?)?;
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            let modifier = match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Modifiers::CONTROL,
                "alt" => Modifiers::ALT,
                "shift" => Modifiers::SHIFT,
                "win" | "super" | "meta" => Modifiers::SUPER,
                _ => return None,
            };
            if modifiers.contains(modifier) {
                return None;
            }
            modifiers = modifiers | modifier;
        }
        Self::new(modifiers, key).ok()
    }

    pub fn display(self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.modifiers.contains(Modifiers::CONTROL) {
            parts.push("Ctrl".to_owned());
        }
        if self.modifiers.contains(Modifiers::ALT) {
            parts.push("Alt".to_owned());
        }
        if self.modifiers.contains(Modifiers::SHIFT) {
            parts.push("Shift".to_owned());
        }
        if self.modifiers.contains(Modifiers::SUPER) {
            parts.push("Win".to_owned());
        }
        parts.push(self.key.name());
        parts.join("+")
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_canonical_combinations() {
        for (text, canonical) in [
            ("F8", "F8"),
            ("f12", "F12"),
            ("Ctrl+Shift+C", "Ctrl+Shift+C"),
            ("shift+ctrl+c", "Ctrl+Shift+C"),
            ("Ctrl+Alt+Shift+Win+F1", "Ctrl+Alt+Shift+Win+F1"),
            ("Ctrl+-", "Ctrl+-"),
            ("Alt+Space", "Alt+Space"),
            ("Ctrl+PageUp", "Ctrl+PageUp"),
            ("Win+.", "Win+."),
        ] {
            let hotkey = Hotkey::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(hotkey.display(), canonical, "{text}");
            assert_eq!(Hotkey::parse(canonical), Some(hotkey));
        }
    }

    #[test]
    fn rejects_bare_non_function_keys_and_invalid_syntax() {
        for text in [
            "",
            "A",
            "1",
            "-",
            "Space",
            "Ctrl+",
            "Ctrl+Ctrl+C",
            "Ctrl+Shift+Shift+A",
            "Ctrl+Esc",
            "Ctrl+Foo",
            "F13",
            "F0",
            "F01",
            "Ctrl+Alt+",
            "Ctrl++A",
        ] {
            assert!(Hotkey::parse(text).is_none(), "{text}");
        }
        assert_eq!(
            Hotkey::new(Modifiers::NONE, Key::Letter(b'C')),
            Err(HotkeyError::Invalid)
        );
        assert_eq!(
            Hotkey::new(Modifiers::NONE, Key::Function(8)),
            Ok(Hotkey {
                modifiers: Modifiers::NONE,
                key: Key::Function(8)
            })
        );
    }

    #[test]
    fn maps_keys_to_windows_virtual_keys() {
        assert_eq!(Key::Function(1).virtual_key(), 0x70);
        assert_eq!(Key::Function(12).virtual_key(), 0x7b);
        assert_eq!(Key::Letter(b'C').virtual_key(), 0x43);
        assert_eq!(Key::Digit(b'0').virtual_key(), 0x30);
        assert_eq!(Key::Punctuation(Punctuation::Minus).virtual_key(), 0xbd);
        assert_eq!(Key::Space.virtual_key(), 0x20);
        assert_eq!(Key::PageDown.virtual_key(), 0x22);
        assert_eq!(Modifiers::from_bits(0x0f), Some(Modifiers(0x0f)));
        assert_eq!(Modifiers::from_bits(0x10), None);
    }
}
