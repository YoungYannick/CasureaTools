mod rows;

use super::Jobs;
use crate::{
    AppWindow, Connections, Tools,
    platform::{self, LocalPort, ProcessIssue, TerminateError},
    services::config::LogLevel,
    tools::{Issue, tr},
};
use rows::{Labels, View};
use slint::{ComponentHandle, Model, ModelRc};
use std::{cell::RefCell, rc::Rc};

const TASK: &str = "connections";

fn refusal(port: &LocalPort) -> Option<&'static str> {
    if port.can_terminate() {
        return None;
    }
    Some(match port.issue {
        _ if port.pid == std::process::id() => "connections.self",
        _ if port.pid <= 4 => "connections.protected",
        Some(ProcessIssue::Critical) => "connections.protected",
        Some(ProcessIssue::Denied) => "port.denied",
        Some(ProcessIssue::Exited) => "connections.exited",
        _ => "connections.unverified",
    })
}

fn view(app: &AppWindow) -> Option<View> {
    app.global::<Connections>()
        .get_rows()
        .as_any()
        .downcast_ref::<View>()
        .cloned()
}

fn bind_refresh(
    app: &AppWindow,
    jobs: &Jobs,
    read: impl Fn() -> Result<(Vec<LocalPort>, bool), ()> + Copy + Send + 'static,
) {
    let weak = app.as_weak();
    let jobs = jobs.clone();
    app.global::<Connections>().on_refresh(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Connections>();
        if app.get_page().id != TASK || ui.get_busy() || ui.get_closing() {
            return;
        }
        ui.set_active(true);
        ui.set_busy(true);
        let logger = jobs.clone();
        jobs.run(
            TASK,
            move |token| {
                let (ports, partial) = read().map_err(|_| {
                    Issue::new(if cfg!(windows) {
                        "connections.read"
                    } else {
                        "connections.unsupported"
                    })
                })?;
                token.check()?;
                Ok((ports, partial))
            },
            move |app, result| {
                let ui = app.global::<Connections>();
                ui.set_busy(false);
                match result {
                    Ok((ports, partial)) => {
                        ui.set_message(if partial { "connections.partial" } else { "" }.into());
                        let labels = Labels::new(app);
                        ui.set_rows(ModelRc::new(View::new(ports, &labels)));
                    }
                    Err(err) => {
                        if ui.get_message().as_str() != err.key() {
                            logger.log(
                                LogLevel::Warn,
                                "connections.snapshot.failed",
                                &[("reason", err.key())],
                            );
                        }
                        ui.set_rows(Default::default());
                        ui.set_message(err.key().into());
                    }
                }
            },
        );
    });
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    install_with(app, jobs, platform::connections, platform::terminate_owner);
}

pub(crate) fn install_with(
    app: &AppWindow,
    jobs: &Jobs,
    read: impl Fn() -> Result<(Vec<LocalPort>, bool), ()> + Copy + Send + 'static,
    terminate: impl Fn(&LocalPort) -> Result<(), TerminateError> + Copy + Send + 'static,
) {
    bind_refresh(app, jobs, read);
    let ui = app.global::<Connections>();
    let weak = app.as_weak();
    ui.on_relabel(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Connections>();
        let Some(current) = view(&app) else { return };
        let labels = Labels::new(&app);
        ui.set_rows(ModelRc::new(current.relabel(&labels)));
    });

    // 右键时固定进程身份，菜单和确认框存续期间允许快照继续更新
    let pending = Rc::new(RefCell::new(None));
    let weak = app.as_weak();
    let pool = jobs.clone();
    let target = pending.clone();
    ui.on_clear(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Connections>();
        if ui.get_closing() {
            return;
        }
        pool.cancel(TASK);
        target.take();
        ui.set_active(false);
        ui.set_busy(false);
        ui.set_message(Default::default());
        ui.set_rows(Default::default());
    });
    let target = pending.clone();
    let weak = app.as_weak();
    ui.on_pick(move |id| {
        let owner = weak
            .upgrade()
            .and_then(|app| view(&app))
            .and_then(|rows| rows.owner(id).cloned());
        let reason = match &owner {
            Some(port) => refusal(port),
            None => Some("connections.changed"),
        };
        target.replace(owner.filter(LocalPort::can_terminate));
        reason.unwrap_or_default().into()
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let target = pending.clone();
    ui.on_confirm(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<Connections>();
        let Some(owner) = target.take() else { return };
        if app.get_page().id != TASK || ui.get_closing() {
            return;
        }
        pool.cancel(TASK);
        ui.set_busy(false);
        ui.set_closing(true);
        pool.run(
            "connections.terminate",
            move |_| {
                terminate(&owner).map_err(|err| {
                    Issue::new(match err {
                        TerminateError::Changed => "connections.changed",
                        TerminateError::Denied => "port.denied",
                        TerminateError::Failed => "port.failed",
                    })
                })
            },
            |app, result| {
                let ui = app.global::<Connections>();
                ui.set_closing(false);
                match result {
                    Ok(()) => app.global::<Tools>().invoke_notice(tr(app, "port.closed")),
                    Err(issue) => issue.show(app),
                }
                if app.get_page().id == TASK && ui.get_active() {
                    ui.invoke_refresh();
                }
            },
        );
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    ui.on_leave(move || {
        pending.take();
        pool.cancel(TASK);
        if let Some(app) = weak.upgrade() {
            app.global::<Connections>().set_busy(false);
        }
    });
}
