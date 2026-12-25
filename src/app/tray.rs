use super::preferences::save_tool_preferences;
use super::window::{notify, restore_main_window, save_window, window_is_visible};
use super::{Lifecycle, SharedState, navigation};
use crate::platform::tray::{Tray, TrayError, TrayEvent, TrayLabels, TrayStatus, tray_guid_text};
use crate::services::config::LogLevel;
use crate::services::locale::Locale;
use crate::tools::network::file_share::{ServiceStatus, Snapshot};
use crate::{AppWindow, Confirmation};
use slint::{ComponentHandle, SharedString};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct TrayRuntime {
    pub(super) tray: Option<Tray>,
    pub(super) labels: Option<TrayLabels>,
    pub(super) status: Option<TrayStatus>,
    pub(super) healthy: bool,
    failure_reported: bool,
    last_check: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExitRequest {
    Quitting,
    Confirming,
    AlreadyClosing,
}

pub(super) fn hides_to_tray(shared: &SharedState, lifecycle: &Lifecycle) -> bool {
    let runtime = lifecycle.tray.borrow();
    let active = runtime.tray.is_some() && runtime.healthy;
    let state = shared.borrow();
    hide_policy(
        state.config.tray.enabled,
        state.config.tray.close_to_tray,
        active,
    )
}

pub(super) fn hide_policy(tray_enabled: bool, close_to_tray: bool, tray_active: bool) -> bool {
    tray_enabled && close_to_tray && tray_active
}

pub(super) fn close_action_value(tray_enabled: bool, close_to_tray: bool) -> bool {
    tray_enabled && close_to_tray
}

pub(super) fn persisted_close_to_tray(
    previous: bool,
    shown: bool,
    tray_enabled: bool,
    tray_active: bool,
) -> bool {
    if !tray_enabled {
        false
    } else if tray_active {
        shown
    } else {
        previous
    }
}

pub(super) fn request_exit(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
) -> ExitRequest {
    if shared.borrow().closing {
        return ExitRequest::AlreadyClosing;
    }
    let downloads = lifecycle.share.snapshot().active_downloads;
    let tasks = shared.borrow().busy || lifecycle.jobs.busy();
    if downloads == 0 && !tasks {
        finish_exit(app, shared, lifecycle);
        return ExitRequest::Quitting;
    }
    let was_hidden = !window_is_visible(app);
    restore_main_window(app, None);
    let message = {
        let state = shared.borrow();
        match (downloads > 0, tasks) {
            (true, true) => state
                .locale
                .tr("dialog.exit_both")
                .replace("{count}", &downloads.to_string()),
            (true, false) => state
                .locale
                .tr("dialog.exit_transfers")
                .replace("{count}", &downloads.to_string()),
            (false, true) => state.locale.tr("dialog.exit_tasks"),
            (false, false) => unreachable!(),
        }
    };
    lifecycle.exit_from_hidden.set(was_hidden);
    app.set_exit_prompt(message.into());
    app.set_dialog(Confirmation::Exit);
    shared.borrow().log(
        LogLevel::Debug,
        "application.exit.confirmation_requested",
        &[
            ("downloads", &downloads.to_string()),
            ("tasks", &tasks.to_string()),
        ],
    );
    ExitRequest::Confirming
}

pub(super) fn cancel_exit(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    app.set_exit_prompt(SharedString::default());
    if lifecycle.exit_from_hidden.replace(false) {
        shared
            .borrow()
            .log(LogLevel::Debug, "application.exit.cancelled", &[]);
        let _ = app.window().hide();
    }
}

pub(super) fn finish_exit(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    let started = {
        let mut state = shared.borrow_mut();
        if state.closing {
            false
        } else {
            state.log(LogLevel::Info, "application.exit.confirmed", &[]);
            state.closing = true;
            state.generation = state.generation.wrapping_add(1);
            state.busy = false;
            true
        }
    };
    if !started {
        return;
    }
    lifecycle.exit_from_hidden.set(false);
    app.set_exit_prompt(SharedString::default());
    save_tool_preferences(app, shared);
    save_window(app, shared);
    lifecycle.share.shutdown();
    let _ = lifecycle.api.shutdown();
    lifecycle.jobs.shutdown();
    {
        let mut runtime = lifecycle.tray.borrow_mut();
        if let Some(tray) = runtime.tray.take() {
            shutdown_tray(tray, shared);
        }
        runtime.labels = None;
        runtime.status = None;
        runtime.healthy = false;
        runtime.failure_reported = false;
        runtime.last_check = None;
    }
    if let Some(runtime) = lifecycle.runtime.borrow_mut().take() {
        runtime.shutdown_timeout(Duration::from_secs(2));
    }
    let _ = slint::quit_event_loop();
}

fn tray_labels(locale: &Locale) -> TrayLabels {
    TrayLabels {
        show: locale.tr("tray.show"),
        share: locale.tr("nav.file_share"),
        categories: navigation::tray_categories(locale),
        open_home: locale.tr("tray.open_home"),
        settings: locale.tr("tray.settings"),
        exit: locale.tr("tray.exit"),
    }
}

pub(super) fn tray_status(locale: &Locale, snapshot: &Snapshot) -> TrayStatus {
    let status = match snapshot.status {
        ServiceStatus::Stopped => locale.tr("tray.status_stopped"),
        ServiceStatus::Starting => locale.tr("tray.status_starting"),
        ServiceStatus::Running => locale
            .tr("tray.status_running")
            .replace("{visitors}", &snapshot.visitors.to_string()),
        ServiceStatus::Stopping => locale.tr("tray.status_stopping"),
        ServiceStatus::Failed => locale.tr("tray.status_failed"),
    };
    TrayStatus {
        tooltip: crate::product::NAME.into(),
        status,
        share_toggle: if matches!(
            snapshot.status,
            ServiceStatus::Running | ServiceStatus::Stopping
        ) {
            locale.tr("tray.stop")
        } else {
            locale.tr("tray.start")
        },
        share_toggle_enabled: matches!(
            snapshot.status,
            ServiceStatus::Stopped | ServiceStatus::Running | ServiceStatus::Failed
        ),
        share_running: snapshot.status == ServiceStatus::Running,
        open_home_enabled: snapshot.status == ServiceStatus::Running && snapshot.home_url.is_some(),
    }
}

pub(super) fn sync_tray(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    let (enabled, labels, status) = {
        let state = shared.borrow();
        (
            state.config.tray.enabled,
            tray_labels(&state.locale),
            tray_status(&state.locale, &lifecycle.share.snapshot()),
        )
    };
    let mut removed = false;
    let mut active = false;
    let mut failed: Option<TrayError> = None;
    {
        let mut runtime = lifecycle.tray.borrow_mut();
        if !enabled {
            if let Some(tray) = runtime.tray.take() {
                shutdown_tray(tray, shared);
                removed = true;
            }
            runtime.labels = None;
            runtime.status = None;
            runtime.healthy = false;
            runtime.failure_reported = false;
            runtime.last_check = None;
        } else if runtime.tray.is_some() {
            let Some(mut tray) = runtime.tray.take() else {
                unreachable!()
            };
            let changed = runtime.labels.as_ref() != Some(&labels)
                || runtime.status.as_ref() != Some(&status);
            let check_due = runtime
                .last_check
                .is_none_or(|checked| checked.elapsed() >= Duration::from_secs(2));
            let hidden = !window_is_visible(app);
            if if runtime.healthy {
                changed || (hidden && check_due)
            } else {
                check_due
            } {
                runtime.last_check = Some(Instant::now());
                match tray.update(&labels, &status) {
                    Ok(()) => {
                        runtime.labels = Some(labels);
                        runtime.status = Some(status);
                        runtime.healthy = true;
                        runtime.failure_reported = false;
                    }
                    Err(error) => {
                        runtime.healthy = false;
                        if !runtime.failure_reported {
                            runtime.failure_reported = true;
                            let reason = error.diagnostic().to_owned();
                            shared.borrow().log(
                                LogLevel::Warn,
                                "application.tray.update.failed",
                                &[("reason", &reason)],
                            );
                            failed = Some(error);
                        }
                    }
                }
            }
            runtime.tray = Some(tray);
            active = runtime.healthy;
        } else if runtime
            .last_check
            .is_none_or(|checked| checked.elapsed() >= Duration::from_secs(2))
        {
            runtime.last_check = Some(Instant::now());
            match Tray::create(&labels, &status) {
                Ok(tray) => {
                    runtime.tray = Some(tray);
                    runtime.labels = Some(labels);
                    runtime.status = Some(status);
                    runtime.healthy = true;
                    runtime.failure_reported = false;
                    active = true;
                    shared.borrow().log(
                        LogLevel::Info,
                        "application.tray.created",
                        &[("icon_guid", tray_guid_text())],
                    );
                }
                Err(error) => {
                    runtime.healthy = false;
                    if !runtime.failure_reported {
                        runtime.failure_reported = true;
                        let reason = error.diagnostic().to_owned();
                        shared.borrow().log(
                            LogLevel::Warn,
                            "application.tray.failed",
                            &[("reason", &reason)],
                        );
                        failed = Some(error);
                    }
                }
            }
        }
    }
    let was_active = app.get_tray_active();
    if (removed || failed.is_some()) && was_active && !window_is_visible(app) {
        restore_main_window(app, None);
        shared
            .borrow()
            .log(LogLevel::Debug, "application.window.restored", &[]);
    }
    app.set_tray_active(active);
    {
        let state = shared.borrow();
        app.set_tray_enabled(state.config.tray.enabled);
        app.set_close_to_tray(close_action_value(
            state.config.tray.enabled,
            state.config.tray.close_to_tray,
        ));
    }
    if let Some(error) = failed {
        let message = {
            let state = shared.borrow();
            let reason = error
                .message_key()
                .map(|key| state.locale.tr(key))
                .unwrap_or_else(|| error.diagnostic().to_owned());
            state
                .locale
                .tr("tray.unavailable")
                .replace("{error}", &reason)
        };
        notify(app, shared, message);
    }
}

pub(super) fn shutdown_tray(tray: Tray, shared: &SharedState) {
    tray.shutdown();
    shared
        .borrow()
        .log(LogLevel::Info, "application.tray.removed", &[]);
}

pub(super) fn start_tray_timer(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
) -> slint::Timer {
    let weak = app.as_weak();
    let shared = shared.clone();
    let lifecycle = lifecycle.clone();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(120),
        move || {
            let Some(app) = weak.upgrade() else { return };
            sync_tray(&app, &shared, &lifecycle);
            let events = lifecycle
                .tray
                .borrow()
                .tray
                .as_ref()
                .map(Tray::poll)
                .unwrap_or_default();
            for event in events {
                if shared.borrow().closing {
                    break;
                }
                handle_tray_event(&app, &shared, &lifecycle, event);
            }
        },
    );
    timer
}

fn handle_tray_event(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
    event: TrayEvent,
) {
    shared.borrow().log(
        LogLevel::Debug,
        "application.tray.action",
        &[("action", &format!("{event:?}"))],
    );
    match event {
        TrayEvent::ShowWindow => restore_main_window(app, None),
        TrayEvent::ToggleShare => {
            let snapshot = lifecycle.share.snapshot();
            match snapshot.status {
                ServiceStatus::Stopped | ServiceStatus::Failed => {
                    lifecycle.share.start(app, &lifecycle.jobs);
                }
                ServiceStatus::Running => {
                    if snapshot.active_downloads > 0 {
                        restore_main_window(app, Some("file_share"));
                    }
                    lifecycle.share.stop(app, &lifecycle.jobs);
                }
                ServiceStatus::Starting | ServiceStatus::Stopping => {}
            }
        }
        TrayEvent::OpenShareHome => {
            let _ = lifecycle.share.open_home();
        }
        TrayEvent::Navigate(id) => restore_main_window(app, Some(&id)),
        TrayEvent::OpenSettings => restore_main_window(app, Some("settings")),
        TrayEvent::Exit => {
            let _ = request_exit(app, shared, lifecycle);
        }
    }
    if !shared.borrow().closing {
        sync_tray(app, shared, lifecycle);
    }
}
