mod convert;

use crate::services::jobs::Jobs;
use crate::tools::{model, tr};
use crate::{AppWindow, Tools, UnitRow, Units};
use convert::{Group, UnitsError, convert};
use slint::ComponentHandle;

pub fn install(app: &AppWindow, _jobs: &Jobs) {
    present(app);
    let weak = app.as_weak();
    app.global::<Units>().on_changed(move || {
        if let Some(app) = weak.upgrade() {
            present(&app);
        }
    });
    let weak = app.as_weak();
    app.global::<Units>().on_clear(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Units>();
            ui.set_value("".into());
            ui.set_unit(0);
            ui.set_root_size("16".into());
            ui.set_parent_size("16".into());
            present(&app);
            app.global::<Tools>().invoke_settings();
        }
    });
    let weak = app.as_weak();
    app.global::<Units>().on_copy(move |text| {
        if let Some(app) = weak.upgrade() {
            app.global::<Tools>().invoke_copy(text);
        }
    });
}

fn present(app: &AppWindow) {
    let ui = app.global::<Units>();
    let group = Group::from_index(ui.get_group()).unwrap_or(Group::Storage);
    let units = group.units();
    ui.set_units(model(units.iter().map(|&unit| unit.into()).collect()));
    match convert(
        group,
        &ui.get_value(),
        ui.get_unit(),
        &ui.get_root_size(),
        &ui.get_parent_size(),
    ) {
        Ok(outcome) => {
            let copy_text = outcome
                .rows
                .iter()
                .map(|row| format!("{} = {} {}", outcome.summary, row.result, row.unit))
                .collect::<Vec<_>>()
                .join("\n");
            ui.set_error("".into());
            ui.set_has_result(true);
            ui.set_summary(outcome.summary.into());
            ui.set_copy_text(copy_text.into());
            ui.set_rows(model(
                outcome
                    .rows
                    .into_iter()
                    .map(|row| UnitRow {
                        unit: row.unit.into(),
                        result: row.result.into(),
                        relation: row.relation.into(),
                    })
                    .collect(),
            ));
        }
        Err(UnitsError::Empty) => {
            ui.set_error("".into());
            ui.set_has_result(false);
            ui.set_summary("".into());
            ui.set_copy_text("".into());
            ui.set_rows(Default::default());
        }
        Err(error) => {
            ui.set_error(tr(app, error.key()));
            ui.set_has_result(false);
            ui.set_summary("".into());
            ui.set_copy_text("".into());
            ui.set_rows(Default::default());
        }
    }
}
