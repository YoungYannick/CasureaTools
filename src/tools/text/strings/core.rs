use crate::tools::{Issue, TEXT_LIMIT};
use std::{collections::HashMap, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug)]
pub enum Operation {
    Transform(usize),
    Sort(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub range: Range<usize>,
    pub replacement: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    pub position: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    pub characters: usize,
    pub non_whitespace: usize,
    pub words: usize,
    pub lines: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frequency {
    pub content: String,
    pub count: usize,
    pub share: f64,
}

#[derive(Clone, Copy)]
struct Line<'a> {
    start: usize,
    content: &'a str,
    separator: &'a str,
}

impl Line<'_> {
    fn end(self) -> usize {
        self.start + self.content.len() + self.separator.len()
    }
}

fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start >= text.len() {
            return None;
        }
        let end = text[start..]
            .find(['\r', '\n'])
            .map_or(text.len(), |offset| start + offset);
        let next = if text[end..].starts_with("\r\n") {
            end + 2
        } else {
            end + usize::from(end < text.len())
        };
        let line = Line {
            start,
            content: &text[start..end],
            separator: &text[end..next],
        };
        start = next;
        Some(line)
    })
}

// 选区向外贴齐完整字素，避免截断 UTF-8、组合音标、emoji 或 CRLF
pub fn snap_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = range.start.min(range.end).min(text.len());
    let end = range.start.max(range.end).min(text.len());
    let mut left = text.len();
    let mut right = text.len();
    for (index, grapheme) in text.grapheme_indices(true) {
        if index <= start {
            left = index;
        }
        if index < end && end <= index + grapheme.len() {
            right = index + grapheme.len();
        }
        if index == end {
            right = index;
            break;
        }
    }
    if start == text.len() {
        left = text.len();
    }
    if start == end {
        left..left
    } else {
        left..right
    }
}

pub fn position(text: &str, byte: usize) -> Position {
    let byte = byte.min(text.len());
    let mut result = Position {
        line: 1,
        column: 1,
        position: 1,
    };
    for (index, grapheme) in text.grapheme_indices(true) {
        if index + grapheme.len() > byte {
            break;
        }
        result.position += 1;
        if matches!(grapheme, "\r" | "\n" | "\r\n") {
            result.line += 1;
            result.column = 1;
        } else {
            result.column += 1;
        }
    }
    result
}

fn line_range(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = 0;
    for line in lines(text) {
        if line.start <= range.start {
            start = line.start;
        }
        if line.end() >= range.end {
            return start..line.end();
        }
    }
    start..text.len()
}

fn cased(ch: char) -> bool {
    ch.is_lowercase() || ch.is_uppercase() || ch.to_lowercase().ne(ch.to_uppercase())
}

fn upper_like(ch: char) -> bool {
    ch.is_uppercase() || !ch.is_lowercase() && cased(ch)
}

fn initial(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut first = true;
    for ch in text.chars() {
        if first && cased(ch) {
            output.extend(ch.to_uppercase());
            first = false;
        } else {
            output.push(ch);
        }
    }
    output
}

fn title(text: &str) -> String {
    initial(&text.to_lowercase())
}

struct NameWords<'a> {
    clusters: std::iter::Peekable<unicode_segmentation::GraphemeIndices<'a>>,
    text: &'a str,
    start: Option<usize>,
    previous: Option<char>,
}

impl<'a> Iterator for NameWords<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some((offset, grapheme)) = self.clusters.next() {
            let current = grapheme.chars().next();
            let previous = self.previous;
            self.previous = current;
            let Some(ch) = current else {
                continue;
            };
            if !ch.is_alphanumeric() {
                if let Some(start) = self.start.take() {
                    return Some(&self.text[start..offset]);
                }
                continue;
            }
            if let Some(begin) = self.start {
                let next = self
                    .clusters
                    .peek()
                    .and_then(|(_, grapheme)| grapheme.chars().next());
                let boundary = previous.is_some_and(|previous| {
                    (previous.is_lowercase() || previous.is_numeric()) && upper_like(ch)
                        || upper_like(previous)
                            && upper_like(ch)
                            && next.is_some_and(char::is_lowercase)
                });
                if boundary {
                    self.start = Some(offset);
                    return Some(&self.text[begin..offset]);
                }
            } else {
                self.start = Some(offset);
            }
        }
        self.start.take().map(|start| &self.text[start..])
    }
}

fn name_words(text: &str) -> NameWords<'_> {
    NameWords {
        clusters: text.grapheme_indices(true).peekable(),
        text,
        start: None,
        previous: None,
    }
}

fn push_initial(result: &mut String, text: &str) {
    let mut first = true;
    for ch in text.chars() {
        if first && cased(ch) {
            result.extend(ch.to_uppercase());
            first = false;
        } else {
            result.push(ch);
        }
    }
}

fn named(
    text: &str,
    operation: usize,
    check: &impl Fn() -> Result<(), Issue>,
) -> Result<String, Issue> {
    let separator = match operation {
        6 | 7 => "_",
        8 => "-",
        _ => "",
    };
    let mut result = String::with_capacity(text.len());
    check()?;
    for (i, word) in name_words(text).enumerate() {
        if i > 0 {
            result.push_str(separator);
        }
        if i % 4096 == 0 {
            check()?;
        }
        match operation {
            4 if i == 0 => result.push_str(&word.to_lowercase()),
            4 | 5 => push_initial(&mut result, &word.to_lowercase()),
            7 => result.push_str(&word.to_uppercase()),
            _ => result.push_str(&word.to_lowercase()),
        }
    }
    check()?;
    Ok(result)
}

fn sentence_case(text: &str, check: &impl Fn() -> Result<(), Issue>) -> Result<String, Issue> {
    let lower = text.to_lowercase();
    let mut result = String::with_capacity(lower.len());
    let mut count = 0usize;
    check()?;
    // 在 Unicode 句界基础上补充小写句首，满足手工输入的句子转换约定
    for sentence in lower.split_sentence_bounds() {
        let mut first = true;
        let mut chars = sentence.chars().peekable();
        while let Some(ch) = chars.next() {
            if count.is_multiple_of(4096) {
                check()?;
            }
            count += 1;
            if first && cased(ch) {
                result.extend(ch.to_uppercase());
                first = false;
            } else {
                result.push(ch);
            }
            if matches!(ch, '!' | '?' | '。' | '！' | '？' | '\r' | '\n')
                || ch == '.' && chars.peek().is_none_or(|c| c.is_whitespace())
            {
                first = true;
            }
        }
    }
    check()?;
    Ok(result)
}

fn transform(
    text: &str,
    operation: usize,
    check: &impl Fn() -> Result<(), Issue>,
) -> Result<String, Issue> {
    let result = match operation {
        0 => sentence_case(text, check)?,
        1 => text.to_lowercase(),
        2 => text.to_uppercase(),
        3 => {
            let mut result = String::with_capacity(text.len());
            let mut end = 0;
            for (i, (offset, word)) in text.unicode_word_indices().enumerate() {
                if i % 4096 == 0 {
                    check()?;
                }
                result.push_str(&text[end..offset]);
                result.push_str(&title(word));
                end = offset + word.len();
            }
            result.push_str(&text[end..]);
            result
        }
        4..=8 => {
            let mut result = String::with_capacity(text.len());
            for line in lines(text) {
                result.push_str(&named(line.content, operation, check)?);
                result.push_str(line.separator);
            }
            result
        }
        9 => {
            let mut result = String::with_capacity(text.len());
            for (i, ch) in text.chars().enumerate() {
                if i % 4096 == 0 {
                    check()?;
                }
                if upper_like(ch) {
                    result.extend(ch.to_lowercase());
                } else if ch.is_lowercase() {
                    result.extend(ch.to_uppercase());
                } else {
                    result.push(ch);
                }
            }
            result
        }
        10 => initial(text),
        11 | 12 => {
            let mut result = String::with_capacity(text.len());
            let mut upper = operation == 12;
            for (i, ch) in text.chars().enumerate() {
                if i % 4096 == 0 {
                    check()?;
                }
                if matches!(ch, '\r' | '\n') {
                    upper = operation == 12;
                }
                if cased(ch) {
                    if upper {
                        result.extend(ch.to_uppercase());
                    } else {
                        result.extend(ch.to_lowercase());
                    }
                    upper = !upper;
                } else {
                    result.push(ch);
                }
            }
            result
        }
        _ => return Err(Issue::new("strings.invalid_operation")),
    };
    check()?;
    Ok(result)
}

const MAX_SORT_LINES: usize = 131_072;
const MAX_DISTINCT: usize = 131_072;

fn sort(
    text: &str,
    operation: usize,
    ignore_case: bool,
    check: &impl Fn() -> Result<(), Issue>,
) -> Result<String, Issue> {
    if operation > 4 {
        return Err(Issue::new("strings.invalid_operation"));
    }
    let mut contents = Vec::new();
    for line in lines(text) {
        check()?;
        if contents.len() == MAX_SORT_LINES {
            return Err(Issue::new("strings.sort_limit").with("max", MAX_SORT_LINES));
        }
        let key = if matches!(operation, 2 | 3) {
            line.content
                .unicode_words()
                .next_back()
                .unwrap_or(line.content)
        } else {
            line.content
        };
        contents.push((
            line.content,
            if ignore_case {
                key.to_lowercase()
            } else {
                key.to_owned()
            },
            line.content.trim().is_empty(),
        ));
    }
    if operation == 4 {
        contents.reverse();
    } else {
        contents.sort_by(|a, b| {
            a.2.cmp(&b.2).then_with(|| {
                if a.2 && b.2 {
                    std::cmp::Ordering::Equal
                } else if matches!(operation, 1 | 3) {
                    b.1.cmp(&a.1)
                } else {
                    a.1.cmp(&b.1)
                }
            })
        });
    }
    check()?;
    let mut result = String::with_capacity(text.len());
    // 换行属于行槽位，排序只移动内容，保持原分隔符序列与尾换行状态
    for (line, (content, _, _)) in lines(text).zip(contents) {
        result.push_str(content);
        result.push_str(line.separator);
    }
    Ok(result)
}

pub fn preview(
    text: &str,
    selection: Option<Range<usize>>,
    operation: Operation,
    ignore_case: bool,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Preview, Issue> {
    check()?;
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let range = match selection {
        Some(range) => {
            let range = snap_range(text, range);
            if range.is_empty() {
                return Err(Issue::new("strings.no_selection"));
            }
            if matches!(operation, Operation::Sort(_)) {
                line_range(text, range)
            } else {
                range
            }
        }
        None => 0..text.len(),
    };
    let input = &text[range.clone()];
    let replacement = match operation {
        Operation::Transform(index) => transform(input, index, &check)?,
        Operation::Sort(index) => sort(input, index, ignore_case, &check)?,
    };
    if text.len() - range.len() + replacement.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    Ok(Preview { range, replacement })
}

pub fn statistics(text: &str, check: impl Fn() -> Result<(), Issue>) -> Result<Statistics, Issue> {
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let mut result = Statistics {
        bytes: text.len(),
        lines: 1,
        ..Default::default()
    };
    for (i, grapheme) in text.graphemes(true).enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        result.characters += 1;
        result.non_whitespace += usize::from(!grapheme.chars().all(char::is_whitespace));
        result.lines += usize::from(matches!(grapheme, "\r" | "\n" | "\r\n"));
    }
    for (i, _) in text.unicode_words().enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        result.words += 1;
    }
    result.sentences = text
        .split_sentence_bounds()
        .filter(|s| !s.trim().is_empty())
        .count();
    let mut in_paragraph = false;
    for line in lines(text) {
        check()?;
        if line.content.trim().is_empty() {
            in_paragraph = false;
        } else if !in_paragraph {
            result.paragraphs += 1;
            in_paragraph = true;
        }
    }
    check()?;
    Ok(result)
}

pub fn distribution(
    text: &str,
    words: bool,
    ignore_case: bool,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Vec<Frequency>, Issue> {
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let values: Box<dyn Iterator<Item = &str>> = if words {
        Box::new(text.unicode_words())
    } else {
        Box::new(text.graphemes(true))
    };
    let mut counts = HashMap::<String, usize>::new();
    let mut total = 0;
    for (i, value) in values.enumerate() {
        if i % 4096 == 0 {
            check()?;
        }
        let value = if ignore_case {
            value.to_lowercase()
        } else {
            value.to_owned()
        };
        *counts.entry(value).or_default() += 1;
        if counts.len() > MAX_DISTINCT {
            return Err(Issue::new("strings.distinct_limit").with("max", MAX_DISTINCT));
        }
        total += 1;
    }
    let mut result: Vec<_> = counts
        .into_iter()
        .map(|(content, count)| Frequency {
            content,
            count,
            share: count as f64 / total as f64,
        })
        .collect();
    result.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.content.cmp(&b.content))
    });
    check()?;
    Ok(result)
}

#[cfg(test)]
#[path = "core/tests.rs"]
mod tests;
