use std::fmt::Write;

#[derive(Clone)]
pub(super) enum Style {
    Strong,
    Emphasis,
    Strike,
    Underline,
    Code,
    Link(String),
}

#[derive(Clone)]
pub(super) enum ActiveStyle {
    Markdown(Style),
    Html { tag: String, style: Style },
}

impl ActiveStyle {
    pub(super) fn style(&self) -> &Style {
        match self {
            Self::Markdown(style) | Self::Html { style, .. } => style,
        }
    }
}

#[derive(Default)]
pub(super) struct Inline {
    pub(super) text: String,
    pub(super) markup: String,
    pub(super) link: String,
}

impl Inline {
    pub(super) fn literal(&mut self, value: &str) {
        self.text.push_str(value);
        escape(&mut self.markup, value);
    }

    pub(super) fn code(&mut self, value: &str) {
        self.text.push_str(value);
        let ticks = value
            .split(|character| character != '`')
            .map(str::len)
            .max()
            .unwrap_or(0);
        let delimiter = "`".repeat(ticks + 1);
        self.markup.push_str(&delimiter);
        let pad = value.starts_with('`')
            || value.ends_with('`')
            || (value.starts_with(' ') && value.ends_with(' ') && !value.trim().is_empty());
        if pad {
            self.markup.push(' ');
        }
        self.markup.push_str(value);
        if pad {
            self.markup.push(' ');
        }
        self.markup.push_str(&delimiter);
    }

    pub(super) fn style(&mut self, style: &Style) {
        match style {
            Style::Strong => self.markup.push_str("**"),
            Style::Emphasis => self.markup.push('*'),
            Style::Strike => self.markup.push_str("~~"),
            Style::Underline => self.markup.push_str("<u>"),
            Style::Code => self.markup.push('`'),
            Style::Link(_) => self.markup.push('['),
        }
    }

    pub(super) fn close(&mut self, style: &Style) {
        match style {
            Style::Strong => self.markup.push_str("**"),
            Style::Emphasis => self.markup.push('*'),
            Style::Strike => self.markup.push_str("~~"),
            Style::Underline => self.markup.push_str("</u>"),
            Style::Code => self.markup.push('`'),
            Style::Link(destination) => {
                if self.link.is_empty() {
                    self.link = destination.clone();
                }
                self.markup.push_str("](<");
                destination_markup(&mut self.markup, destination);
                self.markup.push_str(">)");
            }
        }
    }
}

pub(super) fn plain_markup(value: &str) -> String {
    let mut markup = String::with_capacity(value.len());
    escape(&mut markup, value);
    markup
}

fn escape(markup: &mut String, value: &str) {
    for character in value.chars() {
        if character.is_ascii_punctuation()
            || character.is_ascii_whitespace()
            || character == '\u{e541}'
        {
            // String 的 fmt::Write 实现不会返回错误
            let _ = write!(markup, "&#{};", u32::from(character));
        } else {
            markup.push(character);
        }
    }
}

fn destination_markup(markup: &mut String, destination: &str) {
    for character in destination.chars() {
        match character {
            '<' => markup.push_str("%3C"),
            '>' => markup.push_str("%3E"),
            '\\' => markup.push_str("%5C"),
            ' ' => markup.push_str("%20"),
            '&' => markup.push_str("&amp;"),
            character if character.is_ascii_control() => {
                let _ = write!(markup, "%{:02X}", u32::from(character));
            }
            _ => markup.push(character),
        }
    }
}

pub(super) fn slug(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            result.push(character);
        } else if character.is_whitespace() && !result.ends_with('-') {
            result.push('-');
        }
    }
    let result = result.trim_matches('-');
    if result.is_empty() {
        "section".to_owned()
    } else {
        result.to_owned()
    }
}
