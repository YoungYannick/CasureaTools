use crate::{ChangeCell, ChangeKind, ChangeLine, ChangeTableRow};
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd, TextMergeStream,
};
use slint::{ModelRc, StyledText, VecModel};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone)]
enum InlineStyle {
    Strong,
    Emphasis,
    Strike,
    Link(String),
}

impl InlineStyle {
    fn open(&self, markup: &mut String) {
        markup.push_str(match self {
            Self::Strong => "**",
            Self::Emphasis => "*",
            Self::Strike => "~~",
            Self::Link(_) => "[",
        });
    }

    fn close(&self, markup: &mut String) {
        match self {
            Self::Strong => markup.push_str("**"),
            Self::Emphasis => markup.push('*'),
            Self::Strike => markup.push_str("~~"),
            Self::Link(destination) => {
                markup.push_str("](<");
                destination_markup(markup, destination);
                markup.push_str(">)");
            }
        }
    }
}

#[derive(Default)]
struct Inline {
    text: String,
    markup: String,
}

impl Inline {
    fn literal(&mut self, value: &str) {
        self.text.push_str(value);
        escape(&mut self.markup, value);
    }

    fn code(&mut self, value: &str) {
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

    fn styled(&self, styles: &[InlineStyle], strong: bool) -> StyledText {
        let mut markup = self.markup.clone();
        for style in styles.iter().rev() {
            style.close(&mut markup);
        }
        if strong && !self.text.is_empty() {
            markup = format!("__{markup}__");
        }
        StyledText::from_markdown(&markup)
            .unwrap_or_else(|_| StyledText::from_plain_text(&self.text))
    }
}

// 将原文标点转换为字符实体，避免第二次行内解析把转义文字重新识别为语法
fn escape(markup: &mut String, value: &str) {
    for character in value.chars() {
        if character.is_ascii_punctuation() || character.is_whitespace() || character == '\u{e541}'
        {
            write!(markup, "&#{};", u32::from(character)).unwrap();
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
                write!(markup, "%{:02X}", u32::from(character)).unwrap();
            }
            _ => markup.push(character),
        }
    }
}

fn slug(value: &str) -> String {
    let mut result = String::new();
    for character in value.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            result.push(character);
        } else if character.is_whitespace() && !result.ends_with('-') {
            result.push('-');
        }
    }
    result.trim_matches('-').to_owned()
}

struct Item {
    marker: String,
    used: bool,
}

struct Footnote {
    marker: String,
    anchor: String,
    used: bool,
}

struct Block {
    line: ChangeLine,
    inline: Inline,
}

struct Table {
    line: ChangeLine,
    alignments: Vec<Alignment>,
    rows: Vec<ChangeTableRow>,
    cells: Vec<ChangeCell>,
    header: bool,
}

struct Image {
    destination: String,
    alt: String,
    inline: bool,
    depth: usize,
}

#[derive(Default)]
struct Document {
    lines: Vec<ChangeLine>,
    block: Option<Block>,
    styles: Vec<InlineStyle>,
    lists: Vec<Option<u64>>,
    items: Vec<Item>,
    quote_depth: i32,
    footnote: Option<Footnote>,
    footnotes: HashMap<String, usize>,
    headings: HashMap<String, usize>,
    table: Option<Table>,
    image: Option<Image>,
}

impl Document {
    fn line(&mut self, kind: ChangeKind) -> ChangeLine {
        let mut line = ChangeLine {
            kind,
            indent: self.lists.len().saturating_sub(1) as i32,
            quote_depth: self.quote_depth,
            ..Default::default()
        };
        if let Some(item) = self.items.last_mut() {
            if !item.used {
                line.marker = item.marker.clone().into();
                item.used = true;
            } else {
                line.marker = " ".into();
            }
        }
        if let Some(footnote) = self.footnote.as_mut()
            && !footnote.used
        {
            line.marker = footnote.marker.clone().into();
            line.anchor = footnote.anchor.clone().into();
            footnote.used = true;
        }
        line
    }

    fn start(&mut self, kind: ChangeKind) {
        let line = self.line(kind);
        let mut inline = Inline::default();
        for style in &self.styles {
            style.open(&mut inline.markup);
        }
        self.block = Some(Block { line, inline });
    }

    fn inline(&mut self) -> &mut Inline {
        if self.block.is_none() {
            self.start(if self.items.is_empty() {
                ChangeKind::Body
            } else {
                ChangeKind::Bullet
            });
        }
        &mut self.block.as_mut().unwrap().inline
    }

    fn finish_block(&mut self) -> Option<ChangeLine> {
        let Block { mut line, inline } = self.block.take()?;
        if inline.text.is_empty() && line.kind != ChangeKind::Code {
            return None;
        }
        line.text = inline.text.clone().into();
        line.styled = if line.kind == ChangeKind::Code {
            StyledText::from_plain_text(&inline.text)
        } else {
            let strong = matches!(line.kind, ChangeKind::Version | ChangeKind::Heading)
                || self.table.as_ref().is_some_and(|table| table.header);
            inline.styled(&self.styles, strong)
        };
        if matches!(line.kind, ChangeKind::Version | ChangeKind::Heading) && line.anchor.is_empty()
        {
            let base = slug(&inline.text);
            let count = self.headings.entry(base.clone()).or_default();
            line.anchor = if *count == 0 {
                base
            } else {
                format!("{base}-{count}")
            }
            .into();
            *count += 1;
        }
        Some(line)
    }

    fn flush(&mut self) {
        if let Some(line) = self.finish_block() {
            self.lines.push(line);
        }
    }

    fn open_style(&mut self, style: InlineStyle) {
        if let Some(block) = self.block.as_mut() {
            style.open(&mut block.inline.markup);
        }
        self.styles.push(style);
    }

    fn close_style(&mut self) {
        if let Some(style) = self.styles.pop()
            && let Some(block) = self.block.as_mut()
        {
            style.close(&mut block.inline.markup);
        }
    }

    fn footnote_link(&mut self, label: &str) {
        let number = self.footnotes.get(label).copied().unwrap_or(1);
        self.open_style(InlineStyle::Link(format!("#fn-{number}")));
        self.inline().literal(&format!("[{number}]"));
        self.close_style();
    }

    fn text(&mut self, value: &str) {
        if let Some(image) = self.image.as_mut() {
            image.alt.push_str(value);
        } else if self
            .block
            .as_ref()
            .is_some_and(|block| block.line.kind == ChangeKind::Code)
        {
            self.inline().text.push_str(value);
        } else if self
            .styles
            .iter()
            .any(|style| matches!(style, InlineStyle::Link(_)))
        {
            self.inline().literal(value);
        } else {
            self.autolink(value);
        }
    }

    // 裸露的网址与 CommonMark 的尖括号自动链接使用相同的点击行为
    fn autolink(&mut self, value: &str) {
        let mut cursor = 0;
        let mut literal = 0;
        while cursor < value.len() {
            let rest = &value[cursor..];
            let boundary = cursor == 0
                || value[..cursor]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_alphanumeric());
            let prefix = if boundary && rest.starts_with("https://") {
                8
            } else if boundary && rest.starts_with("http://") {
                7
            } else if boundary && rest.starts_with("www.") {
                4
            } else {
                0
            };
            if prefix == 0 {
                cursor += rest.chars().next().unwrap().len_utf8();
                continue;
            }
            let mut end = cursor
                + rest
                    .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
                    .unwrap_or(rest.len());
            while end > cursor {
                let candidate = &value[cursor..end];
                let tail = candidate.chars().next_back().unwrap();
                let unbalanced =
                    tail == ')' && candidate.matches(')').count() > candidate.matches('(').count();
                if matches!(tail, '.' | ',' | ':' | ';' | '!' | '?') || unbalanced {
                    end -= tail.len_utf8();
                } else {
                    break;
                }
            }
            if end <= cursor + prefix {
                cursor += prefix;
                continue;
            }
            self.inline().literal(&value[literal..cursor]);
            let label = &value[cursor..end];
            self.open_style(InlineStyle::Link(if prefix == 4 {
                format!("https://{label}")
            } else {
                label.to_owned()
            }));
            self.inline().literal(label);
            self.close_style();
            cursor = end;
            literal = end;
        }
        self.inline().literal(&value[literal..]);
    }

    fn event(&mut self, event: Event<'_>) {
        if self.image.is_some() {
            match event {
                Event::Start(Tag::Image { .. }) => self.image.as_mut().unwrap().depth += 1,
                Event::End(TagEnd::Image) if self.image.as_ref().unwrap().depth > 1 => {
                    self.image.as_mut().unwrap().depth -= 1;
                }
                Event::End(TagEnd::Image) => {
                    let image = self.image.take().unwrap();
                    if image.inline {
                        let label = if image.alt.is_empty() {
                            image.destination.as_str()
                        } else {
                            &image.alt
                        }
                        .to_owned();
                        let linked = self
                            .styles
                            .iter()
                            .any(|style| matches!(style, InlineStyle::Link(_)));
                        if !linked {
                            self.open_style(InlineStyle::Link(image.destination));
                        }
                        self.inline().literal(&label);
                        if !linked {
                            self.close_style();
                        }
                    } else {
                        let mut line = self.line(ChangeKind::Image);
                        line.text = image.alt.clone().into();
                        line.destination = image.destination.into();
                        line.image_link = self
                            .styles
                            .iter()
                            .rev()
                            .find_map(|style| {
                                if let InlineStyle::Link(destination) = style {
                                    Some(destination.clone().into())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_default();
                        let destination = if line.image_link.is_empty() {
                            line.destination.as_str()
                        } else {
                            line.image_link.as_str()
                        };
                        let label = if image.alt.is_empty() {
                            destination
                        } else {
                            &image.alt
                        };
                        let mut fallback = Inline::default();
                        let style = InlineStyle::Link(destination.into());
                        style.open(&mut fallback.markup);
                        fallback.literal(label);
                        style.close(&mut fallback.markup);
                        line.styled = fallback.styled(&[], false);
                        self.lines.push(line);
                    }
                }
                Event::Text(value) | Event::Code(value) => {
                    self.image.as_mut().unwrap().alt.push_str(&value)
                }
                Event::SoftBreak | Event::HardBreak => self.image.as_mut().unwrap().alt.push(' '),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(Tag::Paragraph) => self.flush(),
            Event::End(TagEnd::Paragraph) => self.flush(),
            Event::Start(Tag::Heading { level, id, .. }) => {
                self.flush();
                self.start(if level == pulldown_cmark::HeadingLevel::H1 {
                    ChangeKind::Version
                } else {
                    ChangeKind::Heading
                });
                let line = &mut self.block.as_mut().unwrap().line;
                line.level = level as i32;
                line.anchor = id.map(|value| value.to_string()).unwrap_or_default().into();
            }
            Event::End(TagEnd::Heading(_)) => self.flush(),
            Event::Start(Tag::List(number)) => {
                self.flush();
                if self.items.last().is_some_and(|item| !item.used) {
                    let line = self.line(ChangeKind::Bullet);
                    self.lines.push(line);
                }
                self.lists.push(number);
            }
            Event::End(TagEnd::List(_)) => {
                self.flush();
                self.lists.pop();
            }
            Event::Start(Tag::Item) => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number = number.saturating_add(1);
                        marker
                    }
                    _ => "•".into(),
                };
                self.items.push(Item {
                    marker,
                    used: false,
                });
            }
            Event::End(TagEnd::Item) => {
                self.flush();
                if self.items.last().is_some_and(|item| !item.used) {
                    let line = self.line(ChangeKind::Bullet);
                    self.lines.push(line);
                }
                self.items.pop();
            }
            Event::TaskListMarker(checked) => {
                let marker = if checked { "☑" } else { "☐" };
                if let Some(item) = self.items.last_mut() {
                    item.marker = marker.into();
                }
                if let Some(block) = self.block.as_mut() {
                    block.line.marker = marker.into();
                }
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                self.flush();
                self.quote_depth += 1;
                if let Some(kind) = kind {
                    self.open_style(InlineStyle::Strong);
                    self.inline().literal(&format!("{kind:?}").to_uppercase());
                    self.close_style();
                    self.flush();
                }
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                self.flush();
                self.start(ChangeKind::Code);
                if let CodeBlockKind::Fenced(info) = kind {
                    self.block.as_mut().unwrap().line.language =
                        info.split_whitespace().next().unwrap_or_default().into();
                }
            }
            Event::End(TagEnd::CodeBlock) => self.flush(),
            Event::Start(Tag::HtmlBlock) => {
                self.flush();
                self.start(ChangeKind::Code);
                self.block.as_mut().unwrap().line.language = "html".into();
            }
            Event::End(TagEnd::HtmlBlock) => self.flush(),
            Event::Html(value) | Event::InlineHtml(value) => self.text(&value),
            Event::Rule => {
                self.flush();
                let line = self.line(ChangeKind::Rule);
                self.lines.push(line);
            }
            Event::Start(Tag::Strong) => self.open_style(InlineStyle::Strong),
            Event::Start(Tag::Emphasis) => self.open_style(InlineStyle::Emphasis),
            Event::Start(Tag::Strikethrough) => self.open_style(InlineStyle::Strike),
            Event::Start(Tag::Link { dest_url, .. }) => {
                self.open_style(InlineStyle::Link(dest_url.to_string()))
            }
            Event::End(
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link,
            ) => self.close_style(),
            Event::Start(Tag::Image { dest_url, .. }) => {
                let inline = self.table.is_some()
                    || self.block.as_ref().is_some_and(|block| {
                        matches!(block.line.kind, ChangeKind::Version | ChangeKind::Heading)
                    });
                if !inline {
                    self.flush();
                }
                self.image = Some(Image {
                    destination: dest_url.to_string(),
                    alt: String::new(),
                    inline,
                    depth: 1,
                });
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                self.flush();
                let number = self.footnotes.get(label.as_ref()).copied().unwrap_or(1);
                self.footnote = Some(Footnote {
                    marker: format!("[{number}]"),
                    anchor: format!("fn-{number}"),
                    used: false,
                });
            }
            Event::End(TagEnd::FootnoteDefinition) => {
                self.flush();
                self.footnote = None;
            }
            Event::FootnoteReference(label) => self.footnote_link(&label),
            Event::Start(Tag::Table(alignments)) => {
                self.flush();
                let line = self.line(ChangeKind::Table);
                self.table = Some(Table {
                    line,
                    alignments,
                    rows: vec![],
                    cells: vec![],
                    header: false,
                });
            }
            Event::Start(Tag::TableHead) => {
                if let Some(table) = self.table.as_mut() {
                    table.header = true;
                    table.cells.clear();
                }
            }
            Event::Start(Tag::TableRow) => {
                if let Some(table) = self.table.as_mut() {
                    table.header = false;
                    table.cells.clear();
                }
            }
            Event::Start(Tag::TableCell) => self.start(ChangeKind::Body),
            Event::End(TagEnd::TableCell) => {
                let line = self.finish_block().unwrap_or_default();
                if let Some(table) = self.table.as_mut() {
                    let alignment = match table.alignments.get(table.cells.len()) {
                        Some(Alignment::Center) => 1,
                        Some(Alignment::Right) => 2,
                        _ => 0,
                    };
                    table.cells.push(ChangeCell {
                        text: line.text,
                        styled: line.styled,
                        alignment,
                    });
                }
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if let Some(table) = self.table.as_mut() {
                    table.rows.push(ChangeTableRow {
                        cells: ModelRc::new(VecModel::from(std::mem::take(&mut table.cells))),
                        header: table.header,
                    });
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(mut table) = self.table.take() {
                    table.line.rows = ModelRc::new(VecModel::from(table.rows));
                    self.lines.push(table.line);
                }
            }
            Event::Text(value) => self.text(&value),
            Event::Code(value) => self.inline().code(&value),
            Event::SoftBreak => self.inline().literal(" "),
            Event::HardBreak => {
                self.inline().text.push('\n');
                self.inline().markup.push_str("  \n");
            }
            Event::InlineMath(value) | Event::DisplayMath(value) => self.inline().literal(&value),
            _ => {}
        }
    }
}

pub(crate) fn parse(markdown: &str) -> Vec<ChangeLine> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_HEADING_ATTRIBUTES;
    let events = TextMergeStream::new(Parser::new_ext(markdown, options)).collect::<Vec<_>>();
    let mut document = Document::default();
    // 先确定引用编号，脚注定义在引用前后都保持同一编号
    for event in &events {
        if let Event::FootnoteReference(label) = event {
            let number = document.footnotes.len() + 1;
            document
                .footnotes
                .entry(label.to_string())
                .or_insert(number);
        }
    }
    for event in &events {
        if let Event::Start(Tag::FootnoteDefinition(label)) = event {
            let number = document.footnotes.len() + 1;
            document
                .footnotes
                .entry(label.to_string())
                .or_insert(number);
        }
    }
    for event in events {
        document.event(event);
    }
    document.flush();
    document.lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    #[test]
    fn thematic_breaks_keep_commonmark_heading_precedence() {
        let lines = parse("before\n\n---\n\nafter\n\n***\n\n___\n\nSetext\n---\n");
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.kind == ChangeKind::Rule)
                .count(),
            3
        );
        assert_eq!(lines.last().unwrap().kind, ChangeKind::Heading);
        assert_eq!(lines.last().unwrap().level, 2);
        assert_eq!(lines.last().unwrap().text, "Setext");
    }

    #[test]
    fn preserves_inline_styles_escapes_links_and_breaks() {
        let lines = parse(
            "**strong** *italic* ~~gone~~ `x < y` [site](https://example.com)  \nnext\nsoft\n\n\\*literal\\* <u>raw</u>",
        );
        assert_eq!(lines[0].text, "strong italic gone x < y site\nnext soft");
        assert_eq!(
            lines[0].styled,
            StyledText::from_markdown(
                "**strong** *italic* ~~gone~~ `x < y` [site](https://example.com)  \nnext soft"
            )
            .unwrap()
        );
        assert_eq!(lines[1].text, "*literal* <u>raw</u>");
        assert_eq!(
            lines[1].styled,
            StyledText::from_plain_text("*literal* <u>raw</u>")
        );
    }

    #[test]
    fn nested_lists_tasks_quotes_and_code_keep_structure() {
        let lines = parse(
            "3. first\n   - [x] child\n   - [ ] waiting\n4. second\n\n> quote\n>\n> > nested\n\n```rust\n  let x = 1;\n\n    x\n```\n",
        );
        assert_eq!(lines[0].marker, "3.");
        assert_eq!(lines[1].marker, "☑");
        assert_eq!(lines[1].indent, 1);
        assert_eq!(lines[2].marker, "☐");
        assert_eq!(lines[3].marker, "4.");
        assert_eq!(lines[4].quote_depth, 1);
        assert_eq!(lines[5].quote_depth, 2);
        let code = lines.last().unwrap();
        assert_eq!(code.kind, ChangeKind::Code);
        assert_eq!(code.language, "rust");
        assert_eq!(code.text, "  let x = 1;\n\n    x\n");
    }

    #[test]
    fn tables_preserve_alignment_empty_cells_and_inline_styles() {
        let lines =
            parse("| left | center | right |\n| :--- | :---: | ---: |\n| **bold** | | `code` |\n");
        let table = &lines[0];
        assert_eq!(table.kind, ChangeKind::Table);
        assert_eq!(table.rows.row_count(), 2);
        assert!(table.rows.row_data(0).unwrap().header);
        let row = table.rows.row_data(1).unwrap();
        assert!(!row.header);
        assert_eq!(
            row.cells.row_data(0).unwrap().styled,
            StyledText::from_markdown("**bold**").unwrap()
        );
        assert_eq!(row.cells.row_data(1).unwrap().text, "");
        assert_eq!(row.cells.row_data(1).unwrap().alignment, 1);
        assert_eq!(row.cells.row_data(2).unwrap().alignment, 2);
    }

    #[test]
    fn headings_images_footnotes_and_raw_html_remain_addressable() {
        let lines = parse(
            "# 中文标题\n\n# 中文标题\n\n[go](#中文标题) ref[^note]\n\n![alt *text*](image.png)\n\n[^note]: footnote\n\n<script>alert(1)</script>\n",
        );
        assert_eq!(lines[0].anchor, "中文标题");
        assert_eq!(lines[1].anchor, "中文标题-1");
        assert_eq!(lines[2].text, "go ref[1]");
        assert_eq!(lines[3].kind, ChangeKind::Image);
        assert_eq!(lines[3].text, "alt text");
        assert_eq!(lines[3].destination, "image.png");
        assert_eq!(lines[4].anchor, "fn-1");
        assert_eq!(lines[4].marker, "[1]");
        assert_eq!(lines[5].kind, ChangeKind::Code);
        assert_eq!(lines[5].text, "<script>alert(1)</script>\n");
    }

    #[test]
    fn header_cells_and_headings_are_strong_and_cell_images_stay_inline() {
        let lines = parse(
            "# title **bold**\n\n| A | B |\n| --- | --- |\n| pre ![alt `code`](image.png) post | keep |\n",
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0].styled,
            StyledText::from_markdown("__title **bold**__").unwrap()
        );
        let header = lines[1].rows.row_data(0).unwrap();
        assert_eq!(
            header.cells.row_data(0).unwrap().styled,
            StyledText::from_markdown("__A__").unwrap()
        );
        let row = lines[1].rows.row_data(1).unwrap();
        assert_eq!(row.cells.row_data(0).unwrap().text, "pre alt code post");
        assert_eq!(row.cells.row_data(1).unwrap().text, "keep");
    }

    #[test]
    fn images_do_not_break_surrounding_styles_or_lose_their_link_target() {
        let lines = parse(
            "**bold *italic* ![pic](source.png) tail**\n\n[![alt](source.png)](https://example.com)\n\nplain",
        );
        assert_eq!(lines[0].text, "bold italic ");
        assert_eq!(
            lines[0].styled,
            StyledText::from_markdown("**bold *italic*&#32;**").unwrap()
        );
        assert_eq!(lines[1].kind, ChangeKind::Image);
        assert_eq!(
            lines[2].styled,
            StyledText::from_markdown("**&#32;tail**").unwrap()
        );
        assert_eq!(lines[3].destination, "source.png");
        assert_eq!(lines[3].image_link, "https://example.com");
        assert_eq!(lines[4].styled, StyledText::from_plain_text("plain"));
    }

    #[test]
    fn literal_html_code_delimiters_and_footnotes_after_tables_keep_their_content() {
        let lines = parse(
            "<b>literal</b> `` `edge` ``\n\n| A |\n| --- |\n| B |\n\nsecond[^b] first[^a]\n\n[^a]: alpha\n\n[^b]: beta\n",
        );
        assert_eq!(lines[0].text, "<b>literal</b> `edge`");
        assert_eq!(
            lines[0].styled,
            StyledText::from_markdown("&lt;b&gt;literal&lt;/b&gt; `` `edge` ``").unwrap()
        );
        assert_eq!(lines[2].text, "second[1] first[2]");
        assert_eq!(lines[3].marker, "[2]");
        assert_eq!(lines[3].anchor, "fn-2");
        assert_eq!(lines[4].marker, "[1]");
        assert_eq!(lines[4].anchor, "fn-1");
    }

    #[test]
    fn empty_items_and_linked_images_keep_their_list_markers() {
        let lines = parse("-\n- [ ]\n- [![alt](source.png)](https://example.com)\n");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].marker, "•");
        assert_eq!(lines[1].marker, "☐");
        assert_eq!(lines[2].kind, ChangeKind::Image);
        assert_eq!(lines[2].marker, "•");
        assert_eq!(lines[2].image_link, "https://example.com");
    }

    #[test]
    fn empty_parent_items_precede_their_nested_list() {
        let lines = parse("-\n  - child\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].kind, ChangeKind::Bullet);
        assert_eq!(lines[0].marker, "•");
        assert_eq!(lines[0].indent, 0);
        assert_eq!(lines[0].text, "");
        assert_eq!(lines[1].marker, "•");
        assert_eq!(lines[1].indent, 1);
        assert_eq!(lines[1].text, "child");
    }
}
