mod core;

use crate::services::lock_unpoisoned;
use crate::tools::{Issue, Jobs, model, tr};
use crate::{AppWindow, Strings, StringsFrequency, Tools};
use core::{Frequency, Operation, Position, Preview, Statistics};
use slint::{ComponentHandle, Model, ModelRc, ModelTracker};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    frequencies: Arc<Vec<Frequency>>,
    view: Arc<Vec<Frequency>>,
    fresh: bool,
    distribution_error: bool,
}

struct Computed {
    preview: Result<Preview, Issue>,
    full: Statistics,
    selected: Statistics,
    anchor: Position,
    cursor: Position,
    start: Position,
    end: Position,
    actual: Option<(Position, Position)>,
    output: String,
    frequencies: Result<Vec<Frequency>, Issue>,
}

#[derive(Clone)]
struct Labels {
    space: String,
    tab: String,
    lf: String,
    cr: String,
    crlf: String,
    whitespace: String,
}

impl Labels {
    fn new(app: &AppWindow) -> Self {
        Self {
            space: tr(app, "strings.space").into(),
            tab: tr(app, "strings.tab").into(),
            lf: tr(app, "strings.lf").into(),
            cr: tr(app, "strings.cr").into(),
            crlf: tr(app, "strings.crlf").into(),
            whitespace: tr(app, "strings.whitespace").into(),
        }
    }

    fn show(&self, content: &str) -> String {
        match content {
            " " => self.space.clone(),
            "\t" => self.tab.clone(),
            "\n" => self.lf.clone(),
            "\r" => self.cr.clone(),
            "\r\n" => self.crlf.clone(),
            value if value.chars().all(|c| c.is_whitespace() || c.is_control()) => format!(
                "{} {}",
                self.whitespace,
                value
                    .chars()
                    .map(|c| format!("U+{:04X}", c as u32))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            value => value.to_owned(),
        }
    }
}

struct Frequencies {
    rows: Arc<Vec<Frequency>>,
    labels: Labels,
}

// 每次只组装可见分布行，避免在主线程复制整张长表
impl Model for Frequencies {
    type Data = StringsFrequency;

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row_data(&self, index: usize) -> Option<Self::Data> {
        self.rows.get(index).map(|row| StringsFrequency {
            content: row.content.as_str().into(),
            label: self.labels.show(&row.content).into(),
            count: row.count.to_string().into(),
            share: format!("{:.2}%", row.share * 100.0).into(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }
}

fn numbers(stats: &Statistics) -> ModelRc<slint::SharedString> {
    model(
        [
            stats.characters,
            stats.non_whitespace,
            stats.words,
            stats.lines,
            stats.sentences,
            stats.paragraphs,
            stats.bytes,
        ]
        .into_iter()
        .map(|n| n.to_string().into())
        .collect(),
    )
}

fn range_text(app: &AppWindow, start: Position, end: Position) -> String {
    format!(
        "{} {}:{}–{}:{}",
        tr(app, "strings.actual_range"),
        start.line,
        start.column,
        end.line,
        end.column
    )
}

pub(crate) fn self_check() -> Result<(), Issue> {
    let cases = [
        ("hELLO NASA. nEXT API!", "Hello nasa. Next api!"),
        ("ÄAB 中文", "äab 中文"),
        ("ßa", "SSA"),
        ("hELLO NASA", "Hello Nasa"),
        ("XMLHttpRequest", "xmlHttpRequest"),
        ("XMLHttpRequest", "XmlHttpRequest"),
        ("XMLHttpRequest", "xml_http_request"),
        ("XMLHttpRequest", "XML_HTTP_REQUEST"),
        ("XMLHttpRequest", "xml-http-request"),
        ("aB cD", "Ab Cd"),
        ("hello WORLD", "Hello WORLD"),
        ("AB中CD\r\nEF", "aB中cD\r\neF"),
        ("AB中CD\r\nEF", "Ab中Cd\r\nEf"),
    ];
    for (index, (source, expected)) in cases.into_iter().enumerate() {
        if core::preview(source, None, Operation::Transform(index), true, || Ok(()))?.replacement
            != expected
        {
            return Err(Issue::new("tool.failed"));
        }
    }
    for (index, expected) in [
        "a z\r\nb a\nc m\r",
        "c m\r\nb a\na z\r",
        "b a\r\nc m\na z\r",
        "a z\r\nc m\nb a\r",
        "b a\r\nc m\na z\r",
    ]
    .into_iter()
    .enumerate()
    {
        if core::preview(
            "a z\r\nc m\nb a\r",
            None,
            Operation::Sort(index),
            true,
            || Ok(()),
        )?
        .replacement
            != expected
        {
            return Err(Issue::new("tool.failed"));
        }
    }
    let stats = core::statistics("A\r\n😀", || Ok(()))?;
    let selected = core::preview("z\r\na\nKEEP", Some(1..5), Operation::Sort(0), true, || {
        Ok(())
    })?;
    if stats.characters != 3
        || stats.bytes != 7
        || stats.lines != 2
        || selected.range != (0..5)
        || selected.replacement != "a\r\nz\n"
    {
        return Err(Issue::new("tool.failed"));
    }
    Ok(())
}

fn render(app: &AppWindow, jobs: &Jobs, shared: &Arc<Mutex<State>>) {
    jobs.cancel("strings.copy");
    let ui = app.global::<Strings>();
    let data = {
        let state = lock_unpoisoned(shared);
        if !state.fresh {
            return;
        }
        state.frequencies.clone()
    };
    let query = ui.get_filter().to_lowercase();
    let column = ui.get_sort_column();
    let descending = ui.get_descending();
    let labels = Labels::new(app);
    let shared = shared.clone();
    ui.set_selected_row(-1);
    ui.set_analysis_ready(false);
    jobs.run(
        "strings.distribution",
        move |token| {
            let mut rows = Vec::new();
            for (i, row) in data.iter().enumerate() {
                if i % 4096 == 0 {
                    token.check()?;
                }
                if query.is_empty()
                    || row.content.to_lowercase().contains(&query)
                    || labels.show(&row.content).to_lowercase().contains(&query)
                {
                    rows.push(row.clone());
                }
            }
            rows.sort_by(|a, b| {
                let order = if column == 0 {
                    a.content.cmp(&b.content)
                } else {
                    a.count.cmp(&b.count)
                };
                (if descending { order.reverse() } else { order })
                    .then_with(|| a.content.cmp(&b.content))
            });
            token.check()?;
            Ok(rows)
        },
        move |app, result| {
            let ui = app.global::<Strings>();
            match result {
                Ok(rows) => {
                    let rows = Arc::new(rows);
                    let clear_error = {
                        let mut state = lock_unpoisoned(&shared);
                        state.view = rows.clone();
                        std::mem::take(&mut state.distribution_error)
                    };
                    ui.set_rows(ModelRc::new(Frequencies {
                        rows,
                        labels: Labels::new(app),
                    }));
                    if clear_error {
                        ui.set_issue(Default::default());
                    }
                    ui.set_analysis_ready(true);
                }
                Err(issue) => {
                    lock_unpoisoned(&shared).distribution_error = true;
                    ui.set_issue(issue.text(app));
                    ui.set_analysis_ready(true);
                }
            }
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let shared = Arc::new(Mutex::new(State::default()));
    let ui = app.global::<Strings>();
    ui.on_byte_length(|text| text.len() as i32);
    let weak = app.as_weak();
    let queue = jobs.clone();
    let state = shared.clone();
    ui.on_invalidate(move || {
        queue.cancel("strings");
        queue.cancel("strings.distribution");
        queue.cancel("strings.copy");
        {
            let mut state = lock_unpoisoned(&state);
            state.fresh = false;
            state.distribution_error = false;
        }
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Strings>();
            ui.set_ready(false);
            ui.set_analysis_ready(false);
            ui.set_busy(false);
            ui.set_issue(Default::default());
        }
    });

    let weak = app.as_weak();
    let queue = jobs.clone();
    let state = shared.clone();
    ui.on_run(move || {
        let Some(app) = weak.upgrade() else { return };
        queue.cancel("strings.distribution");
        queue.cancel("strings.copy");
        {
            let mut state = lock_unpoisoned(&state);
            state.fresh = false;
            state.distribution_error = false;
        }
        let ui = app.global::<Strings>();
        let source = ui.get_source().to_string();
        let anchor = ui.get_anchor().max(0) as usize;
        let cursor = ui.get_cursor().max(0) as usize;
        let scope = ui.get_scope();
        let operation = if ui.get_category() == 1 {
            Operation::Sort(ui.get_operation().max(0) as usize)
        } else {
            Operation::Transform(ui.get_operation().max(0) as usize)
        };
        let ignore_case = ui.get_ignore_case();
        let distribution_case = ui.get_distribution_case();
        let distribution_scope = ui.get_distribution_scope();
        let words = ui.get_distribution_kind() == 0;
        ui.set_ready(false);
        ui.set_analysis_ready(false);
        ui.set_busy(true);
        app.global::<Tools>().invoke_settings();
        let state = state.clone();
        let renderer = queue.clone();
        queue.run(
            "strings",
            move |token| {
                let selection = core::snap_range(&source, anchor..cursor);
                let full = core::statistics(&source, || token.check())?;
                let selected = core::statistics(&source[selection.clone()], || token.check())?;
                let preview = core::preview(
                    &source,
                    if scope == 1 {
                        Some(selection.clone())
                    } else {
                        None
                    },
                    operation,
                    ignore_case,
                    || token.check(),
                );
                let text = if distribution_scope == 1 {
                    &source[selection.clone()]
                } else {
                    &source
                };
                let frequencies =
                    core::distribution(text, words, distribution_case, || token.check());
                let actual = preview.as_ref().ok().map(|preview| {
                    (
                        core::position(&source, preview.range.start),
                        core::position(&source, preview.range.end),
                    )
                });
                let anchor = core::position(&source, anchor);
                let cursor = core::position(&source, cursor);
                let start = core::position(&source, selection.start);
                let end = core::position(&source, selection.end);
                let mut output = source;
                if let Ok(preview) = &preview {
                    output.replace_range(preview.range.clone(), &preview.replacement);
                }
                token.check()?;
                Ok(Computed {
                    preview,
                    full,
                    selected,
                    anchor,
                    cursor,
                    start,
                    end,
                    actual,
                    output,
                    frequencies,
                })
            },
            move |app, result| {
                let ui = app.global::<Strings>();
                ui.set_busy(false);
                match result {
                    Ok(data) => {
                        ui.set_full_stats(numbers(&data.full));
                        ui.set_selection_stats(numbers(&data.selected));
                        let caret = data.cursor;
                        let anchor = data.anchor;
                        let start = data.start;
                        let end = data.end;
                        ui.set_caret_info(
                            format!(
                                "{} {}  {} {}  {} {}",
                                tr(app, "strings.line"),
                                caret.line,
                                tr(app, "strings.column"),
                                caret.column,
                                tr(app, "strings.position"),
                                caret.position
                            )
                            .into(),
                        );
                        ui.set_selection_info(
                            format!(
                                "{} {}:{}–{}:{}  ({}–{})",
                                tr(app, "strings.selection"),
                                start.line,
                                start.column,
                                end.line,
                                end.column,
                                anchor.position.min(caret.position),
                                anchor.position.max(caret.position)
                            )
                            .into(),
                        );
                        match data.preview {
                            Ok(_) => {
                                ui.set_output(data.output.into());
                                if let Some((start, end)) = data.actual {
                                    ui.set_range_info(range_text(app, start, end).into());
                                } else {
                                    ui.set_range_info(Default::default());
                                }
                                ui.set_issue(Default::default());
                                ui.set_ready(true);
                            }
                            Err(issue) => {
                                ui.set_issue(issue.text(app));
                                ui.set_range_info(Default::default());
                            }
                        }
                        match data.frequencies {
                            Ok(rows) => {
                                let mut state = lock_unpoisoned(&state);
                                state.frequencies = Arc::new(rows);
                                state.fresh = true;
                            }
                            Err(issue) => {
                                *lock_unpoisoned(&state) = State::default();
                                ui.set_rows(Default::default());
                                ui.set_selected_row(-1);
                                if ui.get_ready() {
                                    ui.set_issue(issue.text(app));
                                }
                                return;
                            }
                        }
                        render(app, &renderer, &state);
                    }
                    Err(issue) => {
                        ui.set_issue(issue.text(app));
                    }
                }
            },
        );
    });

    let weak = app.as_weak();
    let queue = jobs.clone();
    let state = shared.clone();
    ui.on_render_distribution(move || {
        if let Some(app) = weak.upgrade() {
            render(&app, &queue, &state);
        }
    });

    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_copy_distribution(move |selected| {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Strings>();
        if !ui.get_analysis_ready() {
            return;
        }
        let rows = lock_unpoisoned(&shared).view.clone();
        let labels = Labels::new(&app);
        let selected_row = usize::try_from(ui.get_selected_row()).ok();
        queue.run(
            "strings.copy",
            move |token| {
                let mut output = String::new();
                for (i, row) in rows.iter().enumerate() {
                    if i % 4096 == 0 {
                        token.check()?;
                    }
                    if selected && Some(i) != selected_row {
                        continue;
                    }
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    use std::fmt::Write;
                    let _ = write!(
                        output,
                        "{}\t{}\t{:.2}%",
                        labels.show(&row.content),
                        row.count,
                        row.share * 100.0
                    );
                }
                token.check()?;
                Ok(output)
            },
            |app, result| {
                if let Ok(text) = result
                    && !text.is_empty()
                {
                    app.global::<Tools>().invoke_copy(text.into());
                }
            },
        );
    });
}
