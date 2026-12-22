use super::ansi::{self, AnsiSpan};
use super::table;
use pulldown_cmark::{
    CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeWithOffset,
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
    ops::Range,
};

pub(crate) const MAX_CONTAINER_DEPTH: usize = 32;
const MAX_BLOCKS: usize = 4096;
const MAX_ANSI_SPANS: usize = 16_384;
const MAX_TABLE_COLUMNS: usize = 64;
const MAX_TABLE_CELLS: usize = 16_384;

// 块类型编号与界面模型和已保存的交互状态保持一致
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum BlockType {
    #[default]
    Body,
    Heading,
    Code,
    Quote,
    List,
    Rule,
    Table,
    Callout,
    Details,
    Tab,
    Image,
    Warning,
    Ansi,
    ImageBlocked,
    ImageError,
}

impl BlockType {
    pub(crate) const fn id(self) -> i32 {
        match self {
            Self::Body => 0,
            Self::Heading => 1,
            Self::Code => 2,
            Self::Quote => 3,
            Self::List => 4,
            Self::Rule => 5,
            Self::Table => 6,
            Self::Callout => 7,
            Self::Details => 8,
            Self::Tab => 9,
            Self::Image => 10,
            Self::Warning => 11,
            Self::Ansi => 12,
            Self::ImageBlocked => 13,
            Self::ImageError => 14,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableData {
    pub cells: Vec<TableCell>,
    pub columns: i32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ImageData {
    pub source: String,
    pub width_request: i32,
    pub height_request: i32,
    pub width_percent: i32,
    pub max_width: i32,
    pub max_height: i32,
    pub max_width_percent: i32,
}

// 解析层内部按类型携带专属数据，避免互斥字段同时出现
#[derive(Debug, Clone, Default)]
pub(crate) enum BlockKind {
    #[default]
    Body,
    Heading,
    Code {
        language: String,
    },
    Quote,
    List,
    Rule,
    Table(TableData),
    Callout,
    Details,
    Tab(Vec<TabButton>),
    Image(ImageData),
    Warning {
        line: String,
    },
    Ansi(Vec<AnsiSpan>),
    ImageBlocked(ImageData),
    ImageError(ImageData),
}

impl BlockKind {
    pub(crate) fn kind_type(&self) -> BlockType {
        match self {
            Self::Body => BlockType::Body,
            Self::Heading => BlockType::Heading,
            Self::Code { .. } => BlockType::Code,
            Self::Quote => BlockType::Quote,
            Self::List => BlockType::List,
            Self::Rule => BlockType::Rule,
            Self::Table(_) => BlockType::Table,
            Self::Callout => BlockType::Callout,
            Self::Details => BlockType::Details,
            Self::Tab(_) => BlockType::Tab,
            Self::Image(_) => BlockType::Image,
            Self::Warning { .. } => BlockType::Warning,
            Self::Ansi(_) => BlockType::Ansi,
            Self::ImageBlocked(_) => BlockType::ImageBlocked,
            Self::ImageError(_) => BlockType::ImageError,
        }
    }

    pub(crate) fn id(&self) -> i32 {
        self.kind_type().id()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    pub kind: BlockKind,
    pub level: i32,
    pub align: i32,
    pub indent: i32,
    pub quote: i32,
    pub group: i32,
    pub group_first: bool,
    pub group_last: bool,
    pub text: String,
    pub styled: String,
    pub anchor: String,
    pub link: String,
    pub control: i32,
    pub selected: bool,
    pub raw: String,
    pub source_start: usize,
    pub source_end: usize,
    pub marker: String,
}

impl Block {
    pub(crate) fn kind_type(&self) -> BlockType {
        self.kind.kind_type()
    }

    // 展示层只读取以下派生数据，缺失时返回空值

    pub(crate) fn source(&self) -> &str {
        match &self.kind {
            BlockKind::Image(data)
            | BlockKind::ImageBlocked(data)
            | BlockKind::ImageError(data) => &data.source,
            BlockKind::Warning { line } => line,
            _ => "",
        }
    }

    pub(crate) fn language(&self) -> &str {
        match &self.kind {
            BlockKind::Code { language } => language,
            _ => "",
        }
    }

    pub(crate) fn image(&self) -> Option<&ImageData> {
        match &self.kind {
            BlockKind::Image(data)
            | BlockKind::ImageBlocked(data)
            | BlockKind::ImageError(data) => Some(data),
            _ => None,
        }
    }

    // 扁平化映射和图片加载期间取出或改写各类型的独占数据

    pub(crate) fn table_mut(&mut self) -> Option<&mut TableData> {
        match &mut self.kind {
            BlockKind::Table(table) => Some(table),
            _ => None,
        }
    }

    pub(crate) fn take_ansi(&mut self) -> Vec<AnsiSpan> {
        match &mut self.kind {
            BlockKind::Ansi(spans) => std::mem::take(spans),
            _ => Vec::new(),
        }
    }

    pub(crate) fn take_table(&mut self) -> TableData {
        match &mut self.kind {
            BlockKind::Table(table) => std::mem::take(table),
            _ => TableData::default(),
        }
    }

    pub(crate) fn take_tabs(&mut self) -> Vec<TabButton> {
        match &mut self.kind {
            BlockKind::Tab(items) => std::mem::take(items),
            _ => Vec::new(),
        }
    }

    pub(crate) fn set_image_blocked(&mut self, source: String) {
        if let BlockKind::Image(data) = &self.kind {
            self.kind = BlockKind::ImageBlocked(ImageData {
                source,
                ..data.clone()
            });
        }
    }

    pub(crate) fn set_image_error(&mut self, reason: &str) {
        if let BlockKind::Image(data) = &self.kind {
            self.kind = BlockKind::ImageError(data.clone());
            self.text = reason.to_owned();
        }
    }

    #[cfg(test)]
    pub(crate) fn ansi(&self) -> &[AnsiSpan] {
        match &self.kind {
            BlockKind::Ansi(spans) => spans,
            _ => &[],
        }
    }

    #[cfg(test)]
    pub(crate) fn table(&self) -> Option<&TableData> {
        match &self.kind {
            BlockKind::Table(table) => Some(table),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn tabs(&self) -> &[TabButton] {
        match &self.kind {
            BlockKind::Tab(items) => items,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TableCell {
    pub styled: String,
    pub raw: String,
    pub header: bool,
    pub alignment: i32,
    pub link: String,
    pub image_source: String,
    pub image_position: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TabButton {
    pub title: String,
    pub index: i32,
    pub selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Failure;

#[derive(Debug, Default)]
pub(crate) struct ViewState {
    pub collapsed: HashMap<i32, bool>,
    pub tabs: HashMap<i32, i32>,
}

#[derive(Debug, Default)]
pub(crate) struct Rendered {
    pub blocks: Vec<Block>,
}

pub(crate) fn parse(
    source: &str,
    forum: bool,
    ansi_enabled: bool,
    state: &ViewState,
) -> Result<Rendered, Failure> {
    let mut document = Document::new(source, forum, ansi_enabled, state);
    document.scan()?;
    Ok(Rendered {
        blocks: document.output,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    Tabs,
    TabItem,
    Details,
}

struct Frame {
    kind: ContainerKind,
    fence: usize,
    id: i32,
    tab: i32,
    expanded: bool,
    parent_visible: bool,
    capture_start: usize,
    tabs: Vec<TabData>,
}

struct TabData {
    title: String,
    index: i32,
    content: Vec<Block>,
}

struct Line<'a> {
    start: usize,
    text: &'a str,
}

fn lines(source: &str) -> Vec<Line<'_>> {
    let mut result = Vec::new();
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        result.push(Line {
            start,
            text: line.trim_end_matches(['\r', '\n']),
        });
        start += line.len();
    }
    if start < source.len() || source.is_empty() {
        result.push(Line {
            start,
            text: &source[start..],
        });
    }
    result
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = rest
        .chars()
        .next()
        .filter(|marker| matches!(marker, '`' | '~'))?;
    let count = rest
        .chars()
        .take_while(|character| *character == marker)
        .count();
    (count >= 3).then_some((marker, count))
}

fn fence_close(line: &str, marker: char, minimum: usize) -> bool {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let count = rest
        .chars()
        .take_while(|character| *character == marker)
        .count();
    count >= minimum && rest[count..].trim().is_empty()
}

enum Opening {
    Tabs,
    TabItem(String),
    Details(String),
}

fn opening(line: &str) -> Option<(usize, Opening)> {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let colons = rest.bytes().take_while(|byte| *byte == b':').count();
    if colons < 3 {
        return None;
    }
    let tail = rest[colons..].trim_start();
    let (keyword, argument) = tail
        .split_once(char::is_whitespace)
        .map_or((tail, ""), |(keyword, argument)| (keyword, argument.trim()));
    match keyword {
        "tabs" if colons >= 4 && argument.is_empty() => Some((colons, Opening::Tabs)),
        "tab-item" if colons >= 3 => Some((colons, Opening::TabItem(argument.to_owned()))),
        "details" if colons >= 3 => Some((colons, Opening::Details(argument.to_owned()))),
        _ => None,
    }
}

fn closing(line: &str) -> Option<usize> {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = line[indent..].trim_end();
    let count = rest.bytes().take_while(|byte| *byte == b':').count();
    (count >= 3 && count == rest.len()).then_some(count)
}

fn valid_container(
    parent: Option<(ContainerKind, usize)>,
    opened: &Opening,
    columns: usize,
) -> bool {
    match opened {
        Opening::Tabs => {
            parent.is_none_or(|(kind, fence)| kind != ContainerKind::Tabs && fence > columns)
        }
        Opening::TabItem(_) => {
            parent.is_some_and(|(kind, fence)| kind == ContainerKind::Tabs && fence == columns + 1)
        }
        Opening::Details(_) => parent.is_none_or(|(kind, fence)| {
            fence > columns
                || (fence == columns
                    && matches!(kind, ContainerKind::TabItem | ContainerKind::Details))
        }),
    }
}

pub(crate) struct TabsInsertion {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

struct InsertFrame {
    kind: ContainerKind,
    fence: usize,
    open: usize,
    close: Option<usize>,
    parent: Option<usize>,
}

fn with_colons(line: &str, columns: usize) -> String {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    let rest = &line[indent..];
    let old = rest.bytes().take_while(|byte| *byte == b':').count();
    format!("{}{}{}", &line[..indent], ":".repeat(columns), &rest[old..])
}

// 在已有容器内插入 Tabs 时，从内向外抬高外层围栏，确保新模板仍可使用 4／3 最小围栏
pub(crate) fn tabs_insertion(
    source: &str,
    start: usize,
    end: usize,
    snippet: &str,
) -> Option<TabsInsertion> {
    if start > end || end > source.len() {
        return None;
    }
    let all = lines(source);
    let mut frames = Vec::<InsertFrame>::new();
    let mut stack = Vec::<usize>::new();
    let mut fence = None;
    let mut active = None;
    let mut insert_line = None;
    let mut blocked = false;
    for (index, line) in all.iter().enumerate() {
        let line_end = line.start + line.text.len();
        if active.is_none() && line_end >= start {
            active = Some(stack.clone());
            insert_line = Some(index);
            blocked = fence.is_some();
        }
        if let Some((marker, minimum)) = fence {
            if fence_close(line.text, marker, minimum) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = fence_open(line.text) {
            fence = Some(opened);
            continue;
        }
        if let Some(columns) = closing(line.text)
            && stack
                .last()
                .is_some_and(|frame| frames[*frame].fence == columns)
        {
            let frame = stack.pop()?;
            frames[frame].close = Some(index);
            continue;
        }
        let Some((columns, opened)) = opening(line.text) else {
            continue;
        };
        let parent = stack
            .last()
            .map(|index| (frames[*index].kind, frames[*index].fence));
        if !valid_container(parent, &opened, columns) || stack.len() >= MAX_CONTAINER_DEPTH {
            continue;
        }
        let kind = match opened {
            Opening::Tabs => ContainerKind::Tabs,
            Opening::TabItem(_) => ContainerKind::TabItem,
            Opening::Details(_) => ContainerKind::Details,
        };
        let frame_index = frames.len();
        frames.push(InsertFrame {
            kind,
            fence: columns,
            open: index,
            close: None,
            parent: stack.last().copied(),
        });
        stack.push(frame_index);
    }
    let active = active.unwrap_or(stack);
    if blocked
        || insert_line.is_some_and(|index| {
            let text = all[index].text;
            fence_open(text).is_some() || closing(text).is_some() || opening(text).is_some()
        })
    {
        return None;
    }
    if active
        .last()
        .is_none_or(|index| frames[*index].kind == ContainerKind::Tabs)
    {
        return None;
    }
    let mut child_fence = 4usize;
    let mut child_kind = ContainerKind::Tabs;
    let mut changed = BTreeMap::<usize, usize>::new();
    for &index in active.iter().rev() {
        let frame = &frames[index];
        let required = match frame.kind {
            ContainerKind::Tabs => child_fence + 1,
            ContainerKind::TabItem => {
                if child_kind == ContainerKind::Tabs {
                    child_fence + 1
                } else {
                    child_fence
                }
            }
            ContainerKind::Details => {
                if child_kind == ContainerKind::Tabs {
                    child_fence + 1
                } else {
                    child_fence
                }
            }
        };
        let next = frame.fence.max(required);
        if next != frame.fence {
            changed.insert(index, next);
        }
        child_fence = next;
        child_kind = frame.kind;
    }
    let promoted_tabs = changed
        .iter()
        .filter_map(|(index, columns)| {
            (frames[*index].kind == ContainerKind::Tabs).then_some((*index, *columns))
        })
        .collect::<Vec<_>>();
    for (tabs, columns) in promoted_tabs {
        for (index, frame) in frames.iter().enumerate() {
            if frame.parent == Some(tabs) && frame.kind == ContainerKind::TabItem {
                changed.insert(index, columns - 1);
            }
        }
    }
    if changed.is_empty() {
        return None;
    }
    let mut edits = Vec::<(usize, usize, String)>::new();
    for (&index, columns) in &changed {
        let frame = &frames[index];
        for line_index in std::iter::once(frame.open).chain(frame.close) {
            let line = &all[line_index];
            let line_end = line.start + line.text.len();
            if line.start < end && line_end > start {
                return None;
            }
            edits.push((line.start, line_end, with_colons(line.text, *columns)));
        }
    }
    edits.sort_by_key(|edit| edit.0);
    let edit_start = edits.iter().map(|edit| edit.0).min()?.min(start);
    let edit_end = edits
        .iter()
        .map(|edit| edit.1)
        .max()
        .unwrap_or(end)
        .max(end);
    let mut text = source[edit_start..edit_end].to_owned();
    let mut shift = 0usize;
    for (line_start, line_end, replacement) in edits.iter().rev() {
        let relative_start = line_start - edit_start;
        let relative_end = line_end - edit_start;
        if *line_end <= start {
            shift += replacement.len().saturating_sub(line_end - line_start);
        }
        text.replace_range(relative_start..relative_end, replacement);
    }
    let insert_at = start - edit_start + shift;
    let selected = end - start;
    if insert_at + selected > text.len() {
        return None;
    }
    text.replace_range(insert_at..insert_at + selected, snippet);
    let anchor = edit_start + insert_at;
    Some(TabsInsertion {
        start: edit_start,
        end: edit_end,
        text,
        anchor,
        cursor: anchor + snippet.len(),
    })
}

struct Document<'a> {
    source: &'a str,
    forum: bool,
    ansi: bool,
    state: &'a ViewState,
    output: Vec<Block>,
    slugs: HashMap<String, usize>,
    nodes: usize,
    ansi_spans: usize,
}

impl<'a> Document<'a> {
    fn new(source: &'a str, forum: bool, ansi: bool, state: &'a ViewState) -> Self {
        Self {
            source,
            forum,
            ansi,
            state,
            output: Vec::new(),
            slugs: HashMap::new(),
            nodes: 0,
            ansi_spans: 0,
        }
    }

    fn scan(&mut self) -> Result<(), Failure> {
        if !self.forum {
            return self.render_basic(self.source, true, Some(0));
        }
        let lines = lines(self.source);
        let mut stack = Vec::<Frame>::new();
        let mut fence = None;
        let mut segment = 0;

        for line in &lines {
            if let Some((marker, minimum)) = fence {
                if fence_close(line.text, marker, minimum) {
                    fence = None;
                }
                continue;
            }
            if let Some(opened) = fence_open(line.text) {
                fence = Some(opened);
                continue;
            }

            if let Some(columns) = closing(line.text)
                && stack.last().is_some_and(|frame| frame.fence == columns)
            {
                self.render_grouped_segment(
                    &self.source[segment..line.start],
                    segment,
                    visible(&stack),
                    &stack,
                )?;
                let closed = stack.pop().ok_or(Failure)?;
                match closed.kind {
                    ContainerKind::TabItem => {
                        let content = self.output.split_off(closed.capture_start);
                        let parent = stack.last_mut().ok_or(Failure)?;
                        parent
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.index == closed.tab)
                            .ok_or(Failure)?
                            .content = content;
                    }
                    ContainerKind::Tabs => {
                        if closed.parent_visible {
                            let active = closed
                                .tabs
                                .iter()
                                .any(|tab| tab.index == closed.tab)
                                .then_some(closed.tab)
                                .or_else(|| closed.tabs.first().map(|tab| tab.index));
                            if !closed.tabs.is_empty() {
                                let mut block = Block {
                                    kind: BlockKind::Tab(
                                        closed
                                            .tabs
                                            .iter()
                                            .map(|tab| TabButton {
                                                title: tab.title.clone(),
                                                index: tab.index,
                                                selected: active == Some(tab.index),
                                            })
                                            .collect(),
                                    ),
                                    control: closed.id,
                                    group: stack
                                        .iter()
                                        .find(|frame| frame.kind == ContainerKind::Details)
                                        .map_or(0, |frame| frame.id.saturating_add(1)),
                                    ..Default::default()
                                };
                                self.attach_source(
                                    &mut block,
                                    closed.id.max(0) as usize,
                                    line.start + line.text.len(),
                                );
                                self.push(block)?;
                            }
                            if let Some(active) = active.and_then(|index| {
                                closed.tabs.into_iter().find(|tab| tab.index == index)
                            }) {
                                for block in active.content {
                                    self.restore(block)?;
                                }
                            }
                        }
                    }
                    ContainerKind::Details => {}
                }
                segment = line.start + line.text.len();
                if self.source[segment..].starts_with("\r\n") {
                    segment += 2;
                } else if self.source[segment..].starts_with('\n') {
                    segment += 1;
                }
                continue;
            }

            let Some((columns, opened)) = opening(line.text) else {
                continue;
            };
            let parent_visible = visible(&stack);
            let id = line.start.min(i32::MAX as usize) as i32;
            let parent = stack.last().map(|frame| (frame.kind, frame.fence));
            let valid = valid_container(parent, &opened, columns);
            if !valid || stack.len() >= MAX_CONTAINER_DEPTH {
                if stack.len() >= MAX_CONTAINER_DEPTH && parent_visible {
                    self.warning("markdown.depth_limit", id)?;
                }
                continue;
            }

            self.render_grouped_segment(
                &self.source[segment..line.start],
                segment,
                parent_visible,
                &stack,
            )?;
            segment = line.start + line.text.len();
            if self.source[segment..].starts_with("\r\n") {
                segment += 2;
            } else if self.source[segment..].starts_with('\n') {
                segment += 1;
            }

            match opened {
                Opening::Tabs => stack.push(Frame {
                    kind: ContainerKind::Tabs,
                    fence: columns,
                    id,
                    tab: 0,
                    expanded: true,
                    parent_visible,
                    capture_start: self.output.len(),
                    tabs: Vec::new(),
                }),
                Opening::Details(title) => {
                    let expanded = self
                        .state
                        .collapsed
                        .get(&id)
                        .is_none_or(|collapsed| !collapsed);
                    if parent_visible {
                        let mut block = Block {
                            kind: BlockKind::Details,
                            text: title,
                            control: id,
                            selected: expanded,
                            group: stack
                                .iter()
                                .find(|frame| frame.kind == ContainerKind::Details)
                                .map_or(0, |frame| frame.id.saturating_add(1)),
                            ..Default::default()
                        };
                        self.attach_source(&mut block, line.start, line.start + line.text.len());
                        self.push(block)?;
                    }
                    stack.push(Frame {
                        kind: ContainerKind::Details,
                        fence: columns,
                        id,
                        tab: 0,
                        expanded,
                        parent_visible,
                        capture_start: self.output.len(),
                        tabs: Vec::new(),
                    });
                }
                Opening::TabItem(title) => {
                    if self.nodes >= MAX_BLOCKS {
                        return Err(Failure);
                    }
                    self.nodes += 1;
                    let parent = stack.last_mut().ok_or(Failure)?;
                    let tab = parent.tabs.len() as i32;
                    parent.tabs.push(TabData {
                        title,
                        index: tab,
                        content: Vec::new(),
                    });
                    let active = self.state.tabs.get(&parent.id).copied().unwrap_or(0);
                    parent.tab = active;
                    stack.push(Frame {
                        kind: ContainerKind::TabItem,
                        fence: columns,
                        id,
                        tab,
                        expanded: true,
                        parent_visible,
                        capture_start: self.output.len(),
                        tabs: Vec::new(),
                    });
                }
            }
        }

        for frame in &mut stack {
            if frame.kind == ContainerKind::Details {
                frame.expanded = true;
                if let Some(block) = self.output.iter_mut().find(|block| {
                    block.kind_type() == BlockType::Details && block.control == frame.id
                }) {
                    block.selected = true;
                }
            }
        }
        self.render_grouped_segment(&self.source[segment..], segment, visible(&stack), &stack)?;
        self.finalize_groups();
        for frame in stack {
            if frame.kind != ContainerKind::Tabs {
                self.warning("markdown.unclosed", frame.id)?;
            } else {
                self.warning("markdown.unclosed_tabs", frame.id)?;
            }
        }
        Ok(())
    }

    fn render_grouped_segment(
        &mut self,
        source: &str,
        base: usize,
        parent_visible: bool,
        stack: &[Frame],
    ) -> Result<(), Failure> {
        let start = self.output.len();
        self.render_segment(source, base, parent_visible)?;
        if let Some(frame) = stack
            .iter()
            .find(|frame| frame.kind == ContainerKind::Details)
        {
            let key = frame.id.saturating_add(1);
            for block in &mut self.output[start..] {
                block.group = key;
            }
        }
        Ok(())
    }

    fn finalize_groups(&mut self) {
        let mut index = 0;
        while index < self.output.len() {
            if !matches!(
                self.output[index].kind_type(),
                BlockType::Callout | BlockType::Details
            ) || self.output[index].group != 0
            {
                index += 1;
                continue;
            }
            let key = self.output[index].control.saturating_add(1);
            self.output[index].group = key;
            self.output[index].group_first = true;
            let mut end = index;
            let mut cursor = index + 1;
            while cursor < self.output.len() && self.output[cursor].group == key {
                end = cursor;
                cursor += 1;
            }
            self.output[end].group_last = true;
            index = cursor;
        }
    }

    fn render_segment(
        &mut self,
        source: &str,
        base: usize,
        parent_visible: bool,
    ) -> Result<(), Failure> {
        if source.is_empty() {
            return Ok(());
        }
        if !self.forum {
            return self.render_basic(source, parent_visible, Some(base));
        }

        let lines = lines(source);
        let mut plain_start = 0;
        let mut index = 0;
        let mut fence = None;
        while index < lines.len() {
            if let Some((marker, minimum)) = fence {
                if fence_close(lines[index].text, marker, minimum) {
                    fence = None;
                }
                index += 1;
                continue;
            }
            if let Some(opened) = fence_open(lines[index].text) {
                fence = Some(opened);
                index += 1;
                continue;
            }
            let Some((kind, collapsed, title)) = callout_open(lines[index].text) else {
                index += 1;
                continue;
            };
            if plain_start < index {
                self.render_basic(
                    &source[lines[plain_start].start..lines[index].start],
                    parent_visible,
                    Some(base + lines[plain_start].start),
                )?;
            }
            let id = (base + lines[index].start).min(i32::MAX as usize) as i32;
            let expanded = !self.state.collapsed.get(&id).copied().unwrap_or(collapsed);
            if parent_visible {
                let mut block = Block {
                    kind: BlockKind::Callout,
                    level: kind,
                    text: title,
                    control: id,
                    selected: expanded,
                    ..Default::default()
                };
                self.attach_source(
                    &mut block,
                    base + lines[index].start,
                    base + lines[index].start + lines[index].text.len(),
                );
                self.push(block)?;
            }
            let mut body = String::new();
            let mut end = index + 1;
            while end < lines.len() {
                let Some(stripped) = quote_body(lines[end].text) else {
                    break;
                };
                let removed = lines[end].text.len() - stripped.len();
                body.push_str(&" ".repeat(removed));
                body.push_str(stripped);
                let line_end = lines[end].start + lines[end].text.len();
                if source[line_end..].starts_with("\r\n") {
                    body.push_str("\r\n");
                } else {
                    body.push('\n');
                }
                end += 1;
            }
            if expanded && parent_visible && !body.is_empty() {
                let start = self.output.len();
                self.render_basic(&body, true, Some(base + lines[index + 1].start))?;
                let key = id.saturating_add(1);
                for block in &mut self.output[start..] {
                    block.group = key;
                }
            }
            plain_start = end;
            index = end;
        }
        if plain_start < lines.len() {
            self.render_basic(
                &source[lines[plain_start].start..],
                parent_visible,
                Some(base + lines[plain_start].start),
            )?;
        }
        Ok(())
    }

    fn render_basic(
        &mut self,
        source: &str,
        visible: bool,
        base: Option<usize>,
    ) -> Result<(), Failure> {
        if !visible || source.is_empty() {
            return Ok(());
        }
        let options = Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TASKLISTS;
        let mut renderer = Renderer::new(self, source, options, base);
        renderer.run()
    }

    fn attach_source(&self, block: &mut Block, start: usize, end: usize) {
        let Some(raw) = self.source.get(start..end) else {
            return;
        };
        block.source_start = start;
        block.source_end = end;
        block.raw = raw.to_owned();
    }

    fn push(&mut self, mut block: Block) -> Result<(), Failure> {
        if self.nodes >= MAX_BLOCKS || self.output.len() >= MAX_BLOCKS {
            return Err(Failure);
        }
        if block.kind_type() == BlockType::Heading
            && block.anchor.is_empty()
            && !block.text.is_empty()
        {
            let base = slug(&block.text);
            let count = self.slugs.entry(base.clone()).or_default();
            block.anchor = if *count == 0 {
                base
            } else {
                format!("{base}-{}", *count)
            };
            *count += 1;
        }
        self.nodes += 1;
        self.output.push(block);
        Ok(())
    }

    fn restore(&mut self, block: Block) -> Result<(), Failure> {
        if self.output.len() >= MAX_BLOCKS {
            return Err(Failure);
        }
        self.output.push(block);
        Ok(())
    }

    fn warning(&mut self, key: &str, control: i32) -> Result<(), Failure> {
        let offset = (control.max(0) as usize).min(self.source.len());
        let line = self.source[..offset]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        self.push(Block {
            kind: BlockKind::Warning {
                line: line.to_string(),
            },
            text: key.to_owned(),
            control,
            ..Default::default()
        })
    }
}

fn visible(stack: &[Frame]) -> bool {
    stack
        .iter()
        .all(|frame| frame.expanded && (frame.kind != ContainerKind::TabItem || frame.expanded))
}

fn plain_markup(value: &str) -> String {
    let mut markup = String::with_capacity(value.len());
    escape(&mut markup, value);
    markup
}

fn quote_body(line: &str) -> Option<&str> {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = line[indent..].strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn callout_open(line: &str) -> Option<(i32, bool, String)> {
    let body = quote_body(line)?.trim_start();
    let rest = body.strip_prefix("[!")?;
    let end = rest.find(']')?;
    let kind = match rest[..end].to_ascii_uppercase().as_str() {
        "NOTE" => 0,
        "TIP" => 1,
        "IMPORTANT" => 2,
        "WARNING" => 3,
        "CRITICAL" => 4,
        _ => return None,
    };
    let tail = rest[end + 1..].trim();
    let (collapsed, title) = if let Some(title) = tail.strip_prefix('-') {
        (true, title.trim().to_owned())
    } else {
        (false, tail.to_owned())
    };
    Some((kind, collapsed, title))
}

#[derive(Clone)]
enum Style {
    Strong,
    Emphasis,
    Strike,
    Underline,
    Code,
    Link(String),
}

#[derive(Clone)]
enum ActiveStyle {
    Markdown(Style),
    Html { tag: String, style: Style },
}

impl ActiveStyle {
    fn style(&self) -> &Style {
        match self {
            Self::Markdown(style) | Self::Html { style, .. } => style,
        }
    }
}

#[derive(Default)]
struct Inline {
    text: String,
    markup: String,
    link: String,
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

    fn style(&mut self, style: &Style) {
        match style {
            Style::Strong => self.markup.push_str("**"),
            Style::Emphasis => self.markup.push('*'),
            Style::Strike => self.markup.push_str("~~"),
            Style::Underline => self.markup.push_str("<u>"),
            Style::Code => self.markup.push('`'),
            Style::Link(_) => self.markup.push('['),
        }
    }

    fn close(&mut self, style: &Style) {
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

fn escape(markup: &mut String, value: &str) {
    for character in value.chars() {
        if character.is_ascii_punctuation()
            || character.is_ascii_whitespace()
            || character == '\u{e541}'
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
    let result = result.trim_matches('-');
    if result.is_empty() {
        "section".to_owned()
    } else {
        result.to_owned()
    }
}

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
    link: String,
    depth: usize,
    indent: i32,
    quote: i32,
    range: Range<usize>,
}

struct Renderer<'a, 'document, 'source> {
    document: &'a mut Document<'document>,
    source: &'source str,
    options: Options,
    base: Option<usize>,
    current_range: Range<usize>,
    item_range: Option<Range<usize>>,
    task_range: Option<Range<usize>>,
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
    fn new(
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

    fn run(&mut self) -> Result<(), Failure> {
        let protected = super::html::protect_block_blank_lines(self.source);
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
            Event::Start(tag) => self.start(tag)?,
            Event::End(tag) => self.end(tag)?,
            Event::Text(value) => {
                if let Some(code) = self.code.as_mut() {
                    code.text.push_str(&value);
                } else {
                    self.text(&value);
                }
            }
            Event::Code(value) => self.inline().code(&value),
            Event::InlineHtml(value) => self.inline_html(&value)?,
            Event::Html(value) => {
                if let Some((html, range)) = self.html.as_mut() {
                    html.push_str(&value);
                    range.start = range.start.min(self.current_range.start);
                    range.end = range.end.max(self.current_range.end);
                } else {
                    self.html_block(&value)?;
                }
            }
            Event::SoftBreak => {
                let inline = self.inline();
                inline.text.push('\n');
                inline.markup.push('\n');
            }
            Event::HardBreak => {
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
            Event::FootnoteReference(value) => self.inline().literal(&format!("[{value}]")),
            Event::InlineMath(value) | Event::DisplayMath(value) => {
                self.inline().literal(&format!("${value}$"))
            }
        }
        Ok(())
    }

    fn inline_html(&mut self, value: &str) -> Result<(), Failure> {
        for action in super::html::inline_actions(value) {
            match action {
                super::html::InlineAction::Open { tag, kind } => {
                    let style = match kind {
                        super::html::InlineKind::Strong => Style::Strong,
                        super::html::InlineKind::Emphasis => Style::Emphasis,
                        super::html::InlineKind::Strike => Style::Strike,
                        super::html::InlineKind::Underline => Style::Underline,
                        super::html::InlineKind::Code => Style::Code,
                        super::html::InlineKind::Link(destination) => Style::Link(destination),
                    };
                    self.open_html_style(tag, style);
                }
                super::html::InlineAction::Close(tag) => self.close_html_style(&tag),
                super::html::InlineAction::Break => {
                    let inline = self.inline();
                    inline.text.push('\n');
                    inline.markup.push('\n');
                }
                super::html::InlineAction::Image { source, alt, size } => {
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
                super::html::InlineAction::Literal(value) => self.inline().literal(&value),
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
        if let Some(mut blocks) = super::html::block(
            raw,
            control_base,
            self.document.state,
            self.document.forum,
            self.document.ansi,
        ) && !blocks.is_empty()
        {
            if let (Some(base), Some(raw_source)) = (self.base, self.source.get(range.clone()))
                && let Some(first) = blocks.first_mut()
            {
                first.source_start = base + range.start;
                first.source_end = base + range.end;
                first.raw = raw_source.to_owned();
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
            text: raw.replace(super::html::BLANK_LINE_SENTINEL, "\n"),
            styled: plain_markup(&raw.replace(super::html::BLANK_LINE_SENTINEL, "\n")),
            ..Default::default()
        };
        self.push_block(block, &range)
    }

    fn start(&mut self, tag: Tag<'_>) -> Result<(), Failure> {
        match tag {
            Tag::Paragraph => {
                let marker = self.item_marker.take().unwrap_or_default();
                let range = if let Some(task) = self.task_range.take() {
                    task.start.min(self.current_range.start)..task.end.max(self.current_range.end)
                } else {
                    self.current_range.clone()
                };
                self.item_range = None;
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
                    task_range: None,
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
            Tag::List(start) => self.lists.push(List {
                ordered: start.is_some(),
                next: start.unwrap_or(1),
            }),
            Tag::Item => {
                if self.item_marker.is_some() {
                    let indent = self.lists.len().saturating_sub(1) as i32;
                    self.finish_pending_item(indent, indent.saturating_sub(1))?;
                }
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
        if matches!(self.styles.last(), Some(ActiveStyle::Markdown(_))) {
            let active = self.styles.pop().unwrap();
            if let Some(draft) = self.draft.as_mut() {
                draft.inline.close(active.style());
            }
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
        if matches {
            let active = self.styles.pop().unwrap();
            if let Some(draft) = self.draft.as_mut() {
                draft.inline.close(active.style());
            }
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
                cursor += rest.chars().next().unwrap().len_utf8();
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
        if self.draft.is_none() {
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
            self.draft = Some(Draft {
                kind,
                level,
                align: 0,
                indent: self.lists.len() as i32,
                quote: self.quotes as i32,
                marker: marker.trim_end().to_owned(),
                inline,
                range: self.task_range.take().map_or_else(
                    || self.current_range.clone(),
                    |task| {
                        task.start.min(self.current_range.start)
                            ..task.end.max(self.current_range.end)
                    },
                ),
                task_range: None,
            });
        }
        &mut self.draft.as_mut().unwrap().inline
    }

    fn finish_pending_item(&mut self, indent: i32, level: i32) -> Result<(), Failure> {
        let Some(marker) = self.item_marker.take() else {
            return Ok(());
        };
        let range = self
            .task_range
            .take()
            .or_else(|| self.item_range.take())
            .unwrap_or(0..0);
        let block = Block {
            kind: BlockKind::List,
            level,
            indent,
            quote: self.quotes as i32,
            marker: marker.trim_end().to_owned(),
            ..Default::default()
        };
        self.push_block(block, &range)
    }

    fn finish_draft(&mut self) -> Result<(), Failure> {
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

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: BlockType = BlockType::Body;
    const HEADING: BlockType = BlockType::Heading;
    const CODE: BlockType = BlockType::Code;
    const QUOTE: BlockType = BlockType::Quote;
    const LIST: BlockType = BlockType::List;
    const RULE: BlockType = BlockType::Rule;
    const TABLE: BlockType = BlockType::Table;
    const CALLOUT: BlockType = BlockType::Callout;
    const DETAILS: BlockType = BlockType::Details;
    const TAB: BlockType = BlockType::Tab;
    const IMAGE: BlockType = BlockType::Image;
    const WARNING: BlockType = BlockType::Warning;
    const ANSI: BlockType = BlockType::Ansi;

    fn kinds(blocks: &[Block]) -> Vec<BlockType> {
        blocks.iter().map(|block| block.kind_type()).collect()
    }

    fn text(blocks: &[Block]) -> String {
        blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn common_markdown_and_safe_raw_html_keep_their_content() {
        let rendered = parse(
            "# 标题\n\n正文 **粗体**、*斜体*、~~删除~~、`代码` 与 [链接](https://example.org)\n\n<script>alert(1)</script>\n\n- [x] 完成\n- [ ] 未完成\n\n| 左 | 右 |\n| --- | ---: |\n| A | B |",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        let heading = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == HEADING && block.text == "标题")
            .unwrap();
        assert_eq!(heading.styled, "__标题__");
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.text.contains("<script>"))
        );
        assert!(rendered.blocks.iter().any(|block| block.text.contains("☑")));
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.marker == "☑" && !block.styled.contains("☑"))
        );
        let table = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == TABLE)
            .unwrap();
        let table = table.table().unwrap();
        assert_eq!(table.columns, 2);
        assert_eq!(table.cells.len(), 4);
        assert!(table.cells[0].header && table.cells[1].header);
        assert_eq!(table.cells[1].alignment, 2);
        assert!(!table.cells[2].header);
        assert_eq!(table.cells[2].styled, "A");
        assert!(
            rendered
                .blocks
                .iter()
                .all(|block| !block.styled.contains("<script>"))
        );
    }

    #[test]
    fn blocks_keep_absolute_source_ranges_and_raw_table_cells() {
        let source = "# 标题\n\n| **A** | B |\n| --- | ---: |\n| x\\|y | Z |\n\n::: details 更多\n内文\n:::\n";
        let rendered = parse(source, true, false, &ViewState::default()).unwrap();
        let heading = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == HEADING)
            .unwrap();
        assert_eq!((heading.source_start, heading.source_end), (0, 9));
        assert_eq!(heading.raw, "# 标题\n");
        let table = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == TABLE)
            .unwrap();
        let table_source = "| **A** | B |\n| --- | ---: |\n| x\\|y | Z |";
        let start = source.find(table_source).unwrap();
        assert_eq!(
            (table.source_start, table.source_end),
            (start, start + table_source.len() + 1)
        );
        assert_eq!(
            table
                .table()
                .unwrap()
                .cells
                .iter()
                .map(|cell| cell.raw.as_str())
                .collect::<Vec<_>>(),
            ["**A**", "B", "x\\|y", "Z"]
        );
    }

    #[test]
    fn table_cells_keep_their_first_link_target() {
        let rendered = parse(
            "| 名称 | 地址 |\n| --- | --- |\n| 文档 | [打开](https://example.org/a?b=1) |\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        let table = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == TABLE)
            .unwrap();
        let table = table.table().unwrap();
        assert_eq!(table.cells[2].link, "");
        assert_eq!(table.cells[3].link, "https://example.org/a?b=1");

        let paragraph = parse(
            "查看 [文档](https://example.org/docs)",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        assert_eq!(paragraph.blocks[0].link, "https://example.org/docs");
    }

    #[test]
    fn quote_soft_breaks_and_task_ranges_keep_their_source() {
        let quoted = parse("> 内容\n> 1123\n", false, false, &ViewState::default()).unwrap();
        assert_eq!(quoted.blocks[0].text, "内容\n1123");
        assert_eq!(quoted.blocks[0].styled, "内容\n1123");

        let source = "- [ ] 未完成\n";
        let task = parse(source, false, false, &ViewState::default()).unwrap();
        assert_eq!(task.blocks[0].marker, "☐");
        assert_eq!(task.blocks[0].raw, "[ ] 未完成");
        assert_eq!(
            &source[task.blocks[0].source_start..task.blocks[0].source_end],
            task.blocks[0].raw
        );
    }

    #[test]
    fn basic_html_renders_as_native_markdown_blocks_without_executing_scripts() {
        let source = "<h1>标题</h1>\n\n<div align=\"center\">居中</div>\n\n<img src=\"images/a.ico\" alt=\"图标\" width=\"\">\n\n<div align=\"center\"><img src='images/b.png' alt='居中图' style='width: 120px; height: auto; max-width: 100%'></div>\n\n<script>alert(1)</script>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let heading = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == HEADING)
            .unwrap();
        assert_eq!(heading.text, "标题");
        assert_eq!(heading.level, 1);
        assert_eq!(heading.align, 0);
        let centered = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == BODY && block.text == "居中")
            .unwrap();
        assert_eq!(centered.align, 1);
        let image = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == IMAGE && block.source() == "images/a.ico")
            .unwrap();
        assert_eq!(image.text, "图标");
        assert_eq!(image.image().unwrap().width_request, 0);
        let centered_image = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == IMAGE && block.source() == "images/b.png")
            .unwrap();
        assert_eq!(centered_image.align, 1);
        assert_eq!(centered_image.text, "居中图");
        assert_eq!(centered_image.image().unwrap().width_request, 120);
        assert_eq!(centered_image.image().unwrap().height_request, 0);
        assert_eq!(centered_image.image().unwrap().max_width_percent, 100);
        let script = rendered
            .blocks
            .iter()
            .find(|block| block.text.contains("<script>"))
            .unwrap();
        assert_eq!(script.kind_type(), BODY);
        assert!(script.styled.contains("alert"));
    }

    #[test]
    fn inline_html_uses_native_styles_links_breaks_and_images() {
        let source = "前 <b>粗体</b>、<strong>强调</strong>、<i>斜体</i>、<em>重点</em>、<u>下划线</u>、<s>删除</s>、<del>旧值</del>、<code>x()</code>、<a href=\"https://example.org/a?b=1&amp;c=2\">链接</a><br>换行 <span>普通</span><img src=\"images/c.png\" alt=\"行内图\" width=\"96\" style=\"max-width: 100%\">";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let block = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == BODY)
            .unwrap();
        assert!(block.styled.contains("**粗体**"));
        assert!(block.styled.contains("**强调**"));
        assert!(block.styled.contains("*斜体*"));
        assert!(block.styled.contains("*重点*"));
        assert!(block.styled.contains("<u>下划线</u>"));
        assert!(block.styled.contains("~~删除~~"));
        assert!(block.styled.contains("~~旧值~~"));
        assert!(block.styled.contains("`x&#40;&#41;`"));
        assert!(
            block
                .styled
                .contains("[链接](<https://example.org/a?b=1&amp;c=2>)")
        );
        assert!(block.text.contains('\n'));
        assert!(block.text.contains("普通"));
        assert_eq!(block.link, "https://example.org/a?b=1&c=2");
        let image = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == IMAGE)
            .unwrap();
        assert_eq!(image.source(), "images/c.png");
        assert_eq!(image.text, "行内图");
        assert_eq!(image.image().unwrap().width_request, 96);
        assert_eq!(image.image().unwrap().max_width_percent, 100);
    }

    #[test]
    fn html_headings_lists_quotes_code_rules_and_details_map_to_native_blocks() {
        let source = "<h2 align=\"right\">标题</h2><blockquote>引用 <b>重点</b></blockquote><ul><li>甲</li><li>乙</li></ul><ol start=\"3\"><li>丙</li></ol><pre>fn main() {}</pre><hr><details open><summary>更多</summary><p align=\"center\">正文</p></details><details><summary>默认折叠</summary><p>隐藏内容</p></details>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let heading = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == HEADING)
            .unwrap();
        assert_eq!(
            (heading.level, heading.align, heading.text.as_str()),
            (2, 2, "标题")
        );
        let quote = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == QUOTE)
            .unwrap();
        assert_eq!(quote.quote, 1);
        assert!(quote.styled.contains("**重点**"));
        let lists = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == LIST)
            .collect::<Vec<_>>();
        assert_eq!(lists.len(), 3);
        assert_eq!(lists[0].marker, "•");
        assert_eq!(lists[2].marker, "3.");
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == CODE && block.text == "fn main() {}")
        );
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == RULE)
        );
        let details = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == DETAILS)
            .collect::<Vec<_>>();
        assert_eq!(details.len(), 2);
        assert!(details[0].selected);
        assert!(!details[1].selected);
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.text == "正文" && block.align == 1)
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.text.contains("隐藏内容"))
        );
        let mut state = ViewState::default();
        state.collapsed.insert(details[1].control, false);
        let expanded = parse(source, false, false, &state).unwrap();
        assert!(
            expanded
                .blocks
                .iter()
                .any(|block| block.text.contains("隐藏内容"))
        );
    }

    #[test]
    fn html_images_keep_center_and_width_across_remote_sources_and_container_blank_lines() {
        let source = "<img src=\"https://images.invalid/one.png\" align=\"center\" width=\"100\">\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/two.png\" width=\"50\">\n\n</div>\n\n<details open>\n<summary>更多</summary>\n\n<p align=\"center\">正文</p>\n\n</details>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let images = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == IMAGE)
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].source(), "https://images.invalid/one.png");
        assert_eq!(
            (images[0].align, images[0].image().unwrap().width_request),
            (1, 100)
        );
        assert_eq!(images[1].source(), "https://images.invalid/two.png");
        assert_eq!(
            (images[1].align, images[1].image().unwrap().width_request),
            (1, 50)
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
        );
        let details = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == DETAILS)
            .unwrap();
        assert!(details.selected);
        assert_eq!(details.text, "更多");
        assert!(
            rendered
                .blocks
                .iter()
                .any(|block| block.text == "正文" && block.align == 1)
        );
    }

    #[test]
    fn html_container_keeps_markdown_and_image_order() {
        let source = "<div align=\"center\">\n\n<img src=\"https://images.invalid/logo.png\">\n\n# Casurea Tools\n\n多功能 **重点** 工具箱\n\n[快速开始](#快速开始) · [使用说明](#使用说明)\n\n</div>\n\n<div align=\"center\">\n\n<img src=\"https://images.invalid/body.png\">\n\n\n12\n12\n12\n\n</div>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        assert_eq!(
            kinds(&rendered.blocks),
            [IMAGE, HEADING, BODY, BODY, IMAGE, BODY]
        );
        assert_eq!(
            rendered.blocks[0].source(),
            "https://images.invalid/logo.png"
        );
        assert_eq!(rendered.blocks[1].text, "Casurea Tools");
        assert!(rendered.blocks[2].styled.contains("**重点**"));
        assert!(
            rendered.blocks[3]
                .styled
                .contains("[快速开始](<#快速开始>)")
        );
        assert_eq!(
            rendered.blocks[4].source(),
            "https://images.invalid/body.png"
        );
        assert!(rendered.blocks[5].text.contains("12\n12\n12"));
        assert!(rendered.blocks.iter().all(|block| block.align == 1));
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
        );
    }

    #[test]
    fn html_list_items_keep_mixed_image_and_markdown_order() {
        let source = "<ul><li><img src=\"https://images.invalid/first.png\"> **甲**</li><li>乙 <img src=\"https://images.invalid/second.png\"> 丙</li></ul>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        assert_eq!(kinds(&rendered.blocks), [IMAGE, BODY, LIST, IMAGE, BODY]);
        assert_eq!(
            rendered.blocks[0].source(),
            "https://images.invalid/first.png"
        );
        assert_eq!(rendered.blocks[0].marker, "•");
        assert!(rendered.blocks[1].styled.contains("**甲**"));
        assert_eq!(rendered.blocks[2].text, "• 乙");
        assert_eq!(
            rendered.blocks[3].source(),
            "https://images.invalid/second.png"
        );
        assert_eq!(rendered.blocks[4].text, "丙");
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.marker == "•")
                .count(),
            2
        );
    }

    #[test]
    fn html_blank_line_protection_does_not_change_fenced_code() {
        let source = "```html\n<div align=\"center\">\n\n正文\n\n</div>\n```\n";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let code = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == CODE)
            .unwrap();
        assert_eq!(code.text, "<div align=\"center\">\n\n正文\n\n</div>");
    }

    #[test]
    fn html_details_renders_nested_markdown_fences_after_blank_lines() {
        let source = "<details>\n<summary>展开完整源码目录</summary>\n\n```text\nfn main() {\n\n}\n```\n\n</details>";
        let collapsed = parse(source, false, false, &ViewState::default()).unwrap();
        let header = collapsed
            .blocks
            .iter()
            .find(|block| block.kind_type() == DETAILS)
            .unwrap();
        assert!(!header.selected);
        let mut state = ViewState::default();
        state.collapsed.insert(header.control, false);
        let expanded = parse(source, false, false, &state).unwrap();
        let details = expanded
            .blocks
            .iter()
            .find(|block| block.kind_type() == DETAILS)
            .unwrap();
        assert!(details.selected);
        let code = expanded
            .blocks
            .iter()
            .find(|block| block.kind_type() == CODE)
            .unwrap();
        assert_eq!(code.text, "fn main() {\n\n}");
        assert_eq!(code.group, details.group);
        assert!(
            !expanded
                .blocks
                .iter()
                .any(|block| block.text.contains("```"))
        );
    }

    #[test]
    fn html_inline_styles_recover_crossed_end_tags_without_leaking_styles() {
        let source = "<b><i><u><s>111</s></u></i></b> <b><i>222</b></i>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let block = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == BODY)
            .unwrap();
        assert_eq!(block.text, "111 222");
        assert!(block.styled.contains("***<u>~~111~~</u>***"));
        assert!(block.styled.contains("***222***"));
        assert!(!block.styled.contains("</b>"));
        assert!(!block.styled.contains("</i>"));
    }

    #[test]
    fn html_block_stack_never_skips_an_unclosed_inner_container() {
        let source = "<div align=\"center\">外层<div>内层</div>";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let bodies = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == BODY)
            .collect::<Vec<_>>();
        assert_eq!(bodies.len(), 2);
        assert_eq!(
            bodies
                .iter()
                .map(|block| (block.text.as_str(), block.align))
                .collect::<Vec<_>>(),
            [("外层", 1), ("内层", 1)]
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.text.contains("<div") || block.text.contains("</div>"))
        );
    }

    #[test]
    fn forum_groups_wrap_headers_and_bodies_in_one_container() {
        let source = "> [!NOTE]\n> 提示正文\n\n::: details 更多\n详情正文\n\n- 项\n:::\n";
        let rendered = parse(source, true, false, &ViewState::default()).unwrap();
        for header_kind in [CALLOUT, DETAILS] {
            let header_index = rendered
                .blocks
                .iter()
                .position(|block| block.kind_type() == header_kind)
                .unwrap();
            let header = &rendered.blocks[header_index];
            assert_ne!(header.group, 0);
            assert!(header.group_first);
            assert!(!header.group_last);
            let body = &rendered.blocks[header_index + 1];
            assert_eq!(body.group, header.group);
            let last = rendered
                .blocks
                .iter()
                .skip(header_index + 1)
                .take_while(|block| block.group == header.group)
                .last()
                .unwrap();
            assert!(last.group_last);
        }

        let mut state = ViewState::default();
        state.collapsed.insert(0, true);
        let collapsed = parse("::: details 更多\n正文\n:::\n", true, false, &state).unwrap();
        assert_eq!(collapsed.blocks.len(), 1);
        assert_ne!(collapsed.blocks[0].group, 0);
        assert!(collapsed.blocks[0].group_first && collapsed.blocks[0].group_last);
    }

    #[test]
    fn table_cells_capture_their_first_image_target() {
        let rendered = parse(
            "| 名称 | 图片 |\n| --- | --- |\n| A | ![替代](images/a.png) ![忽略](images/b.png) |\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        let table = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == TABLE)
            .unwrap();
        let table = table.table().unwrap();
        assert_eq!(table.cells[3].image_source, "images/a.png");
        assert_eq!(table.cells[3].styled, "替代&#32;忽略");
    }

    #[test]
    fn quotes_lists_and_fenced_code_keep_their_structure() {
        let rendered = parse(
            "> - 项目\n>   - [x] 子项\n>\n>   ```rust\n>   let value = 1;\n>   ```\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        let child = rendered
            .blocks
            .iter()
            .find(|block| block.text.contains("子项"))
            .unwrap();
        assert_eq!(child.kind_type(), QUOTE);
        assert_eq!(child.quote, 1);
        assert_eq!(child.indent, 2);
        assert_eq!(child.marker, "☑");
        let code = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == CODE)
            .unwrap();
        assert_eq!(code.quote, 1);
        assert_eq!(code.indent, 1);
        assert_eq!(code.language(), "rust");
    }

    #[test]
    fn tight_list_styles_and_linked_images_keep_their_markers() {
        let rendered = parse(
            "- **粗体** 与 [链接](https://example.org)\n- [![替代](source.png)](https://example.org/image)\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        assert_eq!(kinds(&rendered.blocks), [LIST, IMAGE]);
        let text = &rendered.blocks[0];
        assert_eq!(text.marker, "•");
        assert!(text.styled.contains("**粗体**"));
        assert!(text.styled.contains("[链接](<https://example.org>)"));
        let image = &rendered.blocks[1];
        assert_eq!(image.marker, "•");
        assert_eq!(image.text, "替代");
        assert_eq!(image.source(), "source.png");
        assert_eq!(image.anchor, "https://example.org/image");
    }

    #[test]
    fn bare_http_and_www_links_become_clickable_without_consuming_punctuation() {
        let rendered = parse(
            "访问 https://example.org/a，以及 www.example.org。",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        assert_eq!(rendered.blocks.len(), 1);
        assert_eq!(
            rendered.blocks[0].text,
            "访问 https://example.org/a，以及 www.example.org。"
        );
        assert!(rendered.blocks[0].styled.contains(
            "[https&#58;&#47;&#47;example&#46;org&#47;a](<https://example.org/a>)，以及"
        ));
        assert!(
            rendered.blocks[0]
                .styled
                .contains("[www&#46;example&#46;org](<https://www.example.org>)。")
        );
    }

    #[test]
    fn empty_items_and_empty_parents_keep_their_markers() {
        let rendered = parse(
            "-\n- [ ]\n-\n  - 子项\n",
            false,
            false,
            &ViewState::default(),
        )
        .unwrap();
        assert_eq!(kinds(&rendered.blocks), [LIST, LIST, LIST, LIST]);
        assert_eq!(
            rendered
                .blocks
                .iter()
                .map(|block| block.marker.as_str())
                .collect::<Vec<_>>(),
            ["•", "☐", "•", "•"]
        );
        assert_eq!(rendered.blocks[2].indent, 1);
        assert_eq!(rendered.blocks[3].indent, 2);
        assert_eq!(rendered.blocks[3].text, "• 子项");
    }

    #[test]
    fn forum_switch_controls_callouts_details_and_tabs() {
        let source = "> [!WARNING]- 注意\n> 内容\n\n:::: tabs\n::: tab-item 甲\nA\n:::\n::: tab-item 乙\nB\n:::\n::::\n\n::: details 更多\nC\n:::\n";
        let off = parse(source, false, false, &ViewState::default()).unwrap();
        assert!(
            !kinds(&off.blocks)
                .iter()
                .any(|kind| [CALLOUT, DETAILS, TAB].contains(kind))
        );
        let on = parse(source, true, false, &ViewState::default()).unwrap();
        assert_eq!(
            kinds(&on.blocks)
                .iter()
                .filter(|kind| [CALLOUT, DETAILS, TAB].contains(kind))
                .count(),
            3
        );
        let tabs = on
            .blocks
            .iter()
            .find(|block| block.kind_type() == TAB)
            .unwrap();
        assert_eq!(tabs.tabs().len(), 2);
        assert!(tabs.tabs()[0].selected);
        assert!(!tabs.tabs()[1].selected);
        assert!(!text(&on.blocks).contains("内容"));
        assert!(text(&on.blocks).contains("A"));
        assert!(!text(&on.blocks).contains("B"));
    }

    #[test]
    fn same_fence_details_close_in_stack_order() {
        let rendered = parse(
            "::: details 外层\n外层正文\n::: details 内层\n内层正文\n:::\n:::\n",
            true,
            false,
            &ViewState::default(),
        )
        .unwrap();
        let details = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == DETAILS)
            .collect::<Vec<_>>();
        assert_eq!(details.len(), 2);
        assert!(details.iter().all(|block| block.selected));
        assert!(text(&rendered.blocks).contains("内层正文"));
    }

    #[test]
    fn details_remember_their_collapsed_state_without_losing_the_body() {
        let source = "::: details 更多\n正文\n:::\n";
        let mut state = ViewState::default();
        state.collapsed.insert(0, true);
        let collapsed = parse(source, true, false, &state).unwrap();
        assert_eq!(collapsed.blocks.len(), 1);
        assert_eq!(collapsed.blocks[0].kind_type(), DETAILS);
        assert!(!collapsed.blocks[0].selected);

        state.collapsed.insert(0, false);
        let expanded = parse(source, true, false, &state).unwrap();
        assert!(expanded.blocks[0].selected);
        assert!(text(&expanded.blocks).contains("正文"));
    }

    #[test]
    fn callout_markers_inside_fences_stay_in_code() {
        let rendered = parse(
            "```md\n> [!NOTE]\n> 示例正文\n```\n\n> [!NOTE]\n> 真正提示\n",
            true,
            false,
            &ViewState::default(),
        )
        .unwrap();
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == CALLOUT)
                .count(),
            1
        );
        let code = rendered
            .blocks
            .iter()
            .find(|block| block.kind_type() == CODE)
            .unwrap();
        assert!(code.text.contains("> [!NOTE]"));
        assert!(text(&rendered.blocks).contains("真正提示"));
    }

    #[test]
    fn callout_without_a_body_does_not_read_past_the_source() {
        let rendered = parse("> [!NOTE]", true, false, &ViewState::default()).unwrap();
        assert_eq!(kinds(&rendered.blocks), [CALLOUT]);
        assert_eq!(rendered.blocks[0].level, 0);
    }

    #[test]
    fn an_invalid_remembered_tab_falls_back_to_the_first_item() {
        let mut state = ViewState::default();
        state.tabs.insert(0, 99);
        let rendered = parse(
            ":::: tabs\n::: tab-item 甲\n甲正文\n:::\n::: tab-item 乙\n乙正文\n:::\n::::\n",
            true,
            false,
            &state,
        )
        .unwrap();
        let tabs = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .collect::<Vec<_>>();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].tabs().len(), 2);
        assert!(tabs[0].tabs()[0].selected);
        assert!(!tabs[0].tabs()[1].selected);
        assert!(text(&rendered.blocks).contains("甲正文"));
        assert!(!text(&rendered.blocks).contains("乙正文"));
    }

    #[test]
    fn container_closures_follow_the_nearest_exact_fence() {
        let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层甲\nA\n:::\n::: tab-item 内层乙\nB\n:::\n::::\n:::::\n::::: tab-item 外层二\nC\n:::::\n::::::\n";
        let rendered = parse(source, true, false, &ViewState::default()).unwrap();
        assert_eq!(
            kinds(&rendered.blocks)
                .iter()
                .filter(|kind| **kind == TAB)
                .count(),
            2
        );
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .map(|block| block.tabs().len())
                .sum::<usize>(),
            4
        );
        assert!(text(&rendered.blocks).contains("A"));
        assert!(!text(&rendered.blocks).contains("C"));
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );

        let mut state = ViewState::default();
        state.tabs.insert(0, 1);
        let second = parse(source, true, false, &state).unwrap();
        assert!(text(&second.blocks).contains("C"));
        assert!(!text(&second.blocks).contains("A"));
    }

    fn insert_tabs(source: &str, start: usize, end: usize) -> (String, TabsInsertion) {
        let snippet =
            ":::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::";
        let insertion = tabs_insertion(source, start, end, snippet).expect("应当扩展外层 Tabs");
        let mut result = String::new();
        result.push_str(&source[..insertion.start]);
        result.push_str(&insertion.text);
        result.push_str(&source[insertion.end..]);
        assert_eq!(&result[insertion.anchor..insertion.cursor], snippet);
        (result, insertion)
    }

    #[test]
    fn inserting_tabs_inside_written_tabs_expands_outer_fences() {
        let source = ":::: tabs\n::: tab-item 外层\n插入点\n:::\n::::\n";
        let offset = source.find("插入点").unwrap();
        let (result, insertion) = insert_tabs(source, offset, offset + "插入点".len());
        assert_eq!(
            result,
            ":::::: tabs\n::::: tab-item 外层\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::::\n"
        );
        assert_eq!(insertion.start, 0);
        assert_eq!(insertion.end, source.trim_end().len());
        let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .count(),
            2
        );
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .map(|block| block.tabs().len())
                .sum::<usize>(),
            3
        );
        assert!(text(&rendered.blocks).contains("新内容"));
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn inserting_tabs_synchronizes_sibling_tab_item_fences() {
        let source =
            ":::: tabs\n::: tab-item 新甲\n插入点\n:::\n::: tab-item 新乙\n第二正文\n:::\n::::\n";
        let offset = source.find("插入点").unwrap();
        let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
        assert_eq!(
            result,
            ":::::: tabs\n::::: tab-item 新甲\n:::: tabs\n::: tab-item 新甲\n新内容\n:::\n::: tab-item 新乙\n新内容\n:::\n::::\n:::::\n::::: tab-item 新乙\n第二正文\n:::::\n::::::\n"
        );
        let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
        let tabs = rendered
            .blocks
            .iter()
            .filter(|block| block.kind_type() == TAB)
            .collect::<Vec<_>>();
        assert_eq!(
            tabs.iter()
                .map(|block| block.tabs().len())
                .collect::<Vec<_>>(),
            [2, 2]
        );
        assert_eq!(
            tabs[0]
                .tabs()
                .iter()
                .map(|item| item.title.as_str())
                .collect::<Vec<_>>(),
            ["新甲", "新乙"]
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn inserting_tabs_accumulates_colons_across_existing_nested_tabs() {
        let source = ":::::: tabs\n::::: tab-item 外层\n外层\n\n:::: tabs\n::: tab-item 内层\n插入点\n:::\n::::\n:::::\n::::::\n";
        let offset = source.find("插入点").unwrap();
        let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
        assert!(result.starts_with(":::::::: tabs\n::::::: tab-item 外层\n"));
        assert!(result.contains("\n:::::: tabs\n::::: tab-item 内层\n"));
        assert!(result.ends_with("\n:::::\n::::::\n:::::::\n::::::::\n"));
        let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .count(),
            3
        );
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .map(|block| block.tabs().len())
                .sum::<usize>(),
            4
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn inserting_tabs_inside_details_expands_every_enclosing_fence() {
        let source = ":::: tabs\n::: tab-item 外层\n::: details 更多\n插入点\n:::\n:::\n::::\n";
        let offset = source.find("插入点").unwrap();
        let (result, _) = insert_tabs(source, offset, offset + "插入点".len());
        assert!(
            result.starts_with(":::::: tabs\n::::: tab-item 外层\n::::: details 更多\n:::: tabs\n")
        );
        assert!(result.ends_with("\n::::\n:::::\n:::::\n::::::\n"));
        let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == TAB)
                .count(),
            2
        );
        assert_eq!(
            rendered
                .blocks
                .iter()
                .filter(|block| block.kind_type() == DETAILS)
                .count(),
            1
        );
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn inserting_tabs_preserves_crlf_and_replaces_selection() {
        let source = ":::: tabs\r\n::: tab-item 外层\r\n旧文本\r\n:::\r\n::::\r\n";
        let start = source.find("旧文本").unwrap();
        let end = start + "旧文本".len();
        let (result, insertion) = insert_tabs(source, start, end);
        assert!(result.starts_with(":::::: tabs\r\n::::: tab-item 外层\r\n:::: tabs\n"));
        assert!(result.ends_with("\n::::\r\n:::::\r\n::::::\r\n"));
        assert!(!result.contains("旧文本"));
        assert_eq!(
            insertion.anchor,
            ":::::: tabs\r\n::::: tab-item 外层\r\n".len()
        );
        let rendered = parse(&result, true, false, &ViewState::default()).unwrap();
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn inserting_tabs_skips_expansion_outside_valid_content_contexts() {
        let snippet = ":::: tabs\n::: tab-item 新\n内容\n:::\n::::";
        let plain = "插入点";
        let offset = plain.find("插入点").unwrap();
        assert!(tabs_insertion(plain, offset, offset, snippet).is_none());

        let fenced = ":::: tabs\n::: tab-item 外层\n```\n插入点\n```\n:::\n::::\n";
        let offset = fenced.find("插入点").unwrap();
        assert!(tabs_insertion(fenced, offset, offset, snippet).is_none());

        let direct = ":::: tabs\n插入点\n::::\n";
        let offset = direct.find("插入点").unwrap();
        assert!(tabs_insertion(direct, offset, offset, snippet).is_none());

        let on_fence = ":::: tabs\n::: tab-item 外层\n:::\n::::\n";
        assert!(tabs_insertion(on_fence, 0, 0, snippet).is_none());
    }

    #[test]
    fn short_or_malformed_fences_remain_readable() {
        let source = ":: tab-item 不识别\n后续正文\n\n::: tabs\n仍然保留\n";
        let rendered = parse(source, true, false, &ViewState::default()).unwrap();
        assert!(text(&rendered.blocks).contains(":: tab-item 不识别"));
        assert!(text(&rendered.blocks).contains("::: tabs"));
        assert!(text(&rendered.blocks).contains("仍然保留"));
        assert!(
            !rendered
                .blocks
                .iter()
                .any(|block| block.kind_type() == WARNING)
        );
    }

    #[test]
    fn unclosed_valid_containers_keep_their_body_and_report_the_position() {
        let rendered = parse("::: details 更多\n正文", true, false, &ViewState::default()).unwrap();
        assert!(text(&rendered.blocks).contains("更多"));
        assert!(text(&rendered.blocks).contains("正文"));
        assert!(rendered.blocks.iter().any(|block| {
            block.kind_type() == WARNING
                && block.text == "markdown.unclosed"
                && block.control == 0
                && block.source() == "1"
        }));
    }

    #[test]
    fn table_cells_are_bounded() {
        let mut source = String::from("| 列 |\n| --- |\n");
        for _ in 0..MAX_TABLE_CELLS {
            source.push_str("| 值 |\n");
        }
        assert!(parse(&source, false, false, &ViewState::default()).is_err());
    }

    #[test]
    fn tab_items_share_the_document_node_budget() {
        let mut source = String::from(":::: tabs\n");
        for index in 0..=MAX_BLOCKS {
            write!(source, "::: tab-item {index}\n:::\n").unwrap();
        }
        source.push_str("::::\n");
        assert!(parse(&source, true, false, &ViewState::default()).is_err());
    }

    #[test]
    fn ansi_spans_share_the_document_budget_across_tabs() {
        let alternating = "\u{1b}[31mX\u{1b}[0m\u{1b}[32mX\u{1b}[0m".repeat(4_096);
        let source = format!(
            ":::: tabs\n::: tab-item 甲\n```ansi\n{alternating}\n```\n:::\n::: tab-item 乙\n```ansi\n{alternating}\n```\n:::\n::: tab-item 丙\n```ansi\n\u{1b}[31mX\u{1b}[0m\n```\n:::\n::::\n"
        );
        assert!(parse(&source, true, true, &ViewState::default()).is_err());
    }

    #[test]
    fn ansi_only_applies_to_enabled_ansi_fences() {
        let source = "正文 `\\x1b[31m`\n\n```ansi\n\\x1b[1;31m红\\x1b[0m\n```\n\n```rust\n\\x1b[31m不解析\n```";
        let off = parse(source, false, false, &ViewState::default()).unwrap();
        assert!(!kinds(&off.blocks).contains(&ANSI));
        let on = parse(source, false, true, &ViewState::default()).unwrap();
        assert_eq!(
            kinds(&on.blocks)
                .iter()
                .filter(|kind| **kind == ANSI)
                .count(),
            1
        );
        let span = &on
            .blocks
            .iter()
            .find(|block| block.kind_type() == ANSI)
            .unwrap()
            .ansi()[0];
        assert!(span.bold);
        assert_eq!(span.foreground, Some([205, 49, 49]));
        assert!(
            on.blocks
                .iter()
                .any(|block| block.kind_type() == CODE && block.text.contains("\\x1b[31m不解析"))
        );
    }

    #[test]
    fn block_type_ids_keep_the_interface_order() {
        let ids = [
            BODY,
            HEADING,
            CODE,
            QUOTE,
            LIST,
            RULE,
            TABLE,
            CALLOUT,
            DETAILS,
            TAB,
            IMAGE,
            WARNING,
            ANSI,
            BlockType::ImageBlocked,
            BlockType::ImageError,
        ]
        .map(BlockType::id);
        assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    }

    #[test]
    fn image_state_changes_keep_the_source_and_size_request() {
        let source = "<img src=\"https://example.org/a.png\" width=\"120\">";
        let rendered = parse(source, false, false, &ViewState::default()).unwrap();
        let mut blocked = rendered.blocks[0].clone();
        blocked.set_image_blocked("https://blocked.example/b.png".to_owned());
        assert_eq!(blocked.kind_type(), BlockType::ImageBlocked);
        assert_eq!(blocked.source(), "https://blocked.example/b.png");
        assert_eq!(blocked.image().unwrap().width_request, 120);

        let mut failed = rendered.blocks[0].clone();
        failed.set_image_error("markdown.image_decode");
        assert_eq!(failed.kind_type(), BlockType::ImageError);
        assert_eq!(failed.source(), "https://example.org/a.png");
        assert_eq!(failed.image().unwrap().width_request, 120);
        assert_eq!(failed.text, "markdown.image_decode");
    }
}
