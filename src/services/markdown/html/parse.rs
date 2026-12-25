use super::BLANK_LINE_SENTINEL;
use htmlparser::{ElementEnd, Token, Tokenizer};

#[derive(Clone)]
pub(super) enum Node {
    Text(String),
    Element(Element),
}

#[derive(Clone)]
pub(super) struct Element {
    pub(super) tag: String,
    pub(super) attrs: Vec<(String, String)>,
    pub(super) children: Vec<Node>,
    pub(super) offset: usize,
}

impl Element {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn align(&self, inherited: i32) -> i32 {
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

pub(super) fn starts_html_block(line: &str) -> bool {
    let indent = line.bytes().take_while(|byte| *byte == b' ').count();
    indent <= 3 && line[indent..].starts_with('<')
}

pub(super) fn fence_opening(line: &str) -> Option<(u8, usize)> {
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

pub(super) fn fence_closes(line: &str, marker: u8, minimum: usize) -> bool {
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

pub(super) fn update_container_stack(line: &str, stack: &mut Vec<String>) {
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

pub(super) fn parse_tree(source: &str) -> Option<Vec<Node>> {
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

pub(super) fn decode_text(value: &str) -> String {
    html_escape::decode_html_entities(value).replace(BLANK_LINE_SENTINEL, "\n")
}

pub(super) fn normalize_boolean_attributes(source: &str) -> String {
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

pub(super) fn is_void(tag: &str) -> bool {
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
