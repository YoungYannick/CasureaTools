use super::preferences::save_tool_preferences;
use super::window::{
    notify, restore_main_window, save_window, window_is_minimized, window_is_visible,
};
use super::{Lifecycle, SharedState, navigation};
use crate::platform::tray::{
    Tray, TrayError, TrayEvent, TrayLabels, TrayStatus, configure_menu_window, tray_guid_text,
};
use crate::services::config::LogLevel;
use crate::services::locale::Locale;
use crate::tools::network::file_share::{ServiceStatus, Snapshot};
use crate::{AppWindow, Confirmation, TrayMenuCategory, TrayMenuPage, TrayMenuWindow};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct TrayRuntime {
    pub(super) tray: Option<Tray>,
    pub(super) labels: Option<TrayLabels>,
    pub(super) status: Option<TrayStatus>,
    pub(super) healthy: bool,
    failure_reported: bool,
    last_check: Option<Instant>,
    pub(super) menu: Option<TrayMenuWindow>,
    menu_state: Rc<RefCell<TrayMenuState>>,
}

#[derive(Default)]
struct TrayMenuState {
    placement: Option<MenuPlacement>,
    restore_focus: bool,
    closed_at: Option<Instant>,
    labels: Option<TrayLabels>,
    status: Option<TrayStatus>,
    focused: Rc<Cell<bool>>,
}

#[derive(Clone, Copy)]
struct MenuPlacement {
    scale: f32,
    main_x: f32,
    main_top: f32,
    submenu_left: bool,
    space_left: f32,
    space_right: f32,
    space_top: f32,
    space_bottom: f32,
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
    lifecycle.hotkeys.shutdown();
    lifecycle.color_picker.shutdown();
    lifecycle.share.shutdown();
    let _ = lifecycle.api.shutdown();
    lifecycle.jobs.shutdown();
    shutdown_tray_runtime(shared, lifecycle);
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

fn apply_tray_menu_data(menu: &TrayMenuWindow, labels: &TrayLabels, status: &TrayStatus) {
    menu.set_window_title(crate::product::NAME.into());
    menu.set_show_label(labels.show.clone().into());
    menu.set_quick_stop_label(status.share_toggle.clone().into());
    menu.set_quick_stop_visible(status.share_running);
    menu.set_quick_stop_enabled(status.share_toggle_enabled);
    menu.set_categories(super::model(
        labels
            .categories
            .iter()
            .map(|category| TrayMenuCategory {
                label: category.label.clone().into(),
                pages: super::model(
                    category
                        .pages
                        .iter()
                        .map(|page| TrayMenuPage {
                            id: page.id.clone().into(),
                            label: page.label.clone().into(),
                            share: page.id == "file_share",
                        })
                        .collect(),
                ),
            })
            .collect(),
    ));
    menu.set_share_status(status.status.clone().into());
    menu.set_share_toggle_label(status.share_toggle.clone().into());
    menu.set_share_toggle_enabled(status.share_toggle_enabled);
    menu.set_share_home_label(labels.open_home.clone().into());
    menu.set_share_home_enabled(status.open_home_enabled);
    menu.set_settings_label(labels.settings.clone().into());
    menu.set_exit_label(labels.exit.clone().into());
}

fn apply_tray_menu_theme(menu: &TrayMenuWindow, app: &AppWindow) {
    menu.set_theme(app.get_theme());
    menu.set_pure_black(app.get_pure_black());
    menu.set_system_dark(app.get_system_dark());
}

fn focus_main_window(app: &AppWindow) {
    app.window()
        .with_winit_window(|window| window.focus_window());
}

fn monitor_for_cursor(app: &AppWindow, x: i32, y: i32) -> Option<(f32, f32, f32, f32, f32)> {
    app.window()
        .with_winit_window(|window| {
            let monitors: Vec<_> = window.available_monitors().collect();
            let primary = window.primary_monitor();
            let monitor = monitors
                .iter()
                .find(|monitor| {
                    let position = monitor.position();
                    let size = monitor.size();
                    let left = position.x as f64;
                    let top = position.y as f64;
                    let right = left + size.width as f64;
                    let bottom = top + size.height as f64;
                    (x as f64) >= left
                        && (x as f64) < right
                        && (y as f64) >= top
                        && (y as f64) < bottom
                })
                .or(primary.as_ref())
                .or_else(|| monitors.first())?;
            let scale = monitor.scale_factor() as f32;
            let position = monitor.position();
            let size = monitor.size();
            Some((
                position.x as f32 / scale,
                position.y as f32 / scale,
                size.width as f32 / scale,
                size.height as f32 / scale,
                scale,
            ))
        })
        .flatten()
}

fn compute_placement(
    app: &AppWindow,
    cursor_x: i32,
    cursor_y: i32,
    main_width: f32,
    main_height: f32,
    sub_width: f32,
) -> MenuPlacement {
    let (monitor_x, monitor_y, monitor_width, monitor_height, scale) =
        monitor_for_cursor(app, cursor_x, cursor_y).unwrap_or_else(|| {
            let scale = app.window().scale_factor().max(0.1);
            let size = app.window().size();
            (
                0.0,
                0.0,
                size.width as f32 / scale,
                size.height as f32 / scale,
                scale,
            )
        });
    placement_for(
        cursor_x,
        cursor_y,
        main_width,
        main_height,
        sub_width,
        monitor_x,
        monitor_y,
        monitor_width,
        monitor_height,
        scale,
    )
}

#[allow(clippy::too_many_arguments)]
fn placement_for(
    cursor_x: i32,
    cursor_y: i32,
    main_width: f32,
    main_height: f32,
    sub_width: f32,
    monitor_x: f32,
    monitor_y: f32,
    monitor_width: f32,
    monitor_height: f32,
    scale: f32,
) -> MenuPlacement {
    let cursor_x = cursor_x as f32 / scale;
    let cursor_y = cursor_y as f32 / scale;
    let margin = 8.0;
    let min_x = monitor_x + margin;
    let max_x = (monitor_x + monitor_width - margin - main_width).max(min_x);
    let main_x = (if cursor_x > monitor_x + monitor_width / 2.0 {
        cursor_x - main_width
    } else {
        cursor_x
    })
    .clamp(min_x, max_x);
    let submenu_left = main_x + main_width + sub_width > monitor_x + monitor_width - margin;
    let min_y = monitor_y + margin;
    let max_y = (monitor_y + monitor_height - margin - main_height).max(min_y);
    let main_top = (cursor_y - main_height).clamp(min_y, max_y);
    let space_left = (main_x - min_x).max(0.0);
    let space_right = (monitor_x + monitor_width - margin - main_x - main_width).max(0.0);
    let space_top = (main_top - min_y).max(0.0);
    let space_bottom = (monitor_y + monitor_height - margin - main_top - main_height).max(0.0);
    MenuPlacement {
        scale,
        main_x,
        main_top,
        submenu_left,
        space_left,
        space_right,
        space_top,
        space_bottom,
    }
}

fn position_menu(menu: &TrayMenuWindow, placement: &MenuPlacement) {
    let width = menu.get_menu_width();
    let height = menu.get_menu_height();
    let x = placement.main_x - menu.get_main_x();
    let y = placement.main_top - menu.get_main_y();
    let px = (x * placement.scale).round() as i32;
    let py = (y * placement.scale).round() as i32;
    menu.window()
        .set_size(slint::LogicalSize::new(width, height));
    menu.window()
        .set_position(slint::PhysicalPosition::new(px, py));
}

fn tray_event_for_action(action: &str) -> Option<TrayEvent> {
    match action {
        "show" => Some(TrayEvent::ShowWindow),
        "toggle-share" => Some(TrayEvent::ToggleShare),
        "open-home" => Some(TrayEvent::OpenShareHome),
        "settings" => Some(TrayEvent::OpenSettings),
        "exit" => Some(TrayEvent::Exit),
        value => value
            .strip_prefix("nav:")
            .map(|id| TrayEvent::Navigate(id.to_owned())),
    }
}

fn create_tray_menu(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
) -> Result<TrayMenuWindow, slint::PlatformError> {
    let menu = TrayMenuWindow::new()?;
    let state = lifecycle.tray.borrow().menu_state.clone();
    {
        let weak_menu = menu.as_weak();
        let state = state.clone();
        menu.on_layout_changed(move || {
            let Some(menu) = weak_menu.upgrade() else {
                return;
            };
            let placement = state.borrow().placement;
            if let Some(placement) = placement {
                position_menu(&menu, &placement);
            }
        });
    }
    {
        let weak_menu = menu.as_weak();
        let weak_app = app.as_weak();
        let state = state.clone();
        menu.on_dismiss(move || {
            if let Some(menu) = weak_menu.upgrade() {
                let _ = menu.window().hide();
            }
            let restore = state.borrow_mut().restore_focus;
            if restore {
                state.borrow_mut().restore_focus = false;
                if let Some(app) = weak_app.upgrade() {
                    focus_main_window(&app);
                }
            }
        });
    }
    {
        let weak_menu = menu.as_weak();
        let weak_app = app.as_weak();
        let shared = shared.clone();
        let lifecycle = lifecycle.clone();
        let state = state.clone();
        menu.on_action(move |action| {
            if let Some(menu) = weak_menu.upgrade() {
                let _ = menu.window().hide();
            }
            let restore = state.borrow_mut().restore_focus;
            if restore {
                state.borrow_mut().restore_focus = false;
                if let Some(app) = weak_app.upgrade() {
                    focus_main_window(&app);
                }
            }
            let action = action.to_string();
            let weak_app = weak_app.clone();
            let shared = shared.clone();
            let lifecycle = lifecycle.clone();
            slint::Timer::single_shot(Duration::from_millis(0), move || {
                let Some(app) = weak_app.upgrade() else {
                    return;
                };
                if shared.borrow().closing {
                    return;
                }
                if let Some(event) = tray_event_for_action(&action) {
                    handle_tray_event(&app, &shared, &lifecycle, event);
                }
            });
        });
    }
    {
        let weak_menu = menu.as_weak();
        let state = state.clone();
        let focused = state.borrow().focused.clone();
        let configured = Cell::new(false);
        menu.window().on_winit_window_event(move |window, event| {
            if !configured.replace(true) {
                configure_menu_window(window);
                window.with_winit_window(|window| window.focus_window());
            }
            match event {
                winit::event::WindowEvent::Focused(true) => focused.set(true),
                winit::event::WindowEvent::Focused(false) if focused.get() => {
                    if let Some(menu) = weak_menu.upgrade()
                        && menu.window().is_visible()
                    {
                        let _ = menu.window().hide();
                        let mut state = state.borrow_mut();
                        state.restore_focus = false;
                        state.closed_at = Some(Instant::now());
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }
    Ok(menu)
}

fn hide_tray_menu(app: &AppWindow, lifecycle: &Lifecycle, restore_focus: bool) {
    let (menu, state) = {
        let runtime = lifecycle.tray.borrow();
        (
            runtime.menu.as_ref().map(|menu| menu.clone_strong()),
            runtime.menu_state.clone(),
        )
    };
    if let Some(menu) = menu {
        let _ = menu.window().hide();
    }
    let restore = {
        let mut state = state.borrow_mut();
        let restore = restore_focus && state.restore_focus;
        state.restore_focus = false;
        restore
    };
    if restore {
        focus_main_window(app);
    }
}

pub(super) fn open_tray_menu(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
    x: i32,
    y: i32,
) {
    {
        let runtime = lifecycle.tray.borrow();
        let visible = runtime
            .menu
            .as_ref()
            .is_some_and(|menu| menu.window().is_visible());
        if visible {
            drop(runtime);
            hide_tray_menu(app, lifecycle, true);
            return;
        }
        let recently_closed = runtime
            .menu_state
            .borrow()
            .closed_at
            .is_some_and(|closed| closed.elapsed() < Duration::from_millis(200));
        if recently_closed {
            runtime.menu_state.borrow_mut().closed_at = None;
            return;
        }
    }
    let (labels, status) = {
        let state = shared.borrow();
        (
            tray_labels(&state.locale),
            tray_status(&state.locale, &lifecycle.share.snapshot()),
        )
    };
    let existing = lifecycle
        .tray
        .borrow()
        .menu
        .as_ref()
        .map(|menu| menu.clone_strong());
    let menu = match existing {
        Some(menu) => menu,
        None => match create_tray_menu(app, shared, lifecycle) {
            Ok(menu) => {
                lifecycle.tray.borrow_mut().menu = Some(menu.clone_strong());
                menu
            }
            Err(error) => {
                shared.borrow().log(
                    LogLevel::Warn,
                    "application.tray.menu.failed",
                    &[("reason", &error.to_string())],
                );
                return;
            }
        },
    };
    let state = lifecycle.tray.borrow().menu_state.clone();
    apply_tray_menu_theme(&menu, app);
    apply_tray_menu_data(&menu, &labels, &status);
    menu.invoke_reset();
    let main_width = menu.get_main_width();
    let main_height = menu.get_menu_height();
    let sub_width = menu.get_sub_width();
    let placement = compute_placement(app, x, y, main_width, main_height, sub_width);
    {
        let mut state = state.borrow_mut();
        state.placement = Some(placement);
        state.restore_focus = window_is_visible(app) && !window_is_minimized(app);
        state.closed_at = None;
        state.labels = Some(labels);
        state.status = Some(status);
        state.focused.set(false);
    }
    menu.set_space_left(placement.space_left);
    menu.set_space_right(placement.space_right);
    menu.set_space_top(placement.space_top);
    menu.set_space_bottom(placement.space_bottom);
    menu.set_submenu_left(placement.submenu_left);
    position_menu(&menu, &placement);
    if let Err(error) = menu.show() {
        shared.borrow().log(
            LogLevel::Warn,
            "application.tray.menu.failed",
            &[("reason", &error.to_string())],
        );
        return;
    }
    menu.invoke_play_open();
    configure_menu_window(menu.window());
    menu.invoke_focus_menu();
    menu.window()
        .with_winit_window(|window| window.focus_window());
    shared
        .borrow()
        .log(LogLevel::Debug, "application.tray.menu.opened", &[]);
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
    let changed = {
        let runtime = lifecycle.tray.borrow();
        runtime.labels.as_ref() != Some(&labels) || runtime.status.as_ref() != Some(&status)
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
            if let Some(menu) = runtime.menu.take() {
                let _ = menu.window().hide();
            }
            runtime.menu_state.borrow_mut().placement = None;
            runtime.menu_state.borrow_mut().restore_focus = false;
            runtime.labels = None;
            runtime.status = None;
            runtime.healthy = false;
            runtime.failure_reported = false;
            runtime.last_check = None;
        } else if runtime.tray.is_some() {
            let Some(mut tray) = runtime.tray.take() else {
                unreachable!()
            };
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
                        runtime.labels = Some(labels.clone());
                        runtime.status = Some(status.clone());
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
                    runtime.labels = Some(labels.clone());
                    runtime.status = Some(status.clone());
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
    let menu = lifecycle
        .tray
        .borrow()
        .menu
        .as_ref()
        .map(|menu| menu.clone_strong());
    if let Some(menu) = menu {
        apply_tray_menu_theme(&menu, app);
        let state = lifecycle.tray.borrow().menu_state.clone();
        let needs_data = {
            let state = state.borrow();
            state.labels.as_ref() != Some(&labels) || state.status.as_ref() != Some(&status)
        };
        if needs_data {
            apply_tray_menu_data(&menu, &labels, &status);
            let mut state = state.borrow_mut();
            state.labels = Some(labels.clone());
            state.status = Some(status.clone());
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

pub(super) fn shutdown_tray_runtime(shared: &SharedState, lifecycle: &Lifecycle) {
    let mut runtime = lifecycle.tray.borrow_mut();
    if let Some(menu) = runtime.menu.take() {
        let _ = menu.window().hide();
    }
    runtime.menu_state.borrow_mut().placement = None;
    runtime.menu_state.borrow_mut().restore_focus = false;
    if let Some(tray) = runtime.tray.take() {
        shutdown_tray(tray, shared);
    }
    runtime.labels = None;
    runtime.status = None;
    runtime.healthy = false;
    runtime.failure_reported = false;
    runtime.last_check = None;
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
        TrayEvent::OpenMenu { x, y } => open_tray_menu(app, shared, lifecycle, x, y),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_keeps_menu_inside_monitor() {
        let right = placement_for(
            1900, 1060, 236.0, 391.0, 220.0, 0.0, 0.0, 1920.0, 1080.0, 1.0,
        );
        assert!(right.submenu_left);
        assert_eq!(right.main_x, 1664.0);
        assert_eq!(right.main_top, 669.0);
        assert_eq!(right.main_top + 391.0, 1060.0);
        assert!(right.main_x >= 8.0);
        assert!(right.main_x + 236.0 <= 1912.0);
        assert_eq!(right.space_left, 1656.0);
        assert_eq!(right.space_right, 12.0);

        let left = placement_for(20, 20, 236.0, 391.0, 220.0, 0.0, 0.0, 1920.0, 1080.0, 1.0);
        assert!(!left.submenu_left);
        assert_eq!(left.main_x, 20.0);
        assert_eq!(left.main_top, 8.0);
        assert_eq!(left.main_top + 391.0, 399.0);
        assert_eq!(left.space_top, 0.0);
        assert_eq!(left.space_bottom, 673.0);

        let middle = placement_for(
            1200, 1000, 236.0, 391.0, 220.0, 0.0, 0.0, 1920.0, 1080.0, 1.0,
        );
        assert!(!middle.submenu_left);
        assert_eq!(middle.main_x, 964.0);
        assert!(middle.main_x + 236.0 + 220.0 <= 1912.0);
        assert_eq!(middle.space_right, 712.0);

        let tray_right = placement_for(
            1535, 958, 236.0, 359.0, 220.0, 0.0, 0.0, 1920.0, 1080.0, 1.0,
        );
        assert!(!tray_right.submenu_left);
        assert_eq!(tray_right.main_x, 1299.0);
        assert_eq!(tray_right.main_top, 599.0);
        assert_eq!(tray_right.space_right, 377.0);
        assert!(tray_right.main_x + 236.0 + 220.0 <= 1912.0);

        let scaled = placement_for(
            2800, 1500, 236.0, 391.0, 220.0, 0.0, 0.0, 1920.0, 1080.0, 1.5,
        );
        assert!(scaled.submenu_left);
        assert!(scaled.main_x >= 8.0);
        assert!(scaled.main_x + 236.0 <= 1912.0);
        assert_eq!(scaled.main_top, 609.0);
        assert_eq!(scaled.main_top + 391.0, 1000.0);
        assert!(scaled.main_top + 391.0 <= 1072.0);
    }

    #[test]
    fn action_mapping_covers_menu_entries() {
        assert_eq!(tray_event_for_action("show"), Some(TrayEvent::ShowWindow));
        assert_eq!(
            tray_event_for_action("toggle-share"),
            Some(TrayEvent::ToggleShare)
        );
        assert_eq!(
            tray_event_for_action("open-home"),
            Some(TrayEvent::OpenShareHome)
        );
        assert_eq!(
            tray_event_for_action("settings"),
            Some(TrayEvent::OpenSettings)
        );
        assert_eq!(tray_event_for_action("exit"), Some(TrayEvent::Exit));
        assert_eq!(
            tray_event_for_action("nav:file_share"),
            Some(TrayEvent::Navigate("file_share".into()))
        );
        assert_eq!(tray_event_for_action("unknown"), None);
    }
}
