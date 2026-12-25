use super::parser::{Block, BlockKind, ViewState};
use htmlparser::{ElementEnd, Token, Tokenizer};
use std::fmt::Write;

mod image;
mod parse;
mod render;

use image::image_size_from_attrs;
use parse::{
    decode_text, fence_closes, fence_opening, is_void, normalize_boolean_attributes, parse_tree,
    starts_html_block, update_container_stack,
};
use render::render_nodes;

pub(super) use image::ImageSize;

pub(super) const BLANK_LINE_SENTINEL: char = '\u{7f}';
const BLANK_LINE_SENTINEL_TEXT: &str = "\u{7f}";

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
        let inline = render_inline(&[parse::Node::Text(source.to_owned())]);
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

fn flush_inline_nodes(
    nodes: &mut Vec<parse::Node>,
    context: &Context,
    state: &ViewState,
    output: &mut Vec<Block>,
) {
    if nodes.is_empty() {
        return;
    }
    if nodes
        .iter()
        .all(|node| matches!(node, parse::Node::Text(_)))
    {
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

fn render_inline(nodes: &[parse::Node]) -> Inline {
    let mut inline = Inline::default();
    inline_nodes(nodes, &mut inline);
    inline
}

fn inline_nodes(nodes: &[parse::Node], inline: &mut Inline) {
    for node in nodes {
        match node {
            parse::Node::Text(text) => literal(inline, text),
            parse::Node::Element(element) => {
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

fn plain_text(nodes: &[parse::Node]) -> String {
    let mut text = String::new();
    for node in nodes {
        match node {
            parse::Node::Text(value) => text.push_str(value),
            parse::Node::Element(element) => {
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

fn raw_html(element: &parse::Element) -> String {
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
            parse::Node::Text(text) => output.push_str(text),
            parse::Node::Element(element) => output.push_str(&raw_html(element)),
        }
    }
    let _ = write!(output, "</{}>", element.tag);
    output
}
