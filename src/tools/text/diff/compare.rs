use crate::tools::Issue;
use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::time::{Duration, Instant};

const MAX_BYTES: usize = 1_048_576;
const MAX_LINES: usize = 16_384;
const MAX_LINE_BYTES: usize = 16_384;
const MAX_INTERVALS: usize = 128;
const TIME_LIMIT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Default)]
pub(super) struct Options {
    pub ignore_case: bool,
    pub trim: bool,
    pub normalize: bool,
}

#[derive(Default)]
pub(super) struct Comparison {
    pub rows: Vec<Row>,
    pub marks: Vec<i32>,
    pub added: i32,
    pub removed: i32,
    pub modified: i32,
    pub columns: usize,
}

pub(super) struct Row {
    pub left: Side,
    pub right: Side,
    pub changed: bool,
}

#[derive(Default)]
pub(super) struct Side {
    pub number: usize,
    pub pieces: Vec<(String, bool)>,
}

struct Line<'a> {
    body: &'a str,
    ending: &'a str,
}

impl Line<'_> {
    fn key(&self, options: Options) -> (String, &str) {
        let text = if options.trim {
            self.body.trim()
        } else {
            self.body
        };
        let body = if options.ignore_case {
            text.to_lowercase()
        } else {
            text.to_owned()
        };
        let ending = if options.normalize && !self.ending.is_empty() {
            "\n"
        } else {
            self.ending
        };
        (body, ending)
    }

    fn marker(&self) -> &'static str {
        match self.ending {
            "\r\n" => " CRLF",
            "\r" => " CR",
            "\n" => " LF",
            _ => " ∅",
        }
    }

    fn side(&self, index: usize) -> Side {
        Side {
            number: index + 1,
            pieces: vec![(self.body.replace('\t', "    "), false)],
        }
    }
}

// 把换行符附在所属行上，保留连续空行并区分「最后一行没有换行」与「换行类型不同」
fn split(mut text: &str) -> Result<Vec<Line<'_>>, Issue> {
    if text.len() > MAX_BYTES {
        return Err(Issue::new("diff.limit"));
    }
    let mut lines = Vec::new();
    while !text.is_empty() {
        let end = text.find(['\r', '\n']).unwrap_or(text.len());
        if lines.len() >= MAX_LINES || end > MAX_LINE_BYTES {
            return Err(Issue::new("diff.limit"));
        }
        let (body, tail) = text.split_at(end);
        let len = if tail.starts_with("\r\n") {
            2
        } else {
            usize::from(!tail.is_empty())
        };
        let (ending, rest) = tail.split_at(len);
        lines.push(Line { body, ending });
        text = rest;
    }
    Ok(lines)
}

// 对比用的字符与显示用的原始字节分开记录，忽略选项不应改动原文
struct Inline<'a> {
    line: &'a str,
    chars: Vec<char>,
    positions: Vec<usize>,
    pieces: Vec<(String, bool)>,
    cursor: usize,
}

impl<'a> Inline<'a> {
    fn new(line: &'a str, options: Options) -> Self {
        let body = if options.trim { line.trim() } else { line };
        let start = if options.trim {
            line.len() - line.trim_start().len()
        } else {
            0
        };
        let mut chars = Vec::new();
        let mut positions = Vec::new();
        for (i, c) in body.char_indices() {
            if options.ignore_case {
                chars.extend(c.to_lowercase());
            } else {
                chars.push(c);
            }
            positions.resize(chars.len(), start + i);
        }
        positions.push(start + body.len());
        Self {
            line,
            chars,
            positions,
            pieces: Vec::new(),
            cursor: 0,
        }
    }

    fn push(&mut self, end: usize, changed: bool) {
        if end > self.cursor {
            self.pieces
                .push((self.line[self.cursor..end].replace('\t', "    "), changed));
            self.cursor = end;
        }
    }

    fn mark(&mut self, range: std::ops::Range<usize>) {
        if !range.is_empty() {
            self.push(self.positions[range.start], false);
            self.push(self.positions[range.end], true);
        }
    }

    fn finish(mut self) -> Vec<(String, bool)> {
        self.push(self.line.len(), false);
        self.pieces
    }
}

fn detail(
    old: &mut Side,
    new: &mut Side,
    a: &Line<'_>,
    b: &Line<'_>,
    options: Options,
    deadline: Instant,
) -> Result<(), Issue> {
    let mut left = Inline::new(a.body, options);
    let mut right = Inline::new(b.body, options);
    let ops =
        capture_diff_slices_deadline(Algorithm::Myers, &left.chars, &right.chars, Some(deadline));
    if ops.len() > MAX_INTERVALS {
        return Err(Issue::new("diff.complex"));
    }
    for op in ops {
        if op.tag() != DiffTag::Equal {
            left.mark(op.old_range());
            right.mark(op.new_range());
        }
    }
    old.pieces = left.finish();
    new.pieces = right.finish();
    if a.ending != b.ending && (!options.normalize || a.ending.is_empty() || b.ending.is_empty()) {
        old.pieces.push((a.marker().into(), true));
        new.pieces.push((b.marker().into(), true));
    }
    Ok(())
}

pub(super) fn compare(
    original: &str,
    updated: &str,
    options: Options,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Comparison, Issue> {
    let deadline = Instant::now() + TIME_LIMIT;
    let old = split(original)?;
    let new = split(updated)?;
    let left_keys = old.iter().map(|line| line.key(options)).collect::<Vec<_>>();
    let right_keys = new.iter().map(|line| line.key(options)).collect::<Vec<_>>();
    check()?;
    let ops =
        capture_diff_slices_deadline(Algorithm::Myers, &left_keys, &right_keys, Some(deadline));
    let mut result = Comparison::default();
    for op in ops {
        let mut left = op.old_range();
        let mut right = op.new_range();
        let changed = op.tag() != DiffTag::Equal;
        for _ in 0..left.len().max(right.len()) {
            check()?;
            let a = left.next();
            let b = right.next();
            let mut row = Row {
                left: a.map(|i| old[i].side(i)).unwrap_or_default(),
                right: b.map(|i| new[i].side(i)).unwrap_or_default(),
                changed,
            };
            if changed {
                result.marks.push(result.rows.len() as i32);
                match (a, b) {
                    (Some(i), Some(j)) => {
                        result.modified += 1;
                        detail(
                            &mut row.left,
                            &mut row.right,
                            &old[i],
                            &new[j],
                            options,
                            deadline,
                        )?;
                    }
                    (Some(_), None) => result.removed += 1,
                    (None, Some(_)) => result.added += 1,
                    (None, None) => unreachable!(),
                }
            }
            if Instant::now() >= deadline {
                return Err(Issue::new("diff.complex"));
            }
            for side in [&row.left, &row.right] {
                let columns = side
                    .pieces
                    .iter()
                    .flat_map(|(s, _)| s.chars())
                    .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                    .sum();
                result.columns = result.columns.max(columns);
            }
            result.rows.push(row);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare_with(left: &str, right: &str, options: Options) -> Comparison {
        compare(left, right, options, || Ok(())).unwrap()
    }

    #[test]
    fn inserted_and_deleted_lines_keep_the_original_numbers() {
        let result = compare_with(
            "head\n\n\nold\nsame\nend\n",
            "head\n\n\nnew\nextra\nsame\n",
            Options::default(),
        );
        assert_eq!((result.added, result.removed, result.modified), (1, 1, 1));
        assert_eq!(result.marks, vec![3, 4, 6]);
        let positions = result
            .marks
            .iter()
            .map(|index| {
                let row = &result.rows[*index as usize];
                (row.left.number, row.right.number)
            })
            .collect::<Vec<_>>();
        assert_eq!(positions, vec![(4, 4), (0, 5), (6, 0)]);
        assert_eq!(compare_with("", "\n\n", Options::default()).added, 2);
        assert!(compare_with("", "", Options::default()).rows.is_empty());
    }

    #[test]
    fn ignores_do_not_discard_the_final_line_ending_or_trim_displayed_content() {
        let options = Options {
            ignore_case: true,
            trim: true,
            normalize: true,
        };
        let result = compare_with(" A \r\n最后", "a\n最后\n", options);
        assert_eq!(result.marks, [1]);
        assert_eq!(result.rows[0].left.pieces[0].0, " A ");
        assert_eq!(
            result.rows[1].left.pieces.last().unwrap(),
            &(" ∅".into(), true)
        );
        assert_eq!(
            result.rows[1].right.pieces.last().unwrap(),
            &(" LF".into(), true)
        );
        assert_eq!(compare_with("a\n", "a\r\n", Options::default()).modified, 1);
    }

    #[test]
    fn inline_marks_are_unicode_safe_and_limits_do_not_truncate() {
        let result = compare_with("名字🐶一", "名字🐱一", Options::default());
        assert_eq!(result.rows[0].left.pieces[1], ("🐶".into(), true));
        assert_eq!(result.rows[0].right.pieces[1], ("🐱".into(), true));
        assert!(split(&"x".repeat(MAX_LINE_BYTES + 1)).is_err());
        assert!(split(&"\n".repeat(MAX_LINES + 1)).is_err());
        assert!(
            compare("same", "same", Options::default(), || Err(Issue::new(
                "tool.cancelled"
            )))
            .is_err()
        );
    }
}
