use super::Jobs;
use crate::{
    AppWindow, NetworkRow, Results, Tools,
    tools::{model, save, tr},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::collections::HashSet;

type Rows = ModelRc<NetworkRow>;
type Labels = ModelRc<SharedString>;
type Credentials<'a> = &'a dyn Fn(i32) -> [String; 2];

fn arrange(app: &AppWindow, rows: Rows, sort: i32, reverse: bool, query: &str) -> Rows {
    let needle = query.trim().to_lowercase();
    let mut output = Vec::new();
    for mut row in rows.iter() {
        let mut matches = Vec::new();
        let cells: Vec<_> = row
            .cells
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let value = if (index == 1 && s.starts_with("@port.")) || s.starts_with("@proxy.") {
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
            (value.parse::<u64>().ok(), value.to_lowercase())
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
fn render(lines: &[Vec<String>], csv: bool) -> String {
    let mut text = String::new();
    if csv {
        text.push('\u{feff}');
    }
    for (i, row) in lines.iter().enumerate() {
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

fn lines(
    headers: Labels,
    rows: Rows,
    selected: ModelRc<i32>,
    hidden: ModelRc<i32>,
    header: bool,
    column: i32,
    credentials: Option<Credentials<'_>>,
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
    let pick = |values: Labels, id| {
        let mut cells: Vec<_> = cols
            .iter()
            .map(|&i| values.row_data(i).unwrap_or_default().to_string())
            .collect();
        if let Some(credentials) = credentials {
            cells.extend(credentials(id));
        }
        cells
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

pub(super) fn install(
    app: &AppWindow,
    jobs: &Jobs,
    credentials: impl Fn(i32) -> [String; 2] + 'static,
) {
    let api = app.global::<Results>();
    let weak = app.as_weak();
    api.on_arrange(move |rows, sort, reverse, query, _| {
        arrange(&weak.unwrap(), rows, sort, reverse, &query)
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
    api.on_history(|old, status| {
        let now = chrono::Local::now().format("%H:%M:%S");
        let mut next = format!("{now}    {status}");
        for line in old.lines().take(39) {
            next.push('\n');
            next.push_str(line);
        }
        next.into()
    });
    let weak = app.as_weak();
    let jobs = jobs.clone();
    api.on_output(
        move |headers, rows, ids, hidden, header, col, format, include_credentials| {
            let Some(app) = weak.upgrade() else { return };
            let include = include_credentials && col == -1 && app.get_page().id == "proxy_check";
            let extra = |id| {
                if id == -1 {
                    [
                        tr(&app, "proxy.username").to_string(),
                        tr(&app, "proxy.password").to_string(),
                    ]
                } else {
                    credentials(id)
                }
            };
            let data = lines(
                headers,
                rows,
                ids,
                hidden,
                header,
                col,
                include.then_some(&extra as Credentials<'_>),
            );
            if format == 0 {
                app.global::<Tools>()
                    .invoke_copy(render(&data, false).into());
                return;
            }
            let csv = format == 2;
            let ext = if csv { "csv" } else { "txt" };
            let Some(path) = rfd::FileDialog::new()
                .set_title(tr(&app, "net.export").as_str())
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
                    let text = render(&data, csv);
                    token.check()?;
                    save(&path, text.as_bytes())
                },
                |app, result| match result {
                    Ok(()) => app.global::<Tools>().invoke_notice(tr(app, "net.saved")),
                    Err(issue) => issue.show(app),
                },
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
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
            None,
        );
        assert_eq!(render(&data, false), "名称\r\na,\"b\r\n");
        assert_eq!(
            render(&data, true),
            "\u{feff}\"名称\"\r\n\"a,\"\"b\"\r\n\"\""
        );
    }

    #[test]
    fn credentials_follow_original_rows_after_sorting_and_selection() {
        let row = |id, name: &str| NetworkRow {
            id,
            cells: model(vec![name.into()]),
            ..Default::default()
        };
        let export = |extra: Option<Credentials<'_>>| {
            lines(
                model(vec!["地址".into()]),
                model(vec![row(2, "c"), row(1, "b"), row(0, "a")]),
                model(vec![0, 2]),
                model(vec![]),
                true,
                -1,
                extra,
            )
        };
        assert_eq!(render(&export(None), false), "地址\r\nc\r\na");
        let fields = export(Some(&|id| match id {
            -1 => ["用户".into(), "密码".into()],
            0 => ["user".into(), "a,\"b".into()],
            2 => Default::default(),
            _ => panic!("不应读取未选择的凭据"),
        }));
        assert_eq!(
            render(&fields, false),
            "地址\t用户\t密码\r\nc\t\t\r\na\tuser\ta,\"b"
        );
        assert_eq!(
            render(&fields, true),
            "\u{feff}\"地址\",\"用户\",\"密码\"\r\n\"c\",\"\",\"\"\r\n\"a\",\"user\",\"a,\"\"b\""
        );
    }
}
