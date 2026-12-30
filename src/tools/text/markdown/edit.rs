use super::{TABLE_CELLS, TABLE_COLUMNS, TABLE_ROWS};
use crate::services::markdown::{parser, table};
use crate::tools::tr;
use crate::{AppWindow, MarkdownEdit};

fn document_newlines(text: &str, snippet: String) -> String {
    if text.contains("\r\n") {
        snippet.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        snippet
    }
}

pub(super) fn syntax_replacement(
    app: &AppWindow,
    text: &str,
    anchor: i32,
    cursor: i32,
    kind: i32,
) -> MarkdownEdit {
    let start = text.floor_char_boundary((anchor.min(cursor).max(0) as usize).min(text.len()));
    let end = text.floor_char_boundary((anchor.max(cursor).max(0) as usize).min(text.len()));
    let selected = &text[start..end];
    let placeholder = || {
        if selected.is_empty() {
            tr(app, "markdown.placeholder").to_string()
        } else {
            selected.to_owned()
        }
    };
    let wrapped = |left: &str, right: &str| format!("{left}{}{right}", placeholder());
    let prefixed = |prefix: &str| {
        let body = if selected.is_empty() {
            tr(app, "markdown.placeholder").to_string()
        } else {
            selected.to_owned()
        };
        body.split('\n')
            .map(|line| format!("{prefix}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let replacement = match kind {
        0 => prefixed("# "),
        1 => wrapped("**", "**"),
        2 => wrapped("*", "*"),
        3 => wrapped("~~", "~~"),
        4 => wrapped("`", "`"),
        5 => format!(
            "[{}](https://)",
            if selected.is_empty() {
                tr(app, "markdown.placeholder")
            } else {
                selected.into()
            }
        ),
        6 => format!(
            "![{}](images/example.png)",
            if selected.is_empty() {
                tr(app, "markdown.placeholder")
            } else {
                selected.into()
            }
        ),
        7 => prefixed("> "),
        8 => prefixed("- "),
        9 => prefixed("1. "),
        10 => prefixed("- [ ] "),
        11 => format!(
            "| {} | {} |\n| --- | --- |\n| {} | {} |",
            tr(app, "markdown.insert_column_one"),
            tr(app, "markdown.insert_column_two"),
            placeholder(),
            placeholder()
        ),
        12 => "\n---\n".to_owned(),
        13 => format!("> [!NOTE]\n> {}", placeholder()),
        14 => format!("> [!TIP]\n> {}", placeholder()),
        15 => format!("> [!IMPORTANT]\n> {}", placeholder()),
        16 => format!("> [!WARNING]\n> {}", placeholder()),
        17 => format!("> [!CRITICAL]\n> {}", placeholder()),
        18 => format!(
            "::: details {}\n{}\n:::",
            tr(app, "markdown.details"),
            placeholder()
        ),
        19 => {
            let placeholder = placeholder();
            let snippet = format!(
                ":::: tabs\n::: tab-item {}\n{}\n:::\n::: tab-item {}\n{}\n:::\n::::",
                tr(app, "markdown.insert_tab_one"),
                placeholder,
                tr(app, "markdown.insert_tab_two"),
                placeholder
            );
            let snippet = document_newlines(text, snippet);
            if let Some(insertion) = parser::tabs_insertion(text, start, end, &snippet) {
                return MarkdownEdit {
                    start: insertion.start as i32,
                    end: insertion.end as i32,
                    replacement: insertion.text.into(),
                    anchor: insertion.anchor as i32,
                    cursor: insertion.cursor as i32,
                };
            }
            snippet
        }
        20 => format!("```ansi\n\\x1b[1;32m{}\\x1b[0m\n```", placeholder()),
        _ => String::new(),
    };
    let replacement = document_newlines(text, replacement);
    let cursor = start + replacement.len();
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: replacement.into(),
        anchor: start as i32,
        cursor: cursor as i32,
    }
}

pub(super) fn invalid_edit(key: &str) -> MarkdownEdit {
    MarkdownEdit {
        start: -1,
        end: -1,
        replacement: key.into(),
        anchor: -1,
        cursor: -1,
    }
}

pub(super) fn separated_insertion(
    text: &str,
    position: usize,
    replacement: String,
) -> MarkdownEdit {
    let position = text
        .floor_char_boundary(position.min(text.len()))
        .min(text.len());
    let before = &text[..position];
    let after = &text[position..];
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let before_double = before.ends_with("\n\n") || before.ends_with("\r\n\r\n");
    let before_single = before.ends_with('\n');
    let after_double = after.starts_with("\n\n") || after.starts_with("\r\n\r\n");
    let after_single = after.starts_with('\n') || after.starts_with("\r\n");
    let leading = if position == 0 || before_double {
        ""
    } else if before_single {
        newline
    } else {
        if text.contains("\r\n") {
            "\r\n\r\n"
        } else {
            "\n\n"
        }
    };
    let trailing = if position == text.len() || after_double {
        ""
    } else if after_single {
        newline
    } else {
        if text.contains("\r\n") {
            "\r\n\r\n"
        } else {
            "\n\n"
        }
    };
    let anchor = position + leading.len();
    let cursor = anchor + replacement.len();
    MarkdownEdit {
        start: position as i32,
        end: position as i32,
        replacement: format!("{leading}{replacement}{trailing}").into(),
        anchor: anchor as i32,
        cursor: cursor as i32,
    }
}

pub(super) fn preview_insertion(
    app: &AppWindow,
    text: &str,
    position: i32,
    kind: i32,
) -> MarkdownEdit {
    let position = text
        .floor_char_boundary((position.max(0) as usize).min(text.len()))
        .min(text.len());
    let edit = syntax_replacement(app, text, position as i32, position as i32, kind);
    if edit.start != position as i32 || edit.end != position as i32 {
        return edit;
    }
    separated_insertion(text, position, edit.replacement.to_string())
}

pub(super) fn table_size(rows: &str, columns: &str) -> Result<(usize, usize), &'static str> {
    let parse = |value: &str| {
        let value = value.trim();
        (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse::<usize>().ok())
            .flatten()
    };
    let rows = parse(rows).filter(|rows| (1..=TABLE_ROWS).contains(rows));
    let columns = parse(columns).filter(|columns| (1..=TABLE_COLUMNS).contains(columns));
    let (Some(rows), Some(columns)) = (rows, columns) else {
        return Err("markdown.table_range");
    };
    if rows.saturating_mul(columns) > TABLE_CELLS {
        return Err("markdown.table_limit");
    }
    Ok((rows, columns))
}

pub(super) fn table_insertion(
    app: &AppWindow,
    text: &str,
    start: i32,
    end: i32,
    rows: &str,
    columns: &str,
) -> MarkdownEdit {
    let (rows, columns) = match table_size(rows, columns) {
        Ok(size) => size,
        Err(key) => return invalid_edit(key),
    };
    let heading = tr(app, "markdown.table_column");
    let headers = (1..=columns)
        .map(|column| heading.replace("{number}", &column.to_string()))
        .collect::<Vec<_>>();
    let empty = (0..columns)
        .map(|_| String::new())
        .collect::<Vec<_>>()
        .join(" | ");
    let mut lines = vec![
        format!("| {} |", headers.join(" | ")),
        format!("| {} |", vec!["---"; columns].join(" | ")),
    ];
    lines.extend((1..rows).map(|_| format!("| {empty} |")));
    let start = text
        .floor_char_boundary((start.max(0) as usize).min(text.len()))
        .min(text.len());
    let end = text
        .floor_char_boundary((end.max(0) as usize).min(text.len()))
        .min(text.len());
    let (start, end) = (start.min(end), start.max(end));
    let replacement = document_newlines(text, lines.join("\n"));
    if start == end {
        return separated_insertion(text, start, replacement);
    }
    let cursor = start.saturating_add(replacement.len());
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: replacement.into(),
        anchor: start as i32,
        cursor: cursor as i32,
    }
}

pub(super) fn table_replacement(
    text: &str,
    start: i32,
    end: i32,
    row: i32,
    column: i32,
    action: i32,
    value: &str,
) -> MarkdownEdit {
    let (Ok(start), Ok(end), Ok(row), Ok(column)) = (
        usize::try_from(start),
        usize::try_from(end),
        usize::try_from(row),
        usize::try_from(column),
    ) else {
        return invalid_edit("tool.invalid");
    };
    let Some(edit) = table::edit(text, start, end, row, column, action, value) else {
        return invalid_edit("tool.invalid");
    };
    let cursor = edit.start.saturating_add(edit.replacement.len());
    MarkdownEdit {
        start: edit.start as i32,
        end: edit.end as i32,
        replacement: edit.replacement.into(),
        anchor: edit.start as i32,
        cursor: cursor as i32,
    }
}

pub(super) fn toggle_task_edit(text: &str, start: i32, end: i32, checked: bool) -> MarkdownEdit {
    let (Ok(start), Ok(end)) = (usize::try_from(start), usize::try_from(end)) else {
        return invalid_edit("tool.invalid");
    };
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return invalid_edit("tool.invalid");
    }
    let marker = text[start..end].get(..3);
    if !matches!(
        (checked, marker),
        (true, Some("[x]" | "[X]")) | (false, Some("[ ]"))
    ) {
        return invalid_edit("tool.invalid");
    }
    let end = start + 3;
    MarkdownEdit {
        start: start as i32,
        end: end as i32,
        replacement: if checked { "[ ]" } else { "[x]" }.into(),
        anchor: start as i32,
        cursor: end as i32,
    }
}
