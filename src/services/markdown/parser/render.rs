use super::super::ansi::{self, AnsiSpan};
use super::super::table;
use super::inline::{ActiveStyle, Inline, Style, plain_markup};
use super::model::{Block, BlockKind, Failure, ImageData, TableCell, TableData};
use super::{Document, MAX_ANSI_SPANS, MAX_TABLE_CELLS, MAX_TABLE_COLUMNS};
use pulldown_cmark::{
    CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeWithOffset,
};
use std::ops::Range;

// 段落类块在解析期间只可能处于这四种类型
#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftKind {
    Body,
    Heading,
    Quote,
    List,
}

impl From<DraftKind> for BlockKind {
    fn from(kind: DraftKind) -> Self {
        match kind {
            DraftKind::Body => Self::Body,
            DraftKind::Heading => Self::Heading,
            DraftKind::Quote => Self::Quote,
            DraftKind::List => Self::List,
        }
    }
}

struct Draft {
    kind: DraftKind,
    level: i32,
    align: i32,
    indent: i32,
    quote: i32,
    marker: String,
    inline: Inline,
    range: Range<usize>,
    task_range: Option<Range<usize>>,
}

struct List {
    ordered: bool,
    next: u64,
}

struct Code {
    language: String,
    text: String,
    indent: i32,
    quote: i32,
    range: Range<usize>,
}

struct Table {
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    links: Vec<Vec<String>>,
    images: Vec<Vec<String>>,
    link_row: Vec<String>,
    image_row: Vec<String>,
    cell_image: String,
    cell: Inline,
    header: bool,
    alignments: Vec<i32>,
    indent: i32,
    quote: i32,
    cells: usize,
    range: Range<usize>,
}

struct Image {
    destination: String,
    alt: String,
    marker: String,
    task_range: Option<Range<usize>>,
    link: String,
    depth: usize,
    indent: i32,
    quote: i32,
    range: Range<usize>,
}

pub(super) struct Renderer<'a, 'document, 'source> {
    document: &'a mut Document<'document>,
    source: &'source str,
    options: Options,
    base: Option<usize>,
    current_range: Range<usize>,
    item_range: Option<Range<usize>>,
    task_range: Option<Range<usize>>,
    inline_range: Option<Range<usize>>,
    draft: Option<Draft>,
    styles: Vec<ActiveStyle>,
    quotes: usize,
    lists: Vec<List>,
    item_marker: Option<String>,
    code: Option<Code>,
    table: Option<Table>,
    image: Option<Image>,
    html: Option<(String, Range<usize>)>,
}

impl<'a, 'document, 'source> Renderer<'a, 'document, 'source> {
    pub(super) fn new(
        document: &'a mut Document<'document>,
        source: &'source str,
        options: Options,
        base: Option<usize>,
    ) -> Self {
        Self {
            document,
            source,
            options,
            base,
            current_range: 0..0,
            item_range: None,
            task_range: None,
            inline_range: None,
            draft: None,
            styles: Vec::new(),
            quotes: 0,
            lists: Vec::new(),
            item_marker: None,
            code: None,
            table: None,
            image: None,
            html: None,
        }
    }

    pub(super) fn run(&mut self) -> Result<(), Failure> {
        let protected = super::super::html::protect_block_blank_lines(self.source);
        let events =
            TextMergeWithOffset::new(Parser::new_ext(&protected, self.options).into_offset_iter());
        for (event, range) in events {
            self.current_range = range;
            self.event(event)?;
        }
        self.finish_draft_closed()?;
        Ok(())
    }

    fn source_fields(&self, block: &mut Block, range: &Range<usize>) {
        let Some(base) = self.base else {
            return;
        };
        let Some(raw) = self.source.get(range.clone()) else {
            return;
        };
        block.source_start = base + range.start;
        block.source_end = base + range.end;
        block.raw = raw.to_owned();
    }

    fn push_block(&mut self, mut block: Block, range: &Range<usize>) -> Result<(), Failure> {
        self.source_fields(&mut block, range);
        self.document.push(block)
    }

    fn event(&mut self, event: Event<'_>) -> Result<(), Failure> {
        if self.table.is_some() {
            return self.table_event(event);
        }
        if let Some(image) = self.image.as_mut() {
            match event {
                Event::Start(_) => image.depth += 1,
                Event::End(_) => {
                    image.depth = image.depth.saturating_sub(1);
                    if image.depth == 0 {
                        let image = self.image.take().ok_or(Failure)?;
                        self.finish_draft()?;
                        let range = image.range.clone();
                        let block = Block {
                            kind: BlockKind::Image(ImageData {
                                source: image.destination,
                                ..Default::default()
                            }),
                            marker: image.marker,
                            task_range: image.task_range,
                            text: image.alt,
                            anchor: image.link,
                            indent: image.indent,
                            quote: image.quote,
                            ..Default::default()
                        };
                        self.push_block(block, &range)?;
                    }
                }
                Event::Text(value) | Event::Code(value) => {
                    self.image.as_mut().ok_or(Failure)?.alt.push_str(&value);
                }
                Event::SoftBreak | Event::HardBreak => {
                    self.image.as_mut().ok_or(Failure)?.alt.push(' ');
                }
                _ => {}
            }
            return Ok(());
        }

        match event {
            Event::Start(Tag::HtmlBlock) => {
                self.finish_draft()?;
                self.html = Some((String::new(), self.current_range.clone()));
            }
            Event::End(TagEnd::HtmlBlock) => {
                if let Some((text, mut range)) = self.html.take() {
                    range.start = range.start.min(self.current_range.start);
                    range.end = range.end.max(self.current_range.end);
                    let previous = std::mem::replace(&mut self.current_range, range);
                    let result = self.html_block(&text);
                    self.current_range = previous;
                    result?;
                }
            }
            Event::Start(tag) => {
                if matches!(
                    &tag,
                    Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. }
                ) {
                    self.extend_inline_range();
                }
                self.start(tag)?;
            }
            Event::End(tag) => {
                if matches!(
                    &tag,
                    TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link
                ) {
                    self.extend_inline_range();
                }
                self.end(tag)?;
            }
            Event::Text(value) => {
                if let Some(code) = self.code.as_mut() {
                    code.text.push_str(&value);
                } else {
                    self.extend_inline_range();
                    self.text(&value);
                }
            }
            Event::Code(value) => {
                self.extend_inline_range();
                self.inline().code(&value);
            }
            Event::InlineHtml(value) => {
                self.extend_inline_range();
                self.inline_html(&value)?;
            }
            Event::Html(value) => {
                if let Some((html, range)) = self.html.as_mut() {
                    html.push_str(&value);
                    range.start = range.start.min(self.current_range.start);
                    range.end = range.end.max(self.current_range.end);
                } else {
                    self.extend_inline_range();
                    self.html_block(&value)?;
                }
            }
            Event::SoftBreak => {
                self.extend_inline_range();
                let inline = self.inline();
                inline.text.push('\n');
                inline.markup.push('\n');
            }
            Event::HardBreak => {
                self.extend_inline_range();
                let inline = self.inline();
                inline.text.push('\n');
                inline.markup.push('\n');
            }
            Event::Rule => {
                self.finish_draft()?;
                let block = Block {
                    kind: BlockKind::Rule,
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    ..Default::default()
                };
                let range = self.current_range.clone();
                self.push_block(block, &range)?;
            }
            Event::TaskListMarker(checked) => {
                let marker = if checked { "☑" } else { "☐" };
                if let Some(draft) = self.draft.as_mut() {
                    draft.marker = marker.to_owned();
                    draft.task_range = Some(self.current_range.clone());
                } else {
                    self.item_marker = Some(marker.to_owned());
                    self.item_range = Some(self.current_range.clone());
                    self.task_range = Some(self.current_range.clone());
                }
            }
            Event::FootnoteReference(value) => {
                self.extend_inline_range();
                self.inline().literal(&format!("[{value}]"));
            }
            Event::InlineMath(value) | Event::DisplayMath(value) => {
                self.extend_inline_range();
                self.inline().literal(&format!("${value}$"));
            }
        }
        Ok(())
    }

    fn extend_inline_range(&mut self) {
        let range = self.current_range.clone();
        if let Some(draft) = self.draft.as_mut() {
            draft.range.start = draft.range.start.min(range.start);
            draft.range.end = draft.range.end.max(range.end);
        } else if let Some(inline) = self.inline_range.as_mut() {
            inline.start = inline.start.min(range.start);
            inline.end = inline.end.max(range.end);
        } else {
            self.inline_range = Some(range);
        }
    }

    fn inline_html(&mut self, value: &str) -> Result<(), Failure> {
        for action in super::super::html::inline_actions(value) {
            match action {
                super::super::html::InlineAction::Open { tag, kind } => {
                    let style = match kind {
                        super::super::html::InlineKind::Strong => Style::Strong,
                        super::super::html::InlineKind::Emphasis => Style::Emphasis,
                        super::super::html::InlineKind::Strike => Style::Strike,
                        super::super::html::InlineKind::Underline => Style::Underline,
                        super::super::html::InlineKind::Code => Style::Code,
                        super::super::html::InlineKind::Link(destination) => {
                            Style::Link(destination)
                        }
                    };
                    self.open_html_style(tag, style);
                }
                super::super::html::InlineAction::Close(tag) => self.close_html_style(&tag),
                super::super::html::InlineAction::Break => {
                    let inline = self.inline();
                    inline.text.push('\n');
                    inline.markup.push('\n');
                }
                super::super::html::InlineAction::Image { source, alt, size } => {
                    self.finish_draft()?;
                    let anchor = self
                        .styles
                        .iter()
                        .rev()
                        .find_map(|style| match style.style() {
                            Style::Link(destination) => Some(destination.clone()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    let block = Block {
                        kind: BlockKind::Image(ImageData {
                            source,
                            width_request: size.width,
                            height_request: size.height,
                            width_percent: size.width_percent,
                            max_width: size.max_width,
                            max_height: size.max_height,
                            max_width_percent: size.max_width_percent,
                        }),
                        indent: self.lists.len() as i32,
                        quote: self.quotes as i32,
                        text: alt,
                        anchor,
                        ..Default::default()
                    };
                    let range = self.current_range.clone();
                    self.push_block(block, &range)?;
                }
                super::super::html::InlineAction::Literal(value) => self.inline().literal(&value),
            }
        }
        Ok(())
    }

    fn html_block(&mut self, value: &str) -> Result<(), Failure> {
        self.finish_draft()?;
        let raw = value.trim();
        if raw.is_empty() {
            return Ok(());
        }
        let leading = value.len() - value.trim_start().len();
        let range = self.current_range.clone();
        let control_base = self
            .base
            .unwrap_or(0)
            .saturating_add(range.start)
            .saturating_add(leading);
        if let Some(mut blocks) = super::super::html::block(
            raw,
            control_base,
            self.document.state,
            self.document.forum,
            self.document.ansi,
        ) && !blocks.is_empty()
        {
            if let (Some(base), Some(raw_source)) = (self.base, self.source.get(range.clone())) {
                for block in &mut blocks {
                    block.source_start = base + range.start;
                    block.source_end = base + range.end;
                    block.raw = raw_source.to_owned();
                }
            }
            for block in blocks {
                self.document.push(block)?;
            }
            return Ok(());
        }
        let block = Block {
            kind: BlockKind::Body,
            indent: self.lists.len() as i32,
            quote: self.quotes as i32,
            text: raw.replace(super::super::html::BLANK_LINE_SENTINEL, "\n"),
            styled: plain_markup(&raw.replace(super::super::html::BLANK_LINE_SENTINEL, "\n")),
            ..Default::default()
        };
        self.push_block(block, &range)
    }

    fn start(&mut self, tag: Tag<'_>) -> Result<(), Failure> {
        match tag {
            Tag::Paragraph => {
                let marker = self.item_marker.take().unwrap_or_default();
                let task_range = self.task_range.take();
                let range = self.current_range.clone();
                self.item_range = None;
                self.inline_range = None;
                let (kind, level) = if self.quotes > 0 {
                    (DraftKind::Quote, self.quotes.saturating_sub(1) as i32)
                } else if !self.lists.is_empty() {
                    (DraftKind::List, self.lists.len().saturating_sub(1) as i32)
                } else {
                    (DraftKind::Body, 0)
                };
                self.draft = Some(Draft {
                    kind,
                    level,
                    align: 0,
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    marker: marker.trim_end().to_owned(),
                    inline: Inline::default(),
                    range,
                    task_range,
                });
            }
            Tag::Heading { level, .. } => {
                self.finish_draft()?;
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                self.draft = Some(Draft {
                    kind: DraftKind::Heading,
                    level,
                    align: 0,
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    marker: String::new(),
                    inline: Inline::default(),
                    range: self.current_range.clone(),
                    task_range: None,
                });
            }
            Tag::BlockQuote(_) => self.quotes += 1,
            Tag::CodeBlock(kind) => {
                self.finish_draft()?;
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some(Code {
                    language,
                    text: String::new(),
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    range: self.current_range.clone(),
                });
            }
            Tag::List(start) => {
                self.finish_draft()?;
                self.lists.push(List {
                    ordered: start.is_some(),
                    next: start.unwrap_or(1),
                });
            }
            Tag::Item => {
                self.finish_draft()?;
                if self.item_marker.is_some() {
                    let indent = self.lists.len().saturating_sub(1) as i32;
                    self.finish_pending_item(indent, indent.saturating_sub(1))?;
                }
                self.inline_range = None;
                self.task_range = None;
                let marker = if let Some(list) = self.lists.last_mut() {
                    if list.ordered {
                        let marker = format!("{}. ", list.next);
                        list.next = list.next.saturating_add(1);
                        marker
                    } else {
                        "• ".to_owned()
                    }
                } else {
                    String::new()
                };
                self.item_marker = Some(marker);
                self.item_range = Some(self.current_range.clone());
            }
            Tag::Strong => self.open_style(Style::Strong),
            Tag::Emphasis => self.open_style(Style::Emphasis),
            Tag::Strikethrough => self.open_style(Style::Strike),
            Tag::Link { dest_url, .. } => self.open_style(Style::Link(dest_url.into_string())),
            Tag::Image { dest_url, .. } => {
                self.image = Some(Image {
                    destination: dest_url.into_string(),
                    alt: String::new(),
                    marker: self
                        .item_marker
                        .take()
                        .map_or_else(String::new, |marker| marker.trim_end().to_owned()),
                    task_range: self.task_range.take(),
                    link: self
                        .styles
                        .iter()
                        .rev()
                        .find_map(|style| match style.style() {
                            Style::Link(destination) => Some(destination.clone()),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    depth: 1,
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    range: self.current_range.clone(),
                });
            }
            Tag::Table(alignments) => {
                self.finish_draft()?;
                self.table = Some(Table {
                    rows: Vec::new(),
                    row: Vec::new(),
                    links: Vec::new(),
                    images: Vec::new(),
                    link_row: Vec::new(),
                    image_row: Vec::new(),
                    cell_image: String::new(),
                    cell: Inline::default(),
                    header: false,
                    alignments: alignments
                        .into_iter()
                        .map(|alignment| match alignment {
                            pulldown_cmark::Alignment::Center => 1,
                            pulldown_cmark::Alignment::Right => 2,
                            pulldown_cmark::Alignment::None | pulldown_cmark::Alignment::Left => 0,
                        })
                        .collect(),
                    indent: self.lists.len() as i32,
                    quote: self.quotes as i32,
                    cells: 0,
                    range: self.current_range.clone(),
                });
            }
            Tag::TableHead | Tag::TableRow | Tag::TableCell => {}
            Tag::HtmlBlock
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_)
            | Tag::FootnoteDefinition(_)
            | Tag::Superscript
            | Tag::Subscript => {}
        }
        Ok(())
    }

    fn end(&mut self, tag: TagEnd) -> Result<(), Failure> {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.finish_draft_closed()?,
            TagEnd::BlockQuote(_) => self.quotes = self.quotes.saturating_sub(1),
            TagEnd::CodeBlock => self.finish_code()?,
            TagEnd::List(_) => {
                self.lists.pop();
                self.item_marker = None;
                self.task_range = None;
                self.inline_range = None;
            }
            TagEnd::Item => {
                self.finish_draft()?;
                let indent = self.lists.len() as i32;
                self.finish_pending_item(indent, indent.saturating_sub(1))?;
            }
            TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link => {
                self.close_style();
            }
            TagEnd::Image => {}
            TagEnd::Table => self.finish_table()?,
            TagEnd::TableHead | TagEnd::TableRow | TagEnd::TableCell => {}
            TagEnd::HtmlBlock
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::MetadataBlock(_)
            | TagEnd::FootnoteDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript => {}
        }
        Ok(())
    }

    fn table_event(&mut self, event: Event<'_>) -> Result<(), Failure> {
        let ends_header = matches!(&event, Event::End(TagEnd::TableHead));
        match event {
            Event::Start(Tag::TableHead) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                table.header = true;
                table.row.clear();
                table.image_row.clear();
                table.link_row.clear();
            }
            Event::Start(Tag::TableRow) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                table.row.clear();
                table.image_row.clear();
                table.link_row.clear();
            }
            Event::Start(Tag::TableCell) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                table.cell = Inline::default();
                table.cell_image.clear();
            }
            Event::Start(Tag::Strong) => self.open_table_style(Style::Strong),
            Event::Start(Tag::Emphasis) => self.open_table_style(Style::Emphasis),
            Event::Start(Tag::Strikethrough) => self.open_table_style(Style::Strike),
            Event::Start(Tag::Link { dest_url, .. }) => {
                self.open_table_style(Style::Link(dest_url.into_string()))
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                if table.cell_image.is_empty() {
                    table.cell_image = dest_url.into_string();
                }
            }
            Event::End(TagEnd::TableCell) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                if table.row.len() >= MAX_TABLE_COLUMNS || table.cells >= MAX_TABLE_CELLS {
                    return Err(Failure);
                }
                let mut cell = std::mem::take(&mut table.cell);
                if table.header && !cell.markup.is_empty() {
                    cell.markup = format!("__{}__", cell.markup);
                }
                table.row.push(cell.markup);
                table.link_row.push(cell.link);
                table.image_row.push(std::mem::take(&mut table.cell_image));
                table.cells += 1;
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                if !table.row.is_empty() {
                    table.image_row.resize(table.row.len(), String::new());
                    table.rows.push(std::mem::take(&mut table.row));
                    table.links.push(std::mem::take(&mut table.link_row));
                    table.images.push(std::mem::take(&mut table.image_row));
                }
                if ends_header {
                    table.header = false;
                }
            }
            Event::End(TagEnd::Table) => self.finish_table()?,
            Event::End(
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link,
            ) => {
                if let Some(active) = self.styles.pop() {
                    self.table
                        .as_mut()
                        .ok_or(Failure)?
                        .cell
                        .close(active.style());
                }
            }
            Event::Text(value) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                table.cell.literal(&value);
            }
            Event::Code(value) => {
                let table = self.table.as_mut().ok_or(Failure)?;
                table.cell.code(&value);
            }
            Event::InlineHtml(value) | Event::Html(value) => {
                self.table.as_mut().ok_or(Failure)?.cell.literal(&value);
            }
            Event::SoftBreak | Event::HardBreak => {
                self.table.as_mut().ok_or(Failure)?.cell.markup.push(' ');
            }
            _ => {}
        }
        Ok(())
    }

    fn open_table_style(&mut self, style: Style) {
        if let Some(table) = self.table.as_mut() {
            table.cell.style(&style);
        }
        self.styles.push(ActiveStyle::Markdown(style));
    }

    fn open_style(&mut self, style: Style) {
        if let Some(draft) = self.draft.as_mut() {
            draft.inline.style(&style);
        }
        self.styles.push(ActiveStyle::Markdown(style));
    }

    fn close_style(&mut self) {
        if matches!(self.styles.last(), Some(ActiveStyle::Markdown(_)))
            && let Some(active) = self.styles.pop()
            && let Some(draft) = self.draft.as_mut()
        {
            draft.inline.close(active.style());
        }
    }

    fn open_html_style(&mut self, tag: String, style: Style) {
        if let Some(draft) = self.draft.as_mut() {
            draft.inline.style(&style);
        }
        self.styles.push(ActiveStyle::Html { tag, style });
    }

    fn close_html_style(&mut self, tag: &str) {
        let matches = self.styles.last().is_some_and(
            |active| matches!(active, ActiveStyle::Html { tag: open, .. } if open == tag),
        );
        if matches
            && let Some(active) = self.styles.pop()
            && let Some(draft) = self.draft.as_mut()
        {
            draft.inline.close(active.style());
        }
    }

    fn text(&mut self, value: &str) {
        if self
            .styles
            .iter()
            .any(|style| matches!(style.style(), Style::Link(_)))
        {
            self.inline().literal(value);
            return;
        }
        let mut cursor = 0;
        let mut literal = 0;
        while cursor < value.len() {
            let rest = &value[cursor..];
            let boundary = cursor == 0
                || value[..cursor]
                    .chars()
                    .next_back()
                    .is_some_and(|character| !character.is_alphanumeric());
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
                let Some(character) = rest.chars().next() else {
                    break;
                };
                cursor += character.len_utf8();
                continue;
            }
            let mut end = cursor
                + rest
                    .find(|character: char| {
                        character.is_whitespace()
                            || matches!(
                                character,
                                '<' | '>'
                                    | '，'
                                    | '。'
                                    | '；'
                                    | '！'
                                    | '？'
                                    | '、'
                                    | '）'
                                    | '】'
                                    | '》'
                                    | '”'
                                    | '’'
                            )
                    })
                    .unwrap_or(rest.len());
            while end > cursor {
                let candidate = &value[cursor..end];
                let Some(tail) = candidate.chars().next_back() else {
                    break;
                };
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
            self.open_style(Style::Link(if prefix == 4 {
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

    fn inline(&mut self) -> &mut Inline {
        let draft = self.draft.take().unwrap_or_else(|| {
            let marker = self.item_marker.take().unwrap_or_default();
            let (kind, level) = if self.quotes > 0 {
                (DraftKind::Quote, self.quotes.saturating_sub(1) as i32)
            } else if !self.lists.is_empty() {
                (DraftKind::List, self.lists.len().saturating_sub(1) as i32)
            } else {
                (DraftKind::Body, 0)
            };
            let mut inline = Inline::default();
            for style in &self.styles {
                inline.style(style.style());
            }
            Draft {
                kind,
                level,
                align: 0,
                indent: self.lists.len() as i32,
                quote: self.quotes as i32,
                marker: marker.trim_end().to_owned(),
                inline,
                range: self
                    .inline_range
                    .take()
                    .unwrap_or_else(|| self.current_range.clone()),
                task_range: self.task_range.take(),
            }
        });
        &mut self.draft.insert(draft).inline
    }

    fn finish_pending_item(&mut self, indent: i32, level: i32) -> Result<(), Failure> {
        let Some(marker) = self.item_marker.take() else {
            return Ok(());
        };
        let task_range = self.task_range.take();
        let range = task_range
            .clone()
            .or_else(|| self.item_range.take())
            .unwrap_or(0..0);
        self.item_range = None;
        self.inline_range = None;
        let block = Block {
            kind: BlockKind::List,
            level,
            indent,
            quote: self.quotes as i32,
            marker: marker.trim_end().to_owned(),
            task_range,
            ..Default::default()
        };
        self.push_block(block, &range)
    }

    fn finish_draft(&mut self) -> Result<(), Failure> {
        self.inline_range = None;
        let Some(draft) = self.draft.take() else {
            return Ok(());
        };
        if draft.inline.text.trim().is_empty() && draft.marker.is_empty() {
            return Ok(());
        }
        let marker = draft.marker;
        let text = if marker.is_empty() {
            draft.inline.text
        } else {
            format!("{marker} {}", draft.inline.text)
        };
        let range = draft.range.clone();
        let block = Block {
            kind: draft.kind.into(),
            level: draft.level,
            align: draft.align,
            indent: draft.indent,
            quote: draft.quote,
            text,
            styled: if draft.kind == DraftKind::Heading && !draft.inline.markup.is_empty() {
                format!("__{}__", draft.inline.markup)
            } else {
                draft.inline.markup
            },
            link: draft.inline.link,
            marker,
            task_range: draft.task_range,
            ..Default::default()
        };
        self.push_block(block, &range)
    }

    fn finish_draft_closed(&mut self) -> Result<(), Failure> {
        while let Some(active) = self.styles.pop() {
            if let Some(draft) = self.draft.as_mut() {
                draft.inline.close(active.style());
            }
        }
        self.finish_draft()
    }

    fn finish_code(&mut self) -> Result<(), Failure> {
        let Some(code) = self.code.take() else {
            return Ok(());
        };
        let range = code.range.clone();
        if code.language.eq_ignore_ascii_case("ansi") && self.document.ansi {
            let lines = ansi::parse(&code.text).map_err(|_| Failure)?;
            let mut spans = Vec::new();
            for (index, mut line) in lines.into_iter().enumerate() {
                if index > 0 {
                    spans.push(AnsiSpan {
                        text: "\n".to_owned(),
                        ..Default::default()
                    });
                }
                spans.append(&mut line);
            }
            let count = spans.len();
            if self.document.ansi_spans.saturating_add(count) > MAX_ANSI_SPANS {
                return Err(Failure);
            }
            self.document.ansi_spans += count;
            let block = Block {
                kind: BlockKind::Ansi(spans),
                indent: code.indent,
                quote: code.quote,
                ..Default::default()
            };
            self.push_block(block, &range)?;
        } else {
            let block = Block {
                kind: BlockKind::Code {
                    language: code.language.clone(),
                },
                text: code.text.trim_end_matches('\n').to_owned(),
                level: i32::from(!code.language.is_empty()),
                indent: code.indent,
                quote: code.quote,
                ..Default::default()
            };
            self.push_block(block, &range)?;
        }
        Ok(())
    }

    fn finish_table(&mut self) -> Result<(), Failure> {
        let Some(table) = self.table.take() else {
            return Ok(());
        };
        if table.rows.is_empty() {
            return Ok(());
        }
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if table.rows.len().saturating_mul(columns) > MAX_TABLE_CELLS {
            return Err(Failure);
        }
        let range = table.range.clone();
        let alignments = &table.alignments;
        let raw = self
            .base
            .and_then(|base| {
                table::cells(
                    self.document.source,
                    base + table.range.start,
                    base + table.range.end,
                )
            })
            .unwrap_or_default();
        let raw = &raw;
        let links = &table.links;
        let images = &table.images;
        let table_cells = table
            .rows
            .iter()
            .enumerate()
            .flat_map(|(row_index, row)| {
                let raw_row = raw.get(row_index);
                (0..columns).map(move |column| TableCell {
                    styled: row.get(column).cloned().unwrap_or_default(),
                    raw: raw_row
                        .and_then(|row| row.get(column))
                        .cloned()
                        .unwrap_or_default(),
                    header: row_index == 0,
                    alignment: alignments.get(column).copied().unwrap_or(0),
                    link: links
                        .get(row_index)
                        .and_then(|row| row.get(column))
                        .cloned()
                        .unwrap_or_default(),
                    image_source: images
                        .get(row_index)
                        .and_then(|row| row.get(column))
                        .cloned()
                        .unwrap_or_default(),
                    image_position: None,
                })
            })
            .collect();
        let styled = table
            .rows
            .into_iter()
            .map(|row| row.join("  |  "))
            .collect::<Vec<_>>()
            .join("\n\n");
        let block = Block {
            kind: BlockKind::Table(TableData {
                cells: table_cells,
                columns: columns as i32,
            }),
            indent: table.indent,
            quote: table.quote,
            styled,
            ..Default::default()
        };
        self.push_block(block, &range)?;
        Ok(())
    }
}
