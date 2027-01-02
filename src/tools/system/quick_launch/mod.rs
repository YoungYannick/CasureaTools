mod catalog;

use crate::platform::LaunchError;
use crate::services::config::LogLevel;
use crate::tools::{Jobs, model, tr};
use crate::{AppWindow, QuickEntry, QuickGroup, QuickLaunch};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy)]
struct Status {
    entry: &'static catalog::Entry,
    error: LaunchError,
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    present(app);
    let weak = app.as_weak();
    app.global::<QuickLaunch>().on_changed(move || {
        if let Some(app) = weak.upgrade() {
            present(&app);
        }
    });
    let status = Rc::new(RefCell::new(None::<Status>));
    let weak = app.as_weak();
    let shared = status.clone();
    app.global::<QuickLaunch>().on_relabel(move || {
        if let Some(app) = weak.upgrade() {
            present(&app);
            let current = *shared.borrow();
            render_status(&app, current.as_ref());
        }
    });
    let weak = app.as_weak();
    let shared = status;
    let logger = jobs.clone();
    app.global::<QuickLaunch>().on_launch(move |id| {
        let Some(app) = weak.upgrade() else { return };
        let Some(entry) = catalog::find(id.as_str()) else {
            return;
        };
        logger.log(
            LogLevel::Info,
            "system_shortcuts.launch.started",
            &[("entry", entry.id)],
        );
        let status = match launch(entry) {
            Ok(()) => {
                logger.log(
                    LogLevel::Info,
                    "system_shortcuts.launch.completed",
                    &[("entry", entry.id)],
                );
                None
            }
            Err(error) => {
                logger.log(
                    LogLevel::Warn,
                    "system_shortcuts.launch.failed",
                    &[("entry", entry.id), ("reason", error.category())],
                );
                Some(Status { entry, error })
            }
        };
        *shared.borrow_mut() = status;
        render_status(&app, status.as_ref());
    });
}

fn present(app: &AppWindow) {
    let ui = app.global::<QuickLaunch>();
    let terms = catalog::terms(ui.get_query().as_str());
    let mut groups = Vec::new();
    for group in catalog::GROUPS {
        let mut entries = Vec::new();
        for entry in group.entries {
            if catalog::matches(entry, &terms, |key| tr(app, key).to_string()) {
                entries.push(entry_row(app, entry));
            }
        }
        if entries.is_empty() {
            continue;
        }
        groups.push(QuickGroup {
            id: group.id.into(),
            name: tr(app, group.name_key),
            count: entries.len().to_string().into(),
            entries: model(entries),
        });
    }
    ui.set_groups(model(groups));
}

fn entry_row(app: &AppWindow, entry: &'static catalog::Entry) -> QuickEntry {
    let name = tr(app, entry.name_key);
    let mut tip = format!("{name}\n{}", entry.target);
    if !entry.note_key.is_empty() {
        tip.push('\n');
        tip.push_str(&tr(app, entry.note_key));
    }
    QuickEntry {
        id: entry.id.into(),
        name,
        tip: tip.into(),
    }
}

fn render_status(app: &AppWindow, status: Option<&Status>) {
    let ui = app.global::<QuickLaunch>();
    let Some(status) = status else {
        ui.set_status("".into());
        ui.set_failed(false);
        return;
    };
    let name = tr(app, status.entry.name_key);
    let text = match status.error {
        LaunchError::Unsupported => tr(app, "system_shortcuts.unsupported").to_string(),
        error => tr(app, error_key(error)).replace("{name}", name.as_str()),
    };
    ui.set_status(text.into());
    ui.set_failed(true);
}

fn error_key(error: LaunchError) -> &'static str {
    match error {
        LaunchError::Unsupported => "system_shortcuts.unsupported",
        LaunchError::Missing => "system_shortcuts.error_missing",
        LaunchError::Denied => "system_shortcuts.error_denied",
        LaunchError::Failed => "system_shortcuts.error_failed",
    }
}

fn launch(entry: &'static catalog::Entry) -> Result<(), LaunchError> {
    #[cfg(test)]
    {
        TEST_LAUNCH.with(|slot| {
            *slot.borrow_mut() = Some((
                entry.program.to_owned(),
                entry.args.iter().map(|arg| (*arg).to_owned()).collect(),
            ));
        });
        TEST_LAUNCH_RESULT.with(|slot| *slot.borrow())
    }
    #[cfg(not(test))]
    {
        crate::platform::launch_target(entry.program, entry.args)
    }
}

#[cfg(test)]
thread_local! {
    static TEST_LAUNCH: RefCell<Option<(String, Vec<String>)>> = const { RefCell::new(None) };
    static TEST_LAUNCH_RESULT: RefCell<Result<(), LaunchError>> = const { RefCell::new(Ok(())) };
}

#[cfg(test)]
pub(crate) fn set_test_launch_result(result: Result<(), LaunchError>) {
    TEST_LAUNCH_RESULT.with(|slot| *slot.borrow_mut() = result);
}

#[cfg(test)]
pub(crate) fn take_test_launch() -> Option<(String, Vec<String>)> {
    TEST_LAUNCH.with(|slot| slot.borrow_mut().take())
}
