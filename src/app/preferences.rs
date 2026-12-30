use super::geometry;
use super::theme::apply_native_theme;
use super::tray::{close_action_value, persisted_close_to_tray, sync_tray};
use super::window::current_geometry;
use super::{
    LOG_LEVELS, Lifecycle, NOTICE_DURATION, SharedState, State, allow_save_notice, bind_language,
    device_rows, format_uptime, model,
};
use crate::platform::system_info::uptime_seconds;
use crate::services::config::{Config, LogLevel, Theme};
use crate::services::locale::{LanguageCatalog, Locale};
use crate::{AppWindow, Confirmation, ThemeMode};
use std::time::{Duration, Instant};

pub(super) fn save_preferences(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    let tray_active = {
        let runtime = lifecycle.tray.borrow();
        runtime.tray.is_some() && runtime.healthy
    };
    let saved = {
        let mut state = shared.borrow_mut();
        let mut next = state.config.clone();
        next.theme = match app.get_theme() {
            ThemeMode::Light => Theme::Light,
            ThemeMode::Dark => Theme::Dark,
            ThemeMode::System => Theme::System,
        };
        next.pure_black = app.get_pure_black();
        next.window.remember = app.get_remember();
        next.sidebar.collapsed = app.get_collapsed();
        next.sidebar.pinned = app.get_pinned();
        next.tray.enabled = app.get_tray_enabled();
        next.tray.close_to_tray = persisted_close_to_tray(
            state.config.tray.close_to_tray,
            app.get_close_to_tray(),
            next.tray.enabled,
            tray_active,
        );
        if let Some(&(level, _)) = LOG_LEVELS.get(app.get_log_level() as usize) {
            next.log_level = level;
        }
        crate::tools::update_preferences(app, &mut next.tools);
        match state.persist(&next, "preferences") {
            Ok(()) => {
                let theme_changed =
                    (state.config.theme, state.config.pure_black) != (next.theme, next.pure_black);
                let level_changed = state.config.log_level != next.log_level;
                state.logger.set_level(next.log_level);
                state.config = next;
                if level_changed {
                    state.log(
                        LogLevel::Info,
                        "log.level.changed",
                        &[("level", &format!("{:?}", state.config.log_level))],
                    );
                }
                state.log(LogLevel::Debug, "preferences.updated", &[]);
                if theme_changed {
                    apply_native_theme(app);
                }
                true
            }
            Err(_) => {
                let message = state.locale.tr("notice.save_failed");
                app.set_notice(message.into());
                state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                sync_preferences(app, &state);
                false
            }
        }
    };
    if saved {
        sync_tray(app, shared, lifecycle);
    }
}

pub(super) fn save_tool_preferences(app: &AppWindow, shared: &SharedState) {
    persist_tool_preferences(app, &mut shared.borrow_mut());
}

pub(super) fn persist_tool_preferences(app: &AppWindow, state: &mut State) {
    let mut next = state.config.clone();
    crate::tools::update_preferences(app, &mut next.tools);
    if next.tools == state.config.tools {
        state.tool_settings_changed = None;
        state.tool_settings_notice_until = None;
        return;
    }
    if state.persist(&next, "tools").is_ok() {
        state.config = next;
        state.tool_settings_changed = None;
        state.tool_settings_notice_until = None;
    } else {
        let now = Instant::now();
        state.tool_settings_changed = Some(now);
        if allow_save_notice(&mut state.tool_settings_notice_until, now) {
            let message = state.locale.tr("notice.save_failed");
            app.set_notice(message.into());
            state.notice_until = Some(now + NOTICE_DURATION);
        }
    }
}

pub(super) fn sync_preferences(app: &AppWindow, state: &State) {
    let theme = match state.config.theme {
        Theme::System => ThemeMode::System,
        Theme::Light => ThemeMode::Light,
        Theme::Dark => ThemeMode::Dark,
    };
    let theme_changed = app.get_theme() != theme || app.get_pure_black() != state.config.pure_black;
    app.set_theme(theme);
    app.set_pure_black(state.config.pure_black);
    app.set_remember(state.config.window.remember);
    app.set_tray_enabled(state.config.tray.enabled);
    app.set_close_to_tray(close_action_value(
        state.config.tray.enabled,
        state.config.tray.close_to_tray,
    ));
    app.set_collapsed(state.config.sidebar.collapsed);
    app.set_pinned(state.config.sidebar.pinned);
    if let Some(index) = LOG_LEVELS
        .iter()
        .position(|&(level, _)| level == state.config.log_level)
    {
        app.set_log_level(index as i32);
    }
    if theme_changed {
        apply_native_theme(app);
    }
}

pub(super) fn select_language(
    app: &AppWindow,
    shared: &SharedState,
    lifecycle: &Lifecycle,
    index: i32,
) {
    let mut state = shared.borrow_mut();
    let old_index = state.locale.index();
    state.locale.select(index);
    let mut next = state.config.clone();
    next.locale = state.locale.code().to_owned();
    if state.persist(&next, "locale").is_err() {
        state.locale.select(old_index);
        let message = state.locale.tr("notice.save_failed");
        app.set_notice(message.into());
        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
    } else {
        state.config = next;
        state.log(LogLevel::Info, "locale.selected", &[]);
    }
    sync_locale(app, &state);
    sync_share_language(lifecycle, &state.locale);
}

pub(super) fn rescan_locales(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    let mut state = shared.borrow_mut();
    let (locale, mut warnings) = Locale::load(&state.paths, &state.config.locale);
    let missing = !locale.code().eq_ignore_ascii_case(&state.config.locale);
    state.locale = locale;
    if missing {
        let mut next = state.config.clone();
        next.locale = state.locale.code().to_owned();
        if state.persist(&next, "locale_fallback").is_ok() {
            state.config = next;
        } else {
            warnings.push(state.locale.tr("notice.save_failed"));
        }
    }
    sync_locale(app, &state);
    sync_share_language(lifecycle, &state.locale);
    state.log(
        if warnings.is_empty() {
            LogLevel::Info
        } else {
            LogLevel::Warn
        },
        "locale.scan.completed",
        &[("warnings", &warnings.len().to_string())],
    );
    let text = warnings.join("\n");
    let message = if text.is_empty() {
        state.locale.tr("notice.scan_ok")
    } else {
        text
    };
    app.set_notice(message.into());
    state.notice_until = Some(Instant::now() + Duration::from_secs(6));
}

pub(super) fn sync_locale(app: &AppWindow, state: &State) {
    state.logger.set_locale(&state.locale);
    bind_language(app, &state.locale);
    if let Some(snapshot) = state.snapshot.as_ref() {
        app.set_os_name(snapshot.os_display(|key| state.locale.tr(key)).into());
        app.set_rows(model(device_rows(snapshot, &state.locale)));
    }
    app.set_uptime(format_uptime(uptime_seconds(), &state.locale).into());
}

pub(super) fn sync_share_language(lifecycle: &Lifecycle, locale: &Locale) {
    lifecycle
        .share
        .update_language(LanguageCatalog::from_locale(locale));
}

pub(super) fn reset_preferences(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    let mut state = shared.borrow_mut();
    let mut next = Config::default();
    next.tools = state.config.tools.clone();
    let baseline = state.last_geometry.as_ref().unwrap_or(&state.config.window);
    let geometry = current_geometry(app)
        .and_then(|current| geometry::merge(baseline, current))
        .unwrap_or_else(|| baseline.clone());
    next.window.width = geometry.width;
    next.window.height = geometry.height;
    next.window.x = geometry.x;
    next.window.y = geometry.y;
    next.window.maximized = geometry.maximized;
    if state.persist(&next, "reset").is_err() {
        let message = state.locale.tr("notice.save_failed");
        app.set_notice(message.into());
        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
        return;
    }
    state.config = next;
    state.logger.set_level(state.config.log_level);
    state.log(LogLevel::Info, "preferences.reset", &[]);
    state.last_geometry = Some(state.config.window.clone());
    state.geometry_changed = None;
    let (locale, warnings) = Locale::load(&state.paths, &state.config.locale);
    if !warnings.is_empty() {
        state.log(
            LogLevel::Warn,
            "locale.load.warning",
            &[("warnings", &warnings.len().to_string())],
        );
    }
    state.locale = locale;
    sync_preferences(app, &state);
    sync_locale(app, &state);
    lifecycle.hotkeys.reset(app, &state.config.hotkeys);
    sync_share_language(lifecycle, &state.locale);
    app.set_dialog(Confirmation::None);
    drop(state);
    lifecycle.exit_from_hidden.set(false);
    sync_tray(app, shared, lifecycle);
}
