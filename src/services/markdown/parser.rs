mod inline;
mod model;
mod render;

#[cfg(test)]
mod tests;

use self::{inline::slug, render::Renderer};
pub(crate) use model::{
    Block, BlockKind, BlockType, Failure, ImageData, Rendered, TabButton, ViewState,
};
use pulldown_cmark::Options;
use std::collections::{BTreeMap, HashMap};

pub(crate) const MAX_CONTAINER_DEPTH: usize = 32;
const MAX_BLOCKS: usize = 4096;
const MAX_ANSI_SPANS: usize = 16_384;
pub(super) const MAX_TABLE_COLUMNS: usize = 64;
pub(super) const MAX_TABLE_CELLS: usize = 16_384;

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
        let mut block = Block {
            kind: BlockKind::Warning {
                line: line.to_string(),
            },
            text: key.to_owned(),
            control,
            ..Default::default()
        };
        let start = self.source[..offset]
            .rfind('\n')
            .map_or(0, |position| position + 1);
        let end = self.source[offset..]
            .find(['\r', '\n'])
            .map_or(self.source.len(), |position| offset + position);
        self.attach_source(&mut block, start, end);
        self.push(block)
    }
}

fn visible(stack: &[Frame]) -> bool {
    stack
        .iter()
        .all(|frame| frame.expanded && (frame.kind != ContainerKind::TabItem || frame.expanded))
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
