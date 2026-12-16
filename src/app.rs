mod geometry;
mod navigation;

use crate::platform::system_info::{HardwareSnapshot, collect, uptime_seconds};
use crate::services::config::{Config, ConfigWarning, LogLevel, Theme, Window as WindowConfig};
use crate::services::instance::Instance;
use crate::services::jobs::Jobs;
use crate::services::locale::Locale;
use crate::services::path_service::Paths;
use crate::{AppWindow, ChangeKind, ChangeLine, Confirmation, DeviceRow, I18n, ThemeMode};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Handle};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

struct State {
    paths: Paths,
    instance: Instance,
    config: Config,
    locale: Locale,
    snapshot: Option<HardwareSnapshot>,
    generation: u64,
    collector_in_flight: bool,
    busy: bool,
    closing: bool,
    notice_until: Option<Instant>,
    geometry_changed: Option<Instant>,
    tool_settings_changed: Option<Instant>,
    last_geometry: Option<WindowConfig>,
}

struct RefreshResult {
    generation: u64,
    snapshot: Option<HardwareSnapshot>,
    timed_out: bool,
    finished: bool,
}

const LOG_LEVELS: &[(LogLevel, &str)] = &[
    (LogLevel::Error, "log.error"),
    (LogLevel::Warn, "log.warn"),
    (LogLevel::Info, "log.info"),
    (LogLevel::Debug, "log.debug"),
];

const CHANGELOG: &str = include_str!("../assets/about/changelog.md");
const CHANNEL_KEY: &str = concat!("about.", env!("CTS_CHANNEL"));
const NOTICE_DURATION: Duration = Duration::from_secs(5);

type SharedState = Rc<RefCell<State>>;
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let paths = Paths::discover()?;
    if std::env::args().any(|arg| arg == "--self-check") {
        return self_check(&paths);
    }

    let Some(instance) = Instance::acquire(&paths)? else {
        return Ok(());
    };
    let (mut config, config_warning) = Config::load(&paths)?;
    let (locale, locale_warnings) = Locale::load(&paths, &config.locale);
    let selected = locale.code().to_owned();
    let locale_was_missing = !selected.eq_ignore_ascii_case(&config.locale);
    if locale_was_missing {
        config.locale = selected;
        config.save(&paths)?;
    }
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()?;
    let (sender, receiver) = mpsc::unbounded_channel();
    let state = Rc::new(RefCell::new(State {
        paths,
        instance,
        config,
        locale,
        snapshot: None,
        generation: 0,
        collector_in_flight: false,
        busy: false,
        closing: false,
        notice_until: None,
        geometry_changed: None,
        tool_settings_changed: None,
        last_geometry: None,
    }));

    let app = AppWindow::new()?;
    initialize_window(&app, &state);
    let jobs = Jobs::new(&app, runtime.handle().clone());
    register_callbacks(
        &app,
        &state,
        runtime.handle().clone(),
        sender.clone(),
        jobs.clone(),
    );
    let preferences = state.borrow().config.tools.clone();
    crate::tools::install(&app, &jobs, &preferences);

    let (config_warning_text, locale_warning_text) = {
        let state = state.borrow();
        (
            config_warning.map(|warning| format_config_warning(&state.locale, warning)),
            locale_warnings.join("\n"),
        )
    };
    if let Some(warning) = config_warning_text {
        notify(&app, &state, warning);
    } else if !locale_warning_text.is_empty() {
        notify(&app, &state, locale_warning_text);
    } else if locale_was_missing {
        let warning = state.borrow().locale.tr("locale.missing");
        notify(&app, &state, warning);
    }

    let startup_error = Rc::new(Cell::new(None));
    slint::spawn_local({
        let app = app.clone_strong();
        let state = state.clone();
        let handle = runtime.handle().clone();
        let error = startup_error.clone();
        let jobs = jobs.clone();
        async move {
            let saved = state.borrow().config.window.clone();
            if let Err(err) = show_window(&app, &saved, jobs).await {
                error.set(Some(err));
                let _ = slint::quit_event_loop();
                return;
            }
            request_refresh(&app, &state, handle, sender);
        }
    })?;
    let _timer = start_timers(&app, &state, receiver);
    let result = slint::run_event_loop();
    jobs.shutdown();
    runtime.shutdown_timeout(Duration::from_secs(2));
    result?;
    if let Some(error) = startup_error.take() {
        return Err(error.into());
    }
    Ok(())
}

fn self_check(paths: &Paths) -> Result<(), Box<dyn std::error::Error>> {
    let (config, _) = Config::load(paths)?;
    let (_, issues) = Locale::load(paths, &config.locale);
    if !issues.is_empty() {
        return Err("语言包检查失败".into());
    }
    if !navigation::valid() || CHANGELOG.is_empty() {
        return Err("内置界面资源缺失".into());
    }
    let _app = AppWindow::new()?;
    let _hardware = collect();
    crate::tools::image::self_check(&paths.work)?;
    Ok(())
}

pub(crate) fn initialize_resources(app: &AppWindow) {
    app.set_product_name(crate::product::NAME.into());
    app.set_min_window_width(WindowConfig::MIN_WIDTH as i32);
    app.set_min_window_height(WindowConfig::MIN_HEIGHT as i32);
    app.set_default_window_width(WindowConfig::DEFAULT_WIDTH as i32);
    app.set_default_window_height(WindowConfig::DEFAULT_HEIGHT as i32);
    app.set_version(env!("CTS_VERSION").into());
    app.set_build_id(env!("CTS_BUILD").into());
    app.set_changelog(model(changelog()));
    app.set_placeholders(model(DeviceRow::placeholders()));
    navigation::install(app);
}

async fn show_window(
    app: &AppWindow,
    saved: &WindowConfig,
    jobs: Jobs,
) -> Result<(), slint::PlatformError> {
    // Windows 在事件循环启动后创建隐藏窗口，先定位再显示，避免第一帧出现在系统默认位置
    #[cfg(windows)]
    let native = app.window().winit_window().await?;
    install_window_events(app, jobs);
    #[cfg(windows)]
    if saved.remember {
        let primary = native.primary_monitor();
        let monitors = native
            .available_monitors()
            .map(|monitor| {
                let position = monitor.position();
                let size = monitor.size();
                geometry::Monitor {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                    scale: monitor.scale_factor(),
                    primary: primary.as_ref() == Some(&monitor),
                }
            })
            .collect::<Vec<_>>();
        let placement = geometry::restore(saved, &monitors);
        if let Some((x, y)) = placement.position {
            app.window()
                .set_position(slint::PhysicalPosition::new(x, y));
        }
        app.window().set_size(slint::LogicalSize::new(
            placement.width as f32,
            placement.height as f32,
        ));
        if placement.maximized {
            native.set_title(crate::product::NAME);
            crate::platform::show_maximized(&native);
        }
    }
    app.show()
}

fn initialize_window(app: &AppWindow, shared: &SharedState) {
    let state = shared.borrow();
    initialize_resources(app);
    sync_preferences(app, &state);
    app.set_data_path(state.paths.data.display().to_string().into());
    app.set_busy(true);
    app.set_notice(SharedString::default());
    app.global::<I18n>().on_tr({
        let shared = shared.clone();
        move |key| shared.borrow().locale.tr(key.as_str()).into()
    });
    sync_locale(app, &state);
}

fn register_callbacks(
    app: &AppWindow,
    shared: &SharedState,
    runtime: Handle,
    sender: UnboundedSender<RefreshResult>,
    jobs: Jobs,
) {
    app.global::<crate::Tools>().on_notice({
        let weak = app.as_weak();
        let shared = shared.clone();
        move |text| {
            if let Some(app) = weak.upgrade() {
                notify(&app, &shared, text.to_string());
            }
        }
    });
    app.global::<crate::Tools>().on_settings({
        let shared = shared.clone();
        move || {
            shared.borrow_mut().tool_settings_changed = Some(Instant::now());
        }
    });
    app.on_refresh({
        let app = app.as_weak();
        let shared = shared.clone();
        let runtime = runtime.clone();
        let sender = sender.clone();
        move || {
            if let Some(app) = app.upgrade() {
                request_refresh(&app, &shared, runtime.clone(), sender.clone());
            }
        }
    });
    app.on_copy({
        let app = app.as_weak();
        let shared = shared.clone();
        move |text| {
            let result = arboard::Clipboard::new()
                .and_then(|mut clipboard| clipboard.set_text(text.to_string()));
            if let Err(error) = result {
                if let Some(app) = app.upgrade() {
                    let message = shared.borrow().locale.tr("notice.copy_failed");
                    notify(&app, &shared, format!("{message}: {error}"));
                }
            } else if let Some(app) = app.upgrade() {
                let message = shared.borrow().locale.tr("notice.copied");
                notify(&app, &shared, message);
            }
        }
    });
    app.on_copy_all({
        let app = app.as_weak();
        let shared = shared.clone();
        move |details| {
            let text = {
                let state = shared.borrow();
                state
                    .snapshot
                    .as_ref()
                    .map(|snapshot| {
                        let tr = |key: &str| state.locale.tr(key);
                        snapshot
                            .rows(tr)
                            .into_iter()
                            .map(|row| row.copy_text(details, tr))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            };
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    if let Some(app) = app.upgrade() {
                        let message = shared.borrow().locale.tr("notice.copied");
                        notify(&app, &shared, message);
                    }
                }
                Err(error) => {
                    if let Some(app) = app.upgrade() {
                        let message = shared.borrow().locale.tr("notice.copy_failed");
                        notify(&app, &shared, format!("{message}: {error}"));
                    }
                }
            }
        }
    });
    app.on_preferences({
        let app = app.as_weak();
        let shared = shared.clone();
        move || {
            if let Some(app) = app.upgrade() {
                save_preferences(&app, &shared);
            }
        }
    });
    app.on_select_language({
        let app = app.as_weak();
        let shared = shared.clone();
        move |index| {
            if let Some(app) = app.upgrade() {
                select_language(&app, &shared, index);
            }
        }
    });
    app.on_rescan({
        let app = app.as_weak();
        let shared = shared.clone();
        move || {
            if let Some(app) = app.upgrade() {
                rescan_locales(&app, &shared);
            }
        }
    });
    app.on_open_data({
        let app = app.as_weak();
        let shared = shared.clone();
        move || {
            let path = shared.borrow().paths.data.clone();
            if open::that(path).is_err()
                && let Some(app) = app.upgrade()
            {
                let message = shared.borrow().locale.tr("notice.open_failed");
                notify(&app, &shared, message);
            }
        }
    });
    app.on_confirm({
        let app = app.as_weak();
        let shared = shared.clone();
        move |action| {
            let Some(app) = app.upgrade() else { return };
            match action {
                Confirmation::Reset => reset_preferences(&app, &shared),
                Confirmation::Exit => {
                    let mut state = shared.borrow_mut();
                    state.closing = true;
                    state.generation = state.generation.wrapping_add(1);
                    state.busy = false;
                    drop(state);
                    save_tool_preferences(&app, &shared);
                    save_window(&app, &shared);
                    let _ = slint::quit_event_loop();
                }
                Confirmation::None => {}
            }
        }
    });
    app.window().on_close_requested({
        let weak = app.as_weak();
        let shared = shared.clone();
        move || {
            let Some(app) = weak.upgrade() else {
                return slint::CloseRequestResponse::HideWindow;
            };
            if shared.borrow().busy || jobs.busy() {
                app.set_dialog(Confirmation::Exit);
                slint::CloseRequestResponse::KeepWindowShown
            } else {
                save_tool_preferences(&app, &shared);
                save_window(&app, &shared);
                {
                    let mut state = shared.borrow_mut();
                    state.closing = true;
                    state.generation = state.generation.wrapping_add(1);
                    state.busy = false;
                }
                let _ = slint::quit_event_loop();
                slint::CloseRequestResponse::HideWindow
            }
        }
    });
}

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(slint::VecModel::from(rows))
}

fn languages(locale: &Locale) -> ModelRc<SharedString> {
    model(locale.names().into_iter().map(SharedString::from).collect())
}

fn start_timers(
    app: &AppWindow,
    shared: &SharedState,
    mut rx: UnboundedReceiver<RefreshResult>,
) -> slint::Timer {
    let weak = app.as_weak();
    let shared = shared.clone();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            let Some(app) = weak.upgrade() else { return };
            while let Ok(result) = rx.try_recv() {
                let mut state = shared.borrow_mut();
                if result.finished {
                    state.collector_in_flight = false;
                }
                if result.generation != state.generation || state.closing {
                    continue;
                }
                if result.timed_out {
                    // 超时后只接收任务结束信号，丢弃迟到的采集结果
                    state.generation = state.generation.wrapping_add(1);
                    let message = state.locale.tr("notice.timeout");
                    app.set_notice(message.into());
                    state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                    state.busy = false;
                    app.set_busy(false);
                } else if result.finished {
                    state.busy = false;
                    if let Some(snapshot) = result.snapshot {
                        app.set_machine(snapshot.model.clone().into());
                        app.set_os_name(snapshot.os.clone().into());
                        app.set_rows(model(device_rows(&snapshot, &state.locale)));
                        if state.snapshot.replace(snapshot).is_some() {
                            app.set_notice(state.locale.tr("notice.refreshed").into());
                            state.notice_until = Some(Instant::now() + Duration::from_secs(2));
                        }
                        let _ = crate::services::log::write(
                            &state.paths,
                            state.config.log_level,
                            LogLevel::Info,
                            "hardware.collection.completed",
                        );
                    } else {
                        let message = state.locale.tr("notice.collect_failed");
                        app.set_notice(message.into());
                        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                    }
                    app.set_busy(state.busy);
                }
            }
            let mut state = shared.borrow_mut();
            app.set_uptime(format_uptime(uptime_seconds(), &state.locale).into());
            if state
                .notice_until
                .is_some_and(|until| Instant::now() >= until)
            {
                state.notice_until = None;
                app.set_notice(SharedString::default());
            }
            if state
                .tool_settings_changed
                .is_some_and(|changed| changed.elapsed() >= Duration::from_millis(450))
            {
                state.tool_settings_changed = None;
                let mut next = state.config.clone();
                crate::tools::update_preferences(&app, &mut next.tools);
                if next.tools != state.config.tools {
                    if next.save(&state.paths).is_ok() {
                        state.config = next;
                    } else {
                        let message = state.locale.tr("notice.save_failed");
                        app.set_notice(message.into());
                        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                    }
                }
            }
            if state.instance.take_activation().unwrap_or(false) {
                app.show().ok();
                app.window().with_winit_window(|window| {
                    window.set_minimized(false);
                    window.focus_window();
                });
            }
            if state.config.window.remember {
                if let Some(current) = current_geometry(&app) {
                    let baseline = state.last_geometry.as_ref().unwrap_or(&state.config.window);
                    if let Some(candidate) = geometry::merge(baseline, current)
                        && state
                            .last_geometry
                            .as_ref()
                            .is_none_or(|last| geometry::differs(last, &candidate))
                    {
                        state.last_geometry = Some(candidate);
                        state.geometry_changed = Some(Instant::now());
                    }
                }
                if state
                    .geometry_changed
                    .is_some_and(|changed| changed.elapsed() >= Duration::from_millis(900))
                    && let Some(candidate) = state.last_geometry.as_ref()
                {
                    if !geometry::differs(&state.config.window, candidate) {
                        state.geometry_changed = None;
                    } else {
                        let mut next = state.config.clone();
                        next.window = candidate.clone();
                        if next.save(&state.paths).is_ok() {
                            state.config = next;
                            state.geometry_changed = None;
                        } else {
                            let message = state.locale.tr("notice.save_failed");
                            app.set_notice(message.into());
                            state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                        }
                    }
                }
            }
        },
    );
    timer
}

fn request_refresh(
    app: &AppWindow,
    shared: &SharedState,
    runtime: Handle,
    sender: UnboundedSender<RefreshResult>,
) {
    let generation = {
        let mut state = shared.borrow_mut();
        if state.busy || state.closing {
            return;
        }
        if state.collector_in_flight {
            let message = state.locale.tr("notice.collect_still_running");
            drop(state);
            notify(app, shared, message);
            return;
        }
        state.generation = state.generation.wrapping_add(1);
        state.collector_in_flight = true;
        state.busy = true;
        state.generation
    };
    app.set_busy(true);
    runtime.spawn(async move {
        let mut task = tokio::task::spawn_blocking(collect);
        match tokio::time::timeout(Duration::from_secs(45), &mut task).await {
            Ok(result) => {
                let snapshot = result.ok();
                let _ = sender.send(RefreshResult {
                    generation,
                    snapshot,
                    timed_out: false,
                    finished: true,
                });
            }
            Err(_) => {
                let _ = sender.send(RefreshResult {
                    generation,
                    snapshot: None,
                    timed_out: true,
                    finished: false,
                });
                let _ = task.await;
                let _ = sender.send(RefreshResult {
                    generation,
                    snapshot: None,
                    timed_out: false,
                    finished: true,
                });
            }
        }
    });
}

fn device_rows(snapshot: &HardwareSnapshot, locale: &Locale) -> Vec<DeviceRow> {
    snapshot
        .rows(|key| locale.tr(key))
        .into_iter()
        .map(DeviceRow::from)
        .collect()
}

fn save_preferences(app: &AppWindow, shared: &SharedState) {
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
    if let Some(&(level, _)) = LOG_LEVELS.get(app.get_log_level() as usize) {
        next.log_level = level;
    }
    crate::tools::update_preferences(app, &mut next.tools);
    match next.save(&state.paths) {
        Ok(()) => {
            let theme_changed =
                (state.config.theme, state.config.pure_black) != (next.theme, next.pure_black);
            state.config = next;
            if theme_changed {
                apply_native_theme(app);
            }
        }
        Err(_) => {
            let message = state.locale.tr("notice.save_failed");
            app.set_notice(message.into());
            state.notice_until = Some(Instant::now() + NOTICE_DURATION);
            sync_preferences(app, &state);
        }
    }
}

fn save_tool_preferences(app: &AppWindow, shared: &SharedState) {
    let mut state = shared.borrow_mut();
    state.tool_settings_changed = None;
    let mut next = state.config.clone();
    crate::tools::update_preferences(app, &mut next.tools);
    if next.tools == state.config.tools {
        return;
    }
    if next.save(&state.paths).is_ok() {
        state.config = next;
    } else {
        let message = state.locale.tr("notice.save_failed");
        app.set_notice(message.into());
        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
    }
}

fn sync_preferences(app: &AppWindow, state: &State) {
    let theme = match state.config.theme {
        Theme::System => ThemeMode::System,
        Theme::Light => ThemeMode::Light,
        Theme::Dark => ThemeMode::Dark,
    };
    let theme_changed = app.get_theme() != theme || app.get_pure_black() != state.config.pure_black;
    app.set_theme(theme);
    app.set_pure_black(state.config.pure_black);
    app.set_remember(state.config.window.remember);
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

fn select_language(app: &AppWindow, shared: &SharedState, index: i32) {
    let mut state = shared.borrow_mut();
    let old_index = state.locale.index();
    state.locale.select(index);
    let mut next = state.config.clone();
    next.locale = state.locale.code().to_owned();
    if next.save(&state.paths).is_err() {
        state.locale.select(old_index);
        let message = state.locale.tr("notice.save_failed");
        app.set_notice(message.into());
        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
    } else {
        state.config = next;
    }
    sync_locale(app, &state);
}

fn rescan_locales(app: &AppWindow, shared: &SharedState) {
    let mut state = shared.borrow_mut();
    let (locale, warnings) = Locale::load(&state.paths, &state.config.locale);
    let missing = !locale.code().eq_ignore_ascii_case(&state.config.locale);
    state.locale = locale;
    if missing {
        let mut next = state.config.clone();
        next.locale = state.locale.code().to_owned();
        if next.save(&state.paths).is_ok() {
            state.config = next;
        }
    }
    sync_locale(app, &state);
    let text = warnings.join("\n");
    let message = if text.is_empty() {
        state.locale.tr("notice.scan_ok")
    } else {
        text
    };
    app.set_notice(message.into());
    state.notice_until = Some(Instant::now() + Duration::from_secs(6));
}

pub(crate) fn bind_language(app: &AppWindow, locale: &Locale) {
    app.set_log_levels(model(
        LOG_LEVELS
            .iter()
            .map(|&(_, key)| locale.tr(key).into())
            .collect(),
    ));
    app.set_languages(languages(locale));
    app.set_language(locale.index());
    app.set_channel(locale.tr(CHANNEL_KEY).into());
    app.global::<I18n>()
        .set_revision(app.global::<I18n>().get_revision().wrapping_add(1));
    navigation::sync_search(app, locale);
}

fn sync_locale(app: &AppWindow, state: &State) {
    bind_language(app, &state.locale);
    if let Some(snapshot) = state.snapshot.as_ref() {
        app.set_rows(model(device_rows(snapshot, &state.locale)));
    }
    app.set_uptime(format_uptime(uptime_seconds(), &state.locale).into());
}

fn reset_preferences(app: &AppWindow, shared: &SharedState) {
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
    if next.save(&state.paths).is_err() {
        let message = state.locale.tr("notice.save_failed");
        app.set_notice(message.into());
        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
        return;
    }
    state.config = next;
    state.last_geometry = Some(state.config.window.clone());
    state.geometry_changed = None;
    let (locale, _) = Locale::load(&state.paths, &state.config.locale);
    state.locale = locale;
    sync_preferences(app, &state);
    sync_locale(app, &state);
    app.set_dialog(Confirmation::None);
}

fn install_window_events(app: &AppWindow, jobs: Jobs) {
    // 部分后端要在事件循环启动后才创建窗口，首次收到事件时补上标题栏主题
    let mut initialized = apply_native_theme(app);
    app.window().on_winit_window_event({
        let weak = app.as_weak();
        let mut drop_batch = crate::tools::Drops::default();
        move |_window, event| {
            if let Some(app) = weak.upgrade() {
                drop_batch.handle(&app, &jobs, event);
            }
            if (!initialized || matches!(event, winit::event::WindowEvent::ThemeChanged(_)))
                && let Some(app) = weak.upgrade()
            {
                // 系统更改主题时，Windows 可能重置手动指定的窗口配色
                initialized = apply_native_theme(&app);
            }
            EventResult::Propagate
        }
    });
}

fn apply_native_theme(app: &AppWindow) -> bool {
    let theme = match app.get_theme() {
        ThemeMode::Light => Some(winit::window::Theme::Light),
        ThemeMode::Dark => Some(winit::window::Theme::Dark),
        ThemeMode::System => None,
    };
    app.window()
        .with_winit_window(|window| {
            window.set_theme(theme);
            if theme.is_none() {
                app.set_system_dark(window.theme() == Some(winit::window::Theme::Dark));
            }
            #[cfg(windows)]
            {
                use winit::platform::windows::{Color, WindowExtWindows};

                // Windows 11 的系统强调色可能覆盖标题栏，直接沿用工作区的灰阶
                let palette = app.global::<crate::Theme>();
                let rgb = |c: slint::Color| Color::from_rgb(c.red(), c.green(), c.blue());
                window.set_title_background_color(Some(rgb(palette.get_canvas())));
                window.set_title_text_color(rgb(palette.get_ink()));
            }
        })
        .is_some()
}

fn current_geometry(app: &AppWindow) -> Option<geometry::Current> {
    let window = app.window();
    let scale = window.scale_factor().max(0.1);
    let size = slint::LogicalSize::from_physical(window.size(), scale);
    window
        .with_winit_window(|native| {
            let position = native.outer_position().ok()?;
            Some(geometry::Current {
                width: size.width.round() as u32,
                height: size.height.round() as u32,
                x: position.x,
                y: position.y,
                maximized: native.is_maximized(),
                minimized: native.is_minimized().unwrap_or(false),
            })
        })
        .flatten()
}

fn save_window(app: &AppWindow, shared: &SharedState) {
    let mut state = shared.borrow_mut();
    if !state.config.window.remember {
        return;
    }
    let baseline = state.last_geometry.as_ref().unwrap_or(&state.config.window);
    let Some(candidate) =
        current_geometry(app).and_then(|current| geometry::merge(baseline, current))
    else {
        return;
    };
    if geometry::differs(&state.config.window, &candidate) {
        let mut next = state.config.clone();
        next.window = candidate;
        if next.save(&state.paths).is_ok() {
            state.config = next;
        }
    }
}

fn notify(app: &AppWindow, shared: &SharedState, message: String) {
    app.set_notice(message.into());
    shared.borrow_mut().notice_until = Some(Instant::now() + NOTICE_DURATION);
}

fn format_config_warning(locale: &Locale, warning: ConfigWarning) -> String {
    match warning {
        ConfigWarning::Recovered(path) => locale
            .tr("config.recovered")
            .replace("{path}", &path.display().to_string()),
        ConfigWarning::NewerVersion(version) => locale
            .tr("config.newer")
            .replace("{version}", &version.to_string()),
        ConfigWarning::InvalidFields => locale.tr("config.invalid"),
    }
}

fn format_uptime(seconds: u64, locale: &Locale) -> String {
    let days = seconds / 86_400;
    let hours = seconds / 3_600 % 24;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    if days > 0 {
        format!(
            "{days} {}  {hours:02}:{minutes:02}:{seconds:02}",
            locale.tr("home.days")
        )
    } else {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    }
}

fn changelog() -> Vec<ChangeLine> {
    let mut lines = Vec::new();
    let mut kind = ChangeKind::Body;
    let mut text = String::new();
    let mut push = |kind: ChangeKind, text: &mut String| {
        let value = text.trim();
        if !value.is_empty() {
            lines.push(ChangeLine {
                kind,
                text: value.to_owned().into(),
            });
        }
        text.clear();
    };
    for event in Parser::new(CHANGELOG) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                kind = if level == HeadingLevel::H1 {
                    ChangeKind::Version
                } else {
                    ChangeKind::Heading
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                push(kind, &mut text);
                kind = ChangeKind::Body;
            }
            Event::Start(Tag::Item) => kind = ChangeKind::Bullet,
            Event::End(TagEnd::Item) => {
                push(kind, &mut text);
                kind = ChangeKind::Body;
            }
            Event::End(TagEnd::Paragraph) => push(kind, &mut text),
            Event::Text(value) | Event::Code(value) => text.push_str(&value),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            _ => {}
        }
    }
    push(kind, &mut text);
    lines
}
