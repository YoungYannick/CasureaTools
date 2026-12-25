use super::super::parser::{Block, BlockKind, ViewState};
use super::image::image_block;
use super::parse::{Element, Node};
use super::{Context, flush_inline_nodes, literal, plain_text, push_text, raw_html, render_inline};

pub(super) fn render_nodes(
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
            let mut inline = super::Inline::default();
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
