use super::parser::{MAX_TABLE_CELLS, MAX_TABLE_COLUMNS};

pub(crate) struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Clone)]
struct Row {
    prefix: String,
    leading: bool,
    trailing: bool,
    cells: Vec<String>,
}

struct Parsed {
    newline: String,
    trailing_newline: bool,
    header: Row,
    delimiter: Row,
    rows: Vec<Vec<String>>,
}

pub(crate) fn cells(source: &str, start: usize, end: usize) -> Option<Vec<Vec<String>>> {
    let parsed = parse(source, start, end)?;
    let mut rows = Vec::with_capacity(parsed.rows.len() + 1);
    rows.push(parsed.header.cells);
    rows.extend(parsed.rows);
    Some(rows)
}

pub(crate) fn edit(
    source: &str,
    start: usize,
    end: usize,
    row: usize,
    column: usize,
    action: i32,
    value: &str,
) -> Option<Edit> {
    let mut parsed = parse(source, start, end)?;
    let columns = parsed.delimiter.cells.len();
    let rows = parsed.rows.len() + 1;
    if row > parsed.rows.len() || column >= columns {
        return None;
    }
    match action {
        0 | 1 => {
            if columns >= MAX_TABLE_COLUMNS || rows * (columns + 1) > MAX_TABLE_CELLS {
                return None;
            }
            let at = column + usize::from(action == 1);
            parsed.header.cells.insert(at, String::new());
            parsed.delimiter.cells.insert(at, "---".to_owned());
            for row in &mut parsed.rows {
                row.insert(at, String::new());
            }
        }
        2 => {
            if columns <= 1 {
                return None;
            }
            parsed.header.cells.remove(column);
            parsed.delimiter.cells.remove(column);
            for row in &mut parsed.rows {
                row.remove(column);
            }
        }
        3 | 4 => {
            if (rows + 1) * columns > MAX_TABLE_CELLS {
                return None;
            }
            let blank = || vec![String::new(); columns];
            if action == 3 && row == 0 {
                let previous = std::mem::replace(&mut parsed.header.cells, blank());
                parsed.rows.insert(0, previous);
            } else {
                let at = if action == 4 { row } else { row - 1 };
                parsed.rows.insert(at, blank());
            }
        }
        5 => {
            if parsed.rows.is_empty() {
                return None;
            }
            if row == 0 {
                parsed.header.cells = parsed.rows.remove(0);
            } else {
                parsed.rows.remove(row - 1);
            }
        }
        6 => {
            let value = cell(value);
            if row == 0 {
                parsed.header.cells[column] = value;
            } else {
                parsed.rows[row - 1][column] = value;
            }
        }
        _ => return None,
    }
    Some(Edit {
        start,
        end,
        replacement: render(&parsed),
    })
}

fn parse(source: &str, start: usize, end: usize) -> Option<Parsed> {
    if start >= end {
        return None;
    }
    let raw = source.get(start..end)?;
    let trailing_newline = raw.ends_with('\n');
    let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" }.to_owned();
    let mut lines = raw
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect::<Vec<_>>();
    if trailing_newline {
        lines.pop();
    }
    if lines.len() < 2 {
        return None;
    }
    let parsed = lines
        .iter()
        .map(|line| row(line))
        .collect::<Option<Vec<_>>>()?;
    let columns = parsed[1].cells.len();
    if !(1..=MAX_TABLE_COLUMNS).contains(&columns)
        || (parsed.len() - 1) * columns > MAX_TABLE_CELLS
        || parsed.iter().any(|row| row.cells.len() > columns)
        || parsed[1].cells.iter().any(|cell| !delimiter(cell))
    {
        return None;
    }
    let mut header = parsed[0].clone();
    fit(&mut header, columns);
    let mut delimiter = parsed[1].clone();
    delimiter.cells = delimiter
        .cells
        .iter()
        .map(|cell| cell.trim().to_owned())
        .collect();
    fit(&mut delimiter, columns);
    let rows = parsed[2..]
        .iter()
        .cloned()
        .map(|mut row| {
            fit(&mut row, columns);
            row.cells
        })
        .collect();
    Some(Parsed {
        newline,
        trailing_newline,
        header,
        delimiter,
        rows,
    })
}

fn row(line: &str) -> Option<Row> {
    let (prefix, rest) = split_prefix(line);
    let rest = rest.trim_end();
    let leading = rest.starts_with('|');
    let body = if leading { &rest[1..] } else { rest };
    let trailing = rest
        .as_bytes()
        .iter()
        .rposition(|byte| *byte == b'|')
        .is_some_and(|index| index == rest.len() - 1 && !escaped(rest.as_bytes(), index));
    let mut cells = Vec::new();
    let mut start = 0;
    for (index, byte) in body.bytes().enumerate() {
        if byte == b'|' && !escaped(body.as_bytes(), index) {
            cells.push(body[start..index].trim().to_owned());
            start = index + 1;
        }
    }
    cells.push(body[start..].trim().to_owned());
    if trailing {
        cells.pop();
    }
    Some(Row {
        prefix: prefix.to_owned(),
        leading,
        trailing,
        cells,
    })
}

fn split_prefix(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut index = 0;
    loop {
        let mut spaces = 0;
        while index < bytes.len() && bytes[index] == b' ' && spaces < 3 {
            index += 1;
            spaces += 1;
        }
        if index < bytes.len() && bytes[index] == b'>' {
            index += 1;
            if index < bytes.len() && bytes[index] == b' ' {
                index += 1;
            }
            continue;
        }
        while index < bytes.len() && bytes[index] == b' ' {
            index += 1;
        }
        break;
    }
    (&line[..index], &line[index..])
}

fn escaped(bytes: &[u8], index: usize) -> bool {
    bytes[..index]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        % 2
        == 1
}

fn delimiter(cell: &str) -> bool {
    let cell = cell.trim();
    let cell = cell.strip_prefix(':').unwrap_or(cell);
    let cell = cell.strip_suffix(':').unwrap_or(cell);
    !cell.is_empty() && cell.bytes().all(|byte| byte == b'-')
}

fn fit(row: &mut Row, columns: usize) {
    row.cells.resize(columns, String::new());
}

fn cell(value: &str) -> String {
    let clean = value
        .chars()
        .map(|character| {
            if matches!(character, '\r' | '\n') {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let clean = clean.trim();
    let mut escaped = String::with_capacity(clean.len());
    let mut slashes = 0;
    for character in clean.chars() {
        if character == '|' {
            if slashes % 2 == 0 {
                escaped.push('\\');
            }
            escaped.push(character);
            slashes = 0;
        } else {
            escaped.push(character);
            slashes = if character == '\\' { slashes + 1 } else { 0 };
        }
    }
    escaped
}

fn render(parsed: &Parsed) -> String {
    let mut output = String::new();
    render_row(&mut output, &parsed.header);
    output.push_str(&parsed.newline);
    render_row(&mut output, &parsed.delimiter);
    for cells in &parsed.rows {
        output.push_str(&parsed.newline);
        render_cells(
            &mut output,
            &parsed.header.prefix,
            parsed.header.leading,
            parsed.header.trailing,
            cells,
        );
    }
    if parsed.trailing_newline {
        output.push_str(&parsed.newline);
    }
    output
}

fn render_row(output: &mut String, row: &Row) {
    render_cells(output, &row.prefix, row.leading, row.trailing, &row.cells);
}

fn render_cells(
    output: &mut String,
    prefix: &str,
    leading: bool,
    trailing: bool,
    cells: &[String],
) {
    output.push_str(prefix);
    if leading || cells.len() == 1 || cells[0].is_empty() {
        output.push_str("| ");
    }
    output.push_str(&cells.join(" | "));
    if trailing || cells.len() == 1 || cells.last().is_some_and(String::is_empty) {
        output.push_str(" |");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(source: &str, row: usize, column: usize, action: i32, value: &str) -> String {
        let edit = edit(source, 0, source.len(), row, column, action, value).unwrap();
        assert_eq!((edit.start, edit.end), (0, source.len()));
        edit.replacement
    }

    #[test]
    fn column_and_row_operations_preserve_alignment_and_raw_cells() {
        let source = "| A | B |\n| :--- | ---: |\n| x\\|y | z |\n";
        assert_eq!(
            apply(source, 0, 1, 0, ""),
            "| A |  | B |\n| :--- | --- | ---: |\n| x\\|y |  | z |\n"
        );
        assert_eq!(apply(source, 0, 1, 2, ""), "| A |\n| :--- |\n| x\\|y |\n");
        assert_eq!(
            apply(source, 1, 0, 3, ""),
            "| A | B |\n| :--- | ---: |\n|  |  |\n| x\\|y | z |\n"
        );
        assert_eq!(
            apply(source, 0, 0, 5, ""),
            "| x\\|y | z |\n| :--- | ---: |\n"
        );
    }

    #[test]
    fn table_edit_handles_optional_outer_pipes_and_crlf() {
        let source = "A | B\r\n--- | ---:\r\n1 | 2\r\n";
        assert_eq!(
            apply(source, 1, 1, 1, ""),
            "A | B |  |\r\n--- | ---: | ---\r\n1 | 2 |  |\r\n"
        );
        assert_eq!(
            apply(source, 1, 0, 6, "left | right\nnext"),
            "A | B\r\n--- | ---:\r\nleft \\| right next | 2\r\n"
        );
    }

    #[test]
    fn edited_tables_keep_empty_edges_and_single_columns_parseable() {
        let padded = "| A | B |  \n| --- | --- |  \n| 1 | 2 |  \n";
        assert_eq!(apply(padded, 0, 0, 2, ""), "| B |\n| --- |\n| 2 |\n");
        let source = "A | B\n--- | ---\n1 | 2\n";
        for (column, action, columns) in [(0, 0, 3), (1, 1, 3), (0, 2, 1), (1, 2, 1)] {
            let updated = apply(source, 0, column, action, "");
            let rendered =
                super::super::parser::parse(&updated, false, false, &Default::default()).unwrap();
            let mut blocks = rendered.blocks;
            assert_eq!(blocks[0].take_table().columns, columns);
        }
    }

    #[test]
    fn edits_stay_within_render_limits_and_never_truncate_extra_cells() {
        let row = format!("|{}\n", " A |".repeat(64));
        let header = format!("{row}|{}\n", " --- |".repeat(64));
        assert!(edit(&header, 0, header.len(), 0, 0, 1, "").is_none());
        let full = header + &row.repeat(255);
        assert!(edit(&full, 0, full.len(), 0, 0, 4, "").is_none());
        let extra = "A | B\n--- | ---\n1 | 2 | 3\n";
        assert!(edit(extra, 0, extra.len(), 0, 0, 6, "new").is_none());
    }

    #[test]
    fn table_edit_preserves_blockquote_prefixes() {
        let source = "> | A | B |\n> | --- | --- |\n> | 1 | 2 |";
        assert_eq!(
            apply(source, 1, 0, 4, ""),
            "> | A | B |\n> | --- | --- |\n> | 1 | 2 |\n> |  |  |"
        );
    }

    #[test]
    fn table_edit_refuses_to_remove_the_last_row_or_column() {
        let one = "| A |\n| --- |\n";
        assert!(edit(one, 0, one.len(), 0, 0, 2, "").is_none());
        assert!(edit(one, 0, one.len(), 0, 0, 5, "").is_none());
    }

    #[test]
    fn table_raw_cells_keep_inline_markdown_and_escaped_pipes() {
        let source = "| **A** | `x\\|y` |\n| --- | --- |\n| [B](https://example.org) | C |";
        assert_eq!(
            cells(source, 0, source.len()).unwrap(),
            vec![
                vec!["**A**".to_owned(), "`x\\|y`".to_owned()],
                vec!["[B](https://example.org)".to_owned(), "C".to_owned()]
            ]
        );
    }
}
