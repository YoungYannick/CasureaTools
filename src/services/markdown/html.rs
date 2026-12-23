use super::parser::{Block, BlockKind, ImageData, ViewState};
use htmlparser::{ElementEnd, Token, Tokenizer};
use std::fmt::Write;

pub(super) const BLANK_LINE_SENTINEL: char = '\u{7f}';
const BLANK_LINE_SENTINEL_TEXT: &str = "\u{7f}";

#[derive(Clone)]
enum Node {
    Text(String),
    Element(Element),
}

#[derive(Clone)]
struct Element {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    offset: usize,
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn align(&self, inherited: i32) -> i32 {
        if self.tag == "center" {
            return 1;
        }
        if let Some(value) = self.attr("align") {
            match value.trim().to_ascii_lowercase().as_str() {
                "center" => return 1,
                "right" => return 2,
                "left" => return 0,
                _ => {}
            }
        }
        if let Some(style) = self.attr("style") {
            let mut block = false;
            let mut margin_center = false;
            let mut left_auto = false;
            let mut right_auto = false;
            for declaration in style.split(';') {
                let Some((key, value)) = declaration.split_once(':') else {
                    continue;
                };
                let key = key.trim().to_ascii_lowercase();
                let value = value.trim().to_ascii_lowercase();
                if key == "text-align" {
                    match value.as_str() {
                        "center" => return 1,
                        "right" => return 2,
                        "left" => return 0,
                        _ => {}
                    }
                } else if key == "display" && value == "block" {
                    block = true;
                } else if key == "margin" {
                    let parts = value.split_whitespace().collect::<Vec<_>>();
                    margin_center = matches!(parts.as_slice(), ["0" | "0px", "auto"])
                        || matches!(parts.as_slice(), ["auto"]);
                } else if key == "margin-left" && value == "auto" {
                    left_auto = true;
                } else if key == "margin-right" && value == "auto" {
                    right_auto = true;
                }
            }
            if block && (margin_center || (left_auto && right_auto)) {
                return 1;
            }
        }
        inherited
    }
}

pub(super) enum InlineKind {
    Strong,
    Emphasis,
    Strike,
    Underline,
    Code,
    Link(String),
}

pub(super) enum InlineAction {
    Open {
        tag: String,
        kind: InlineKind,
    },
    Close(String),
    Break,
    Image {
        source: String,
        alt: String,
        size: ImageSize,
    },
    Literal(String),
}

pub(super) fn protect_block_blank_lines(source: &str) -> String {
    let mut protected = source.to_owned();
    let mut stack = Vec::<String>::new();
    let mut fence = None::<(u8, usize)>;
    let mut line_start = 0usize;
    for line in source.split_inclusive('\n') {
        let text = line.trim_end_matches(['\r', '\n']);
        if stack.is_empty() {
            if let Some((marker, minimum)) = fence {
                if fence_closes(text, marker, minimum) {
                    fence = None;
                }
                line_start += line.len();
                continue;
            }
            if let Some(opened) = fence_opening(text) {
                fence = Some(opened);
                line_start += line.len();
                continue;
            }
        }
        if text.trim_matches([' ', '\t']).is_empty() {
            if !stack.is_empty()
                && let Some(ending) = line.bytes().position(|byte| matches!(byte, b'\r' | b'\n'))
            {
                let index = line_start + ending;
                protected.replace_range(index..index + 1, BLANK_LINE_SENTINEL_TEXT);
            }
            line_start += line.len();
            continue;
        }
        if !stack.is_empty() || starts_html_block(text) {
            update_container_stack(text, &mut stack);
        }
        line_start += line.len();
    }
    protected
}

fn starts_html_block(line: &str) -> bool {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    indent <= 3 && line[indent..].starts_with('<')
}

fn fence_opening(line: &str) -> Option<(u8, usize)> {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line.as_bytes()[indent..];
    let marker = *rest.first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let count = rest.iter().take_while(|byte| **byte == marker).count();
    (count >= 3).then_some((marker, count))
}

fn fence_closes(line: &str, marker: u8, minimum: usize) -> bool {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    if indent > 3 {
        return false;
    }
    let rest = &line.as_bytes()[indent..];
    let count = rest.iter().take_while(|byte| **byte == marker).count();
    count >= minimum
        && rest[count..]
            .iter()
            .all(|byte| *byte == b' ' || *byte == b'\t')
}

fn update_container_stack(line: &str, stack: &mut Vec<String>) {
    let mut pending = None::<String>;
    for token in Tokenizer::from_fragment(line, 0..line.len()).flatten() {
        match token {
            Token::ElementStart { local, .. } => {
                pending = Some(local.to_ascii_lowercase());
            }
            Token::ElementEnd {
                end: ElementEnd::Open,
                ..
            } => {
                if let Some(tag) = pending.take()
                    && protects_blank_lines(&tag)
                {
                    stack.push(tag);
                }
            }
            Token::ElementEnd {
                end: ElementEnd::Empty,
                ..
            } => pending = None,
            Token::ElementEnd {
                end: ElementEnd::Close(_, local),
                ..
            } => {
                let tag = local.to_ascii_lowercase();
                if stack.last().is_some_and(|open| open == &tag) {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
}

fn protects_blank_lines(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "center"
            | "details"
            | "blockquote"
            | "ul"
            | "ol"
            | "li"
            | "p"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "pre"
            | "summary"
            | "script"
            | "style"
            | "iframe"
            | "object"
    )
}

pub(super) fn inline_actions(value: &str) -> Vec<InlineAction> {
    let trimmed = value.trim();
    if let Some(closing) = trimmed.strip_prefix("</") {
        let tag = closing.trim_end_matches('>').trim();
        if let Some(tag) = inline_family(tag) {
            return vec![InlineAction::Close(tag.to_owned())];
        }
        return if matches!(
            tag.to_ascii_lowercase().as_str(),
            "span" | "small" | "big" | "font"
        ) {
            Vec::new()
        } else {
            vec![InlineAction::Literal(value.to_owned())]
        };
    }
    let mut actions = Vec::new();
    let mut pending: Option<(String, Vec<(String, String)>)> = None;
    let normalized = normalize_boolean_attributes(value);
    for token in Tokenizer::from_fragment(normalized.as_str(), 0..normalized.len()) {
        match token {
            Ok(Token::ElementStart { local, .. }) => {
                pending = Some((local.to_ascii_lowercase(), Vec::new()));
            }
            Ok(Token::Attribute {
                local,
                value: Some(value),
                ..
            }) => {
                if let Some((_, attrs)) = pending.as_mut() {
                    attrs.push((
                        local.to_ascii_lowercase(),
                        html_escape::decode_html_entities(&*value).into_owned(),
                    ));
                }
            }
            Ok(Token::ElementEnd { end, .. }) => match end {
                ElementEnd::Open | ElementEnd::Empty => {
                    let Some((tag, attrs)) = pending.take() else {
                        actions.push(InlineAction::Literal(value.to_owned()));
                        continue;
                    };
                    let attr = |name: &str| {
                        attrs
                            .iter()
                            .find(|(key, _)| key == name)
                            .map(|(_, value)| value.clone())
                            .unwrap_or_default()
                    };
                    let size = image_size_from_attrs(&attrs);
                    match tag.as_str() {
                        "b" | "strong" => actions.push(InlineAction::Open {
                            tag: "strong".to_owned(),
                            kind: InlineKind::Strong,
                        }),
                        "i" | "em" => actions.push(InlineAction::Open {
                            tag: "emphasis".to_owned(),
                            kind: InlineKind::Emphasis,
                        }),
                        "s" | "strike" | "del" => actions.push(InlineAction::Open {
                            tag: "strike".to_owned(),
                            kind: InlineKind::Strike,
                        }),
                        "u" => actions.push(InlineAction::Open {
                            tag: "underline".to_owned(),
                            kind: InlineKind::Underline,
                        }),
                        "code" => actions.push(InlineAction::Open {
                            tag: "code".to_owned(),
                            kind: InlineKind::Code,
                        }),
                        "a" => {
                            let href = attr("href");
                            if href.is_empty() {
                                actions.push(InlineAction::Literal("<a>".to_owned()));
                            } else {
                                actions.push(InlineAction::Open {
                                    tag: "link".to_owned(),
                                    kind: InlineKind::Link(href),
                                });
                            }
                        }
                        "br" => actions.push(InlineAction::Break),
                        "hr" => actions.push(InlineAction::Break),
                        "img" => {
                            let source = attr("src");
                            if source.is_empty() {
                                actions.push(InlineAction::Literal("<img>".to_owned()));
                            } else {
                                actions.push(InlineAction::Image {
                                    source,
                                    alt: attr("alt"),
                                    size,
                                });
                            }
                        }
                        "span" | "small" | "big" | "font" => {}
                        "script" | "style" | "iframe" | "object" => {
                            actions.push(InlineAction::Literal(value.to_owned()));
                        }
                        _ => actions.push(InlineAction::Literal(value.to_owned())),
                    }
                }
                ElementEnd::Close(_, local) => {
                    let tag = local.to_string();
                    match inline_family(&tag) {
                        Some(tag) => actions.push(InlineAction::Close(tag.to_owned())),
                        None if matches!(tag.as_str(), "span" | "small" | "big" | "font") => {}
                        None => actions.push(InlineAction::Literal(value.to_owned())),
                    }
                }
            },
            Ok(Token::Text { text }) => {
                actions.push(InlineAction::Literal(decode_text(&text)));
            }
            Ok(Token::Cdata { text, .. }) => {
                actions.push(InlineAction::Literal(text.to_string()));
            }
            Ok(_) => {}
            Err(_) => return vec![InlineAction::Literal(value.to_owned())],
        }
    }
    actions
}

fn inline_family(tag: &str) -> Option<&'static str> {
    match tag.to_ascii_lowercase().as_str() {
        "b" | "strong" => Some("strong"),
        "i" | "em" => Some("emphasis"),
        "s" | "strike" | "del" => Some("strike"),
        "u" => Some("underline"),
        "code" => Some("code"),
        "a" => Some("link"),
        _ => None,
    }
}

pub(super) fn block(
    source: &str,
    control_base: usize,
    state: &ViewState,
    forum: bool,
    ansi: bool,
) -> Option<Vec<Block>> {
    let root = parse_tree(source)?;
    let mut output = Vec::new();
    render_nodes(
        &root,
        Context {
            align: 0,
            quote: 0,
            indent: 0,
            marker: String::new(),
            group: 0,
            anchor: String::new(),
            forum,
            ansi,
        },
        control_base,
        state,
        &mut output,
    );
    Some(output)
}

fn parse_tree(source: &str) -> Option<Vec<Node>> {
    let normalized = normalize_boolean_attributes(source);
    let mut stack = vec![Element {
        tag: String::new(),
        attrs: Vec::new(),
        children: Vec::new(),
        offset: 0,
    }];
    let mut pending: Option<Element> = None;
    for token in Tokenizer::from_fragment(normalized.as_str(), 0..normalized.len()) {
        match token.ok()? {
            Token::ElementStart { local, span, .. } => {
                pending = Some(Element {
                    tag: local.to_ascii_lowercase(),
                    attrs: Vec::new(),
                    children: Vec::new(),
                    offset: span.start(),
                });
            }
            Token::Attribute { local, value, .. } => {
                if let Some(element) = pending.as_mut() {
                    element.attrs.push((
                        local.to_ascii_lowercase(),
                        value.map_or_else(String::new, |value| {
                            html_escape::decode_html_entities(&*value).into_owned()
                        }),
                    ));
                }
            }
            Token::ElementEnd { end, .. } => match end {
                ElementEnd::Open => {
                    let element = pending.take()?;
                    if is_void(&element.tag) {
                        stack.last_mut()?.children.push(Node::Element(element));
                    } else {
                        stack.push(element);
                    }
                }
                ElementEnd::Empty => {
                    let element = pending.take()?;
                    stack.last_mut()?.children.push(Node::Element(element));
                }
                ElementEnd::Close(_, local) => {
                    let tag = local.to_ascii_lowercase();
                    let Some(position) = stack
                        .iter()
                        .rposition(|element| !element.tag.is_empty() && element.tag == tag)
                    else {
                        continue;
                    };
                    if stack[position + 1..]
                        .iter()
                        .any(|element| !is_inline_tag(&element.tag))
                    {
                        continue;
                    }
                    while stack.len() > position {
                        let element = stack.pop()?;
                        stack.last_mut()?.children.push(Node::Element(element));
                    }
                }
            },
            Token::Text { text } => {
                let text = decode_text(&text);
                stack.last_mut()?.children.push(Node::Text(text));
            }
            Token::Cdata { text, .. } => {
                stack
                    .last_mut()?
                    .children
                    .push(Node::Text(text.to_string()));
            }
            Token::Comment { .. } => {}
            _ => return None,
        }
    }
    while stack.len() > 1 {
        let element = stack.pop()?;
        stack.last_mut()?.children.push(Node::Element(element));
    }
    Some(stack.pop()?.children)
}

fn decode_text(value: &str) -> String {
    html_escape::decode_html_entities(value).replace(BLANK_LINE_SENTINEL, "\n")
}

fn normalize_boolean_attributes(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    while let Some(relative) = source[cursor..].find('<') {
        let start = cursor + relative;
        output.push_str(&source[cursor..start]);
        let Some(end) = source[start..].find('>').map(|offset| start + offset + 1) else {
            output.push_str(&source[start..]);
            return output;
        };
        let tag = &source[start..end];
        if tag.starts_with("</") || tag.starts_with("<!") {
            output.push_str(tag);
        } else {
            let mut expanded = tag.to_owned();
            let attribute = "open";
            expanded = expanded
                .replace(
                    &format!(" {attribute}>"),
                    &format!(" {attribute}=\"{attribute}\">"),
                )
                .replace(
                    &format!(" {attribute} "),
                    &format!(" {attribute}=\"{attribute}\" "),
                );
            output.push_str(&expanded);
        }
        cursor = end;
    }
    output.push_str(&source[cursor..]);
    output
}

fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_inline_tag(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "big"
            | "br"
            | "code"
            | "del"
            | "em"
            | "font"
            | "i"
            | "img"
            | "s"
            | "small"
            | "span"
            | "strike"
            | "strong"
            | "u"
    )
}

#[derive(Clone)]
struct Context {
    align: i32,
    quote: i32,
    indent: i32,
    marker: String,
    group: i32,
    anchor: String,
    forum: bool,
    ansi: bool,
}

fn render_markdown_text(
    source: &str,
    context: &Context,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    let Ok(rendered) = super::parser::parse(source, context.forum, context.ansi, state) else {
        let inline = render_inline(&[Node::Text(source.to_owned())]);
        push_text(output, inline, context);
        return;
    };
    if rendered.blocks.is_empty() {
        return;
    }
    for mut block in rendered.blocks {
        block.indent = block.indent.max(context.indent);
        if context.align != 0 {
            block.align = context.align;
        }
        block.quote = block.quote.saturating_add(context.quote);
        if context.group != 0 {
            block.group = context.group;
            block.group_first = false;
        }
        output.push(block);
    }
}

fn render_nodes(
    nodes: &[Node],
    context: Context,
    control_base: usize,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    let mut inline = Vec::<Node>::new();
    for node in nodes {
        match node {
            Node::Element(element) if breaks_inline_flow(element) => {
                flush_inline_nodes(&mut inline, &context, state, output);
                render_element(element, &context, control_base, state, output)
            }
            _ => inline.push(node.clone()),
        }
    }
    flush_inline_nodes(&mut inline, &context, state, output);
}

fn flush_inline_nodes(
    nodes: &mut Vec<Node>,
    context: &Context,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    if nodes.is_empty() {
        return;
    }
    if nodes.iter().all(|node| matches!(node, Node::Text(_))) {
        let text = plain_text(nodes);
        if !text.trim().is_empty() {
            render_markdown_text(&text, context, state, output);
        }
    } else {
        let inline = render_inline(nodes);
        if !inline.text.trim().is_empty() {
            push_text(output, inline, context);
        }
    }
    nodes.clear();
}

fn breaks_inline_flow(element: &Element) -> bool {
    element.tag == "img"
        || element.children.iter().any(contains_image)
        || matches!(
            element.tag.as_str(),
            "h1" | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "div"
                | "center"
                | "p"
                | "section"
                | "article"
                | "header"
                | "footer"
                | "main"
                | "nav"
                | "blockquote"
                | "pre"
                | "hr"
                | "ul"
                | "ol"
                | "li"
                | "details"
                | "summary"
                | "script"
                | "style"
                | "iframe"
                | "object"
                | "embed"
        )
}

fn contains_image(node: &Node) -> bool {
    match node {
        Node::Text(_) => false,
        Node::Element(element) => {
            element.tag == "img" || element.children.iter().any(contains_image)
        }
    }
}

fn render_element(
    element: &Element,
    context: &Context,
    control_base: usize,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    let mut current = context.clone();
    current.align = element.align(context.align);
    let tag = element.tag.as_str();
    match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let inline = render_inline(&element.children);
            if inline.text.trim().is_empty() {
                return;
            }
            let styled = if inline.markup.is_empty() {
                String::new()
            } else {
                format!("__{}__", inline.markup)
            };
            output.push(Block {
                kind: BlockKind::Heading,
                level: tag[1..].parse().unwrap_or(1),
                align: current.align,
                quote: current.quote,
                indent: current.indent,
                group: current.group,
                text: inline.text,
                styled,
                link: inline.link,
                ..Default::default()
            });
        }
        "div" | "center" | "p" | "section" | "article" | "header" | "footer" | "main" | "nav"
        | "span" => {
            render_nodes(&element.children, current, control_base, state, output);
        }
        "blockquote" => {
            current.quote = current.quote.saturating_add(1);
            render_nodes(&element.children, current, control_base, state, output);
        }
        "pre" => {
            let text = plain_text(&element.children);
            if !text.is_empty() {
                output.push(Block {
                    kind: BlockKind::Code {
                        language: String::new(),
                    },
                    level: 0,
                    align: current.align,
                    quote: current.quote,
                    indent: current.indent,
                    group: current.group,
                    text,
                    ..Default::default()
                });
            }
        }
        "hr" => output.push(Block {
            kind: BlockKind::Rule,
            align: current.align,
            quote: current.quote,
            indent: current.indent,
            group: current.group,
            ..Default::default()
        }),
        "img" => output.push(image_block(element, &current)),
        "a" if only_images(&element.children) => {
            let anchor = element.attr("href").unwrap_or_default().to_owned();
            for image in images(&element.children) {
                let mut block = image_block(image, &current);
                block.anchor = anchor.clone();
                output.push(block);
            }
        }
        "ul" | "ol" => render_list(element, current, control_base, state, output),
        "li" => {
            current.marker = context.marker.clone();
            render_nodes(&element.children, current, control_base, state, output);
        }
        "details" => render_details(element, current, control_base, state, output),
        "script" | "style" | "iframe" | "object" | "embed" => {
            let raw = raw_html(element);
            let mut inline = Inline::default();
            literal(&mut inline, &raw);
            push_text(output, inline, &current);
        }
        "summary" => {
            let inline = render_inline(&element.children);
            let mut context = current;
            context.marker = String::new();
            push_text(output, inline, &context);
        }
        _ => render_nodes(&element.children, current, control_base, state, output),
    }
}

fn only_images(nodes: &[Node]) -> bool {
    let mut found = false;
    for node in nodes {
        match node {
            Node::Text(text) if text.trim().is_empty() => {}
            Node::Element(element) if element.tag == "img" => found = true,
            _ => return false,
        }
    }
    found
}

fn images(nodes: &[Node]) -> Vec<&Element> {
    nodes
        .iter()
        .filter_map(|node| match node {
            Node::Element(element) if element.tag == "img" => Some(element),
            _ => None,
        })
        .collect()
}

fn image_block(element: &Element, context: &Context) -> Block {
    let size = image_size(element);
    Block {
        kind: BlockKind::Image(ImageData {
            source: element.attr("src").unwrap_or_default().to_owned(),
            width_request: size.width,
            height_request: size.height,
            width_percent: size.width_percent,
            max_width: size.max_width,
            max_height: size.max_height,
            max_width_percent: size.max_width_percent,
        }),
        align: context.align,
        quote: context.quote,
        indent: context.indent,
        group: context.group,
        anchor: context.anchor.clone(),
        text: element.attr("alt").unwrap_or_default().to_owned(),
        ..Default::default()
    }
}

#[derive(Default, Clone)]
pub(super) struct ImageSize {
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) width_percent: i32,
    pub(super) max_width: i32,
    pub(super) max_height: i32,
    pub(super) max_width_percent: i32,
}

enum Dimension {
    Auto,
    Pixels(i32),
    Percent(i32),
}

fn image_size(element: &Element) -> ImageSize {
    image_size_from_attrs(&element.attrs)
}

fn image_size_from_attrs(attrs: &[(String, String)]) -> ImageSize {
    let mut size = ImageSize::default();
    let attr = |name: &str| {
        attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    for (name, kind) in [
        ("width", SizeKind::Width),
        ("height", SizeKind::Height),
        ("max-width", SizeKind::MaxWidth),
        ("max-height", SizeKind::MaxHeight),
    ] {
        if let Some(value) = attr(name)
            && let Some(dimension) = dimension(value)
        {
            apply_dimension(&mut size, kind, dimension);
        }
    }
    if let Some(style) = attr("style") {
        for declaration in style.split(';') {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let kind = match name.trim().to_ascii_lowercase().as_str() {
                "width" => SizeKind::Width,
                "height" => SizeKind::Height,
                "max-width" => SizeKind::MaxWidth,
                "max-height" => SizeKind::MaxHeight,
                _ => continue,
            };
            if let Some(dimension) = dimension(value) {
                apply_dimension(&mut size, kind, dimension);
            }
        }
    }
    size
}

#[derive(Clone, Copy)]
enum SizeKind {
    Width,
    Height,
    MaxWidth,
    MaxHeight,
}

fn dimension(value: &str) -> Option<Dimension> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    if value == "auto" {
        return Some(Dimension::Auto);
    }
    if let Some(number) = value.strip_suffix("px").or_else(|| {
        (!value.contains('%') && value.chars().all(|ch| ch.is_ascii_digit()))
            .then_some(value.as_str())
    }) && let Ok(number) = number.trim().parse::<u32>()
        && number > 0
    {
        return Some(Dimension::Pixels(number.min(8_192) as i32));
    }
    if let Some(number) = value.strip_suffix('%')
        && let Ok(number) = number.trim().parse::<u32>()
        && number > 0
    {
        return Some(Dimension::Percent(number.min(1_000) as i32));
    }
    None
}

fn apply_dimension(size: &mut ImageSize, kind: SizeKind, dimension: Dimension) {
    match (kind, dimension) {
        (SizeKind::Width, Dimension::Auto) => {
            size.width = 0;
            size.width_percent = 0;
        }
        (SizeKind::Width, Dimension::Pixels(value)) => {
            size.width = value;
            size.width_percent = 0;
        }
        (SizeKind::Width, Dimension::Percent(value)) => {
            size.width = 0;
            size.width_percent = value;
        }
        (SizeKind::Height, Dimension::Auto) => size.height = 0,
        (SizeKind::Height, Dimension::Pixels(value)) => size.height = value,
        (SizeKind::Height, Dimension::Percent(_)) => {}
        (SizeKind::MaxWidth, Dimension::Auto) => {
            size.max_width = 0;
            size.max_width_percent = 0;
        }
        (SizeKind::MaxWidth, Dimension::Pixels(value)) => size.max_width = value,
        (SizeKind::MaxWidth, Dimension::Percent(value)) => size.max_width_percent = value,
        (SizeKind::MaxHeight, Dimension::Auto) => size.max_height = 0,
        (SizeKind::MaxHeight, Dimension::Pixels(value)) => size.max_height = value,
        (SizeKind::MaxHeight, Dimension::Percent(_)) => {}
    }
}

fn render_list(
    element: &Element,
    mut context: Context,
    control_base: usize,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    let ordered = element.tag == "ol";
    let mut number = element
        .attr("start")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1);
    context.indent = context.indent.saturating_add(1);
    for child in &element.children {
        let Node::Element(item) = child else {
            continue;
        };
        if item.tag != "li" {
            continue;
        }
        let marker = if ordered {
            let marker = format!("{number}.");
            number = number.saturating_add(1);
            marker
        } else {
            "•".to_owned()
        };
        context.marker.clear();
        let first = output.len();
        render_nodes(&item.children, context.clone(), control_base, state, output);
        if let Some(block) = output.get_mut(first) {
            block.marker = marker.clone();
            if matches!(block.kind, BlockKind::Body) {
                block.kind = BlockKind::List;
                block.level = context.indent.saturating_sub(1);
                block.text = format!("{marker} {}", block.text);
            }
        }
    }
}

fn render_details(
    element: &Element,
    mut context: Context,
    control_base: usize,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    let control = control_base
        .saturating_add(element.offset)
        .min(i32::MAX as usize) as i32;
    let default_open = element.attr("open").is_some();
    let expanded = state
        .collapsed
        .get(&control)
        .map_or(default_open, |collapsed| !collapsed);
    let title = element
        .children
        .iter()
        .find_map(|node| match node {
            Node::Element(child) if child.tag == "summary" => {
                Some(plain_text(&child.children).trim().to_owned())
            }
            _ => None,
        })
        .unwrap_or_default();
    let key = control.saturating_add(1);
    let start = output.len();
    context.group = key;
    context.marker.clear();
    output.push(Block {
        kind: BlockKind::Details,
        align: context.align,
        quote: context.quote,
        indent: context.indent,
        group: key,
        group_first: true,
        text: title,
        control,
        selected: expanded,
        ..Default::default()
    });
    if expanded {
        let body = element
            .children
            .iter()
            .filter(|node| !matches!(node, Node::Element(child) if child.tag == "summary"))
            .cloned()
            .collect::<Vec<_>>();
        render_nodes(&body, context, control_base, state, output);
    }
    if output.len() > start
        && let Some(last) = output.last_mut()
    {
        last.group_last = true;
    }
}

fn push_text(output: &mut Vec<Block>, inline: Inline, context: &Context) {
    if inline.text.trim().is_empty() {
        return;
    }
    let text = if context.marker.is_empty() {
        inline.text
    } else {
        format!("{} {}", context.marker, inline.text)
    };
    output.push(Block {
        kind: if context.quote > 0 && context.indent == 0 {
            BlockKind::Quote
        } else if context.indent > 0 {
            BlockKind::List
        } else {
            BlockKind::Body
        },
        level: context.indent.saturating_sub(1).max(0),
        align: context.align,
        quote: context.quote,
        indent: context.indent,
        group: context.group,
        marker: context.marker.clone(),
        text,
        styled: inline.markup,
        link: inline.link,
        ..Default::default()
    });
}

#[derive(Default)]
struct Inline {
    text: String,
    markup: String,
    link: String,
}

fn render_inline(nodes: &[Node]) -> Inline {
    let mut inline = Inline::default();
    inline_nodes(nodes, &mut inline);
    inline
}

fn inline_nodes(nodes: &[Node], inline: &mut Inline) {
    for node in nodes {
        match node {
            Node::Text(text) => literal(inline, text),
            Node::Element(element) => {
                let tag = element.tag.as_str();
                match tag {
                    "b" | "strong" | "i" | "em" | "s" | "strike" | "del" | "u" | "code" => {
                        let (open, close) = match tag {
                            "b" | "strong" => ("**", "**"),
                            "i" | "em" => ("*", "*"),
                            "s" | "strike" | "del" => ("~~", "~~"),
                            "u" => ("<u>", "</u>"),
                            _ => ("`", "`"),
                        };
                        inline.markup.push_str(open);
                        inline_nodes(&element.children, inline);
                        inline.markup.push_str(close);
                    }
                    "a" => {
                        let destination = element.attr("href").unwrap_or_default();
                        inline.markup.push('[');
                        inline_nodes(&element.children, inline);
                        inline.markup.push_str("](<");
                        destination_markup(&mut inline.markup, destination);
                        inline.markup.push_str(">)");
                        if inline.link.is_empty() && !destination.is_empty() {
                            inline.link = destination.to_owned();
                        }
                    }
                    "br" => {
                        inline.text.push('\n');
                        inline.markup.push('\n');
                    }
                    "img" => {
                        let alt = element.attr("alt").unwrap_or_default();
                        literal(inline, alt);
                    }
                    "script" | "style" | "iframe" | "object" => {
                        literal(inline, &format!("<{tag}>{}", plain_text(&element.children)));
                    }
                    _ => inline_nodes(&element.children, inline),
                }
            }
        }
    }
}

fn literal(inline: &mut Inline, value: &str) {
    inline.text.push_str(value);
    for character in value.chars() {
        if character.is_ascii_punctuation()
            || character.is_ascii_whitespace()
            || character == '\u{e541}'
        {
            let _ = write!(inline.markup, "&#{};", u32::from(character));
        } else {
            inline.markup.push(character);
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

fn plain_text(nodes: &[Node]) -> String {
    let mut text = String::new();
    for node in nodes {
        match node {
            Node::Text(value) => text.push_str(value),
            Node::Element(element) => {
                if element.tag == "br" {
                    text.push('\n');
                } else {
                    text.push_str(&plain_text(&element.children));
                }
            }
        }
    }
    text
}

fn raw_html(element: &Element) -> String {
    let mut output = format!("<{}", element.tag);
    for (key, value) in &element.attrs {
        let _ = write!(output, " {key}=\"{}\"", value.replace('"', "&quot;"));
    }
    output.push('>');
    if is_void(&element.tag) {
        return output;
    }
    for child in &element.children {
        match child {
            Node::Text(text) => output.push_str(text),
            Node::Element(element) => output.push_str(&raw_html(element)),
        }
    }
    let _ = write!(output, "</{}>", element.tag);
    output
}
