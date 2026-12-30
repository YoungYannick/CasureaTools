use super::Jobs;
use crate::{
    AppWindow, NetworkRow, Results, Tools,
    tools::{model, save, tr},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::collections::HashSet;

type Rows = ModelRc<NetworkRow>;
type Labels = ModelRc<SharedString>;

pub(super) fn address(addr: std::net::SocketAddr) -> String {
    match addr {
        std::net::SocketAddr::V6(v6) if v6.scope_id() > 0 => {
            format!("{}%{}", v6.ip(), v6.scope_id())
        }
        _ => addr.ip().to_string(),
    }
}

fn translated(ports: bool, proxy: bool, index: usize, value: &str) -> bool {
    (ports && index == 1 && value.starts_with("@port."))
        || (proxy && matches!(index, 6 | 9) && value.starts_with("@proxy."))
}

fn numeric_key(value: &str, latency: bool) -> Option<u64> {
    if latency {
        let (millis, fraction) = value.split_once('.')?;
        if fraction.len() != 2 {
            return None;
        }
        millis
            .parse::<u64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(fraction.parse().ok()?)
    } else {
        value.parse().ok()
    }
}

fn arrange(
    app: &AppWindow,
    rows: Rows,
    sort: i32,
    reverse: bool,
    query: &str,
    ports: bool,
    proxy: bool,
) -> Rows {
    let needle = query.trim().to_lowercase();
    let mut output = Vec::new();
    for mut row in rows.iter() {
        let mut matches = Vec::new();
        let cells: Vec<_> = row
            .cells
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let value = if translated(ports, proxy, index, &s) {
                    tr(app, &s[1..])
                } else {
                    s
                };
                matches.push(!needle.is_empty() && value.to_lowercase().contains(&needle));
                value
            })
            .collect();
        if needle.is_empty() || matches.contains(&true) {
            row.cells = model(cells);
            row.hits = model(matches);
            output.push(row);
        }
    }
    if sort >= 0 {
        output.sort_by_cached_key(|row| {
            let value = row.cells.row_data(sort as usize).unwrap_or_default();
            (
                numeric_key(&value, proxy && matches!(sort, 7 | 8)),
                value.to_lowercase(),
            )
        });
        if reverse {
            output.reverse();
        }
    }
    model(output)
}

fn toggle(ids: ModelRc<i32>, id: i32) -> ModelRc<i32> {
    let mut values: Vec<_> = ids.iter().collect();
    if let Some(i) = values.iter().position(|n| *n == id) {
        values.remove(i);
    } else {
        values.push(id);
    }
    model(values)
}

// 剪贴板和文本文件使用制表符，CSV 保留换行、双引号和空列
fn render<'a>(lines: impl IntoIterator<Item = &'a [String]>, csv: bool) -> String {
    let mut text = String::new();
    if csv {
        text.push('\u{feff}');
    }
    for (i, row) in lines.into_iter().enumerate() {
        if i > 0 {
            text.push_str("\r\n");
        }
        for (j, cell) in row.iter().enumerate() {
            if j > 0 {
                text.push(if csv { ',' } else { '\t' });
            }
            if csv {
                text.push('"');
                if cell.trim_start().starts_with(['=', '+', '-', '@']) {
                    text.push('\'');
                }
                text.push_str(&cell.replace('"', "\"\""));
                text.push('"');
            } else {
                text.push_str(&cell.replace(['\t', '\r', '\n'], " "));
            }
        }
    }
    text
}

fn export(
    app: &AppWindow,
    jobs: &Jobs,
    csv: bool,
    render: impl FnOnce() -> String + Send + 'static,
) {
    let ext = if csv { "csv" } else { "txt" };
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr(app, "net.export").as_str())
        .set_file_name(format!(
            "{}.{ext}",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ))
        .add_filter(ext.to_uppercase(), &[ext])
        .save_file()
    else {
        return;
    };
    let key = format!("export-{}", app.get_page().id);
    jobs.run(
        &key,
        move |token| {
            let text = render();
            token.check()?;
            save(&path, text.as_bytes())
        },
        |app, result| match result {
            Ok(()) => app.global::<Tools>().invoke_notice(tr(app, "net.saved")),
            Err(issue) => issue.show(app),
        },
    );
}

fn lines(
    headers: Labels,
    rows: Rows,
    selected: ModelRc<i32>,
    hidden: ModelRc<i32>,
    header: bool,
    column: i32,
) -> Vec<Vec<String>> {
    let selected: HashSet<_> = selected.iter().collect();
    let cols: Vec<_> = (0..headers.row_count())
        .filter(|&i| {
            if column >= 0 {
                i as i32 == column
            } else {
                !hidden.iter().any(|id| id == i as i32)
            }
        })
        .collect();
    let pick = |values: Labels, _id| {
        cols.iter()
            .map(|&i| values.row_data(i).unwrap_or_default().to_string())
            .collect()
    };
    let mut lines = Vec::new();
    if header {
        lines.push(pick(headers, -1));
    }
    for row in rows
        .iter()
        .filter(|r| selected.is_empty() || selected.contains(&r.id))
    {
        lines.push(pick(row.cells, row.id));
    }
    lines
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let api = app.global::<Results>();
    let weak = app.as_weak();
    api.on_arrange(move |rows, sort, reverse, query, _, ports, proxy| {
        let Some(app) = weak.upgrade() else {
            return rows;
        };
        arrange(&app, rows, sort, reverse, &query, ports, proxy)
    });
    api.on_includes(|ids, id| ids.iter().any(|x| x == id));
    api.on_column_widths(|weights, available| {
        // 按累计边界取整，避免每列的舍入误差触发横向滚动条
        let scale = available.floor() / weights.iter().sum::<f32>().max(1.0);
        let mut edge = 0.0_f32;
        model(
            weights
                .iter()
                .map(|weight| {
                    let left = edge.round();
                    edge += weight * scale;
                    edge.round() - left
                })
                .collect(),
        )
    });
    api.on_toggle(toggle);
    api.on_range(|rows, from, to| {
        model(
            rows.iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    (from.min(to)..=from.max(to))
                        .contains(&(i as i32))
                        .then_some(r.id)
                })
                .collect(),
        )
    });
    api.on_retain(|ids, rows| {
        let present: HashSet<_> = rows.iter().map(|r| r.id).collect();
        model(ids.iter().filter(|id| present.contains(id)).collect())
    });
    api.on_index(|rows, id| {
        rows.iter()
            .position(|r| r.id == id)
            .map_or(-1, |i| i as i32)
    });
    api.on_find(|rows, id| rows.iter().find(|r| r.id == id).unwrap_or_default());
    let weak = app.as_weak();
    let jobs = jobs.clone();
    api.on_output(move |headers, rows, ids, hidden, header, col, format| {
        let Some(app) = weak.upgrade() else { return };
        let data = lines(headers, rows, ids, hidden, header, col);
        if format == 0 {
            app.global::<Tools>()
                .invoke_copy(render(data.iter().map(Vec::as_slice), false).into());
            return;
        }
        let csv = format == 2;
        export(&app, &jobs, csv, move || {
            render(data.iter().map(Vec::as_slice), csv)
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latency_sort_uses_hundredths_of_a_millisecond() {
        assert!(numeric_key("2.99", true) < numeric_key("10.00", true));
        assert_eq!(numeric_key("0.01", true), Some(1));
        assert_eq!(numeric_key("", true), None);
        assert_eq!(numeric_key("65535", false), Some(65535));
    }

    #[test]
    fn translation_is_limited_to_status_and_reason_columns() {
        for index in 0..10 {
            assert_eq!(
                translated(false, true, index, "@proxy.ok"),
                matches!(index, 6 | 9)
            );
            assert!(!translated(false, false, index, "@proxy.ok"));
            assert_eq!(translated(true, false, index, "@port.bound"), index == 1);
        }
    }

    #[test]
    fn export_uses_visible_order_selected_ids_and_exact_columns() {
        let fields = |a: &str, b: &str| model(vec![a.into(), b.into()]);
        let row = |id, name: &str| NetworkRow {
            id,
            cells: fields("hidden", name),
            ..Default::default()
        };
        let data = lines(
            fields("PID", "名称"),
            model(vec![row(2, "a,\"b"), row(0, "skip"), row(1, "")]),
            model(vec![1, 2]),
            model(vec![0]),
            true,
            -1,
        );
        assert_eq!(
            render(data.iter().map(Vec::as_slice), false),
            "名称\r\na,\"b\r\n"
        );
        assert_eq!(
            render(data.iter().map(Vec::as_slice), true),
            "\u{feff}\"名称\"\r\n\"a,\"\"b\"\r\n\"\""
        );
    }

    #[test]
    fn selected_rows_keep_all_visible_columns() {
        let row = |id, name: &str| NetworkRow {
            id,
            cells: model(vec![name.into(), "user".into(), "key".into()]),
            ..Default::default()
        };
        let data = lines(
            model(vec!["地址".into(), "用户".into(), "密码".into()]),
            model(vec![row(2, "c"), row(1, "b"), row(0, "a")]),
            model(vec![0, 2]),
            model(vec![]),
            true,
            -1,
        );
        assert_eq!(
            render(data.iter().map(Vec::as_slice), false),
            "地址\t用户\t密码\r\nc\tuser\tkey\r\na\tuser\tkey"
        );
        assert_eq!(
            render(data.iter().map(Vec::as_slice), true),
            "\u{feff}\"地址\",\"用户\",\"密码\"\r\n\"c\",\"user\",\"key\"\r\n\"a\",\"user\",\"key\""
        );
    }
}
