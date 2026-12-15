mod compare;

use crate::{
    AppWindow, Diff, DiffPiece, DiffRow, DiffSide, Tools,
    tools::{Jobs, model},
};
use compare::{Comparison, Options, Side};
use slint::{ComponentHandle, Model, ModelRc, ModelTracker};

impl From<&Side> for DiffSide {
    fn from(side: &Side) -> Self {
        Self {
            number: side.number as i32,
            pieces: model(
                side.pieces
                    .iter()
                    .map(|(text, changed)| DiffPiece {
                        text: text.as_str().into(),
                        changed: *changed,
                    })
                    .collect(),
            ),
        }
    }
}

// 比较结束后整份结果只读，按可见行组装显示片段，避免在主线程一次创建几万个模型
impl Model for Comparison {
    type Data = DiffRow;

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row_data(&self, row: usize) -> Option<DiffRow> {
        self.rows.get(row).map(|row| DiffRow {
            left: (&row.left).into(),
            right: (&row.right).into(),
            changed: row.changed,
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }
}

fn reset(ui: &Diff<'_>) {
    ui.set_ready(false);
    ui.set_busy(false);
    ui.set_issue(Default::default());
    ui.set_marks(ModelRc::default());
    ui.set_rows(ModelRc::default());
    ui.set_current(0);
    ui.set_added(0);
    ui.set_removed(0);
    ui.set_modified(0);
    ui.set_columns(0);
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Diff>();
    let queue = jobs.clone();
    let weak = app.as_weak();
    ui.on_cancel(move || {
        queue.cancel("diff");
        if let Some(app) = weak.upgrade() {
            app.global::<Diff>().set_busy(false);
        }
    });
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_compare(move |run| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<Diff>();
        if !run {
            jobs.cancel("diff");
            reset(&ui);
            return;
        }
        ui.set_busy(true);
        let original = ui.get_original().to_string();
        let updated = ui.get_updated().to_string();
        let options = Options {
            ignore_case: ui.get_ignore_case(),
            trim: ui.get_trim(),
            normalize: ui.get_normalize(),
        };
        jobs.run(
            "diff",
            move |token| compare::compare(&original, &updated, options, || token.check()),
            |app, result| {
                let ui = app.global::<Diff>();
                ui.set_busy(false);
                match result {
                    Ok(mut data) => {
                        ui.set_issue(Default::default());
                        ui.set_current(0);
                        ui.set_added(data.added);
                        ui.set_removed(data.removed);
                        ui.set_modified(data.modified);
                        ui.set_columns(data.columns as i32);
                        ui.set_marks(model(std::mem::take(&mut data.marks)));
                        ui.set_rows(ModelRc::new(data));
                        ui.set_ready(true);
                    }
                    Err(issue) => {
                        reset(&ui);
                        ui.set_issue(issue.text(app));
                    }
                }
            },
        );
    });
}
