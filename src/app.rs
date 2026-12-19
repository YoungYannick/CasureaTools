mod geometry;
mod navigation;

use crate::platform::system_info::{HardwareSnapshot, collect, uptime_seconds};
use crate::services::config::{Config, ConfigWarning, LogLevel, Theme, Window as WindowConfig};
use crate::services::file_share_store::{self, LoadWarning};
use crate::services::instance::Instance;
use crate::services::jobs::Jobs;
use crate::services::locale::Locale;
use crate::services::log::Logger;
use crate::services::path_service::Paths;
use crate::{AppWindow, ChangeLine, Confirmation, DeviceRow, I18n, ThemeMode};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Handle};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

struct State {
    paths: Paths,
    logger: Logger,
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

impl State {
    fn log(&self, level: LogLevel, event: &'static str, fields: &[(&'static str, &str)]) {
        let _ = self.logger.write(level, event, fields);
    }

    fn persist(&self, next: &Config, section: &'static str) -> std::io::Result<()> {
        let result = next.save(&self.paths);
        match &result {
            Ok(()) => self.log(LogLevel::Debug, "config.saved", &[("section", section)]),
            Err(error) => self.log(
                LogLevel::Error,
                "config.save.failed",
                &[
                    ("section", section),
                    ("error_kind", &format!("{:?}", error.kind())),
                ],
            ),
        }
        result
    }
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
    let logger = Logger::new(paths.clone(), LogLevel::Info);
    if std::env::args().any(|arg| arg == "--self-check") {
        let result = self_check(&paths, &logger);
        let (level, event) = if result.is_ok() {
            (LogLevel::Info, "application.self_check.completed")
        } else {
            (LogLevel::Error, "application.self_check.failed")
        };
        let _ = logger.write(level, event, &[]);
        return result;
    }

    let Some(instance) = Instance::acquire(&paths).inspect_err(|error| {
        let _ = logger.write(
            LogLevel::Error,
            "application.instance.failed",
            &[("error_kind", &format!("{:?}", error.kind()))],
        );
    })?
    else {
        return Ok(());
    };
    let (mut config, config_warning) = Config::load(&paths).inspect_err(|error| {
        let _ = logger.write(
            LogLevel::Error,
            "config.load.failed",
            &[("error_kind", &format!("{:?}", error.kind()))],
        );
    })?;
    logger.set_level(config.log_level);
    let started = Instant::now();
    let _ = logger.write(
        LogLevel::Info,
        "application.started",
        &[
            ("version", env!("CARGO_PKG_VERSION")),
            ("channel", env!("CTS_CHANNEL")),
            ("pid", &std::process::id().to_string()),
        ],
    );
    let _ = logger.write(LogLevel::Debug, "config.loaded", &[]);
    if let Some(warning) = &config_warning {
        let reason = match warning {
            ConfigWarning::Recovered(_) => "config.recovered",
            ConfigWarning::NewerVersion(_) => "config.newer_version",
            ConfigWarning::InvalidFields => "config.invalid_fields",
        };
        let _ = logger.write(LogLevel::Warn, "config.load.warning", &[("reason", reason)]);
    }
    let (locale, locale_warnings) = Locale::load(&paths, &config.locale);
    let _ = logger.write(
        if locale_warnings.is_empty() {
            LogLevel::Debug
        } else {
            LogLevel::Warn
        },
        "locale.loaded",
        &[("warnings", &locale_warnings.len().to_string())],
    );
    let selected = locale.code().to_owned();
    let locale_was_missing = !selected.eq_ignore_ascii_case(&config.locale);
    if locale_was_missing {
        config.locale = selected;
        config.save(&paths).inspect_err(|error| {
            let _ = logger.write(
                LogLevel::Error,
                "config.save.failed",
                &[
                    ("section", "locale_fallback"),
                    ("error_kind", &format!("{:?}", error.kind())),
                ],
            );
        })?;
    }
    let (file_share_settings, file_share_warning) = match file_share_store::load(&paths) {
        Ok(result) => result,
        Err(error) => {
            let _ = logger.write(
                LogLevel::Error,
                "share.settings.load.failed",
                &[("error_kind", &format!("{:?}", error.kind()))],
            );
            (Default::default(), Some(LoadWarning::Unavailable))
        }
    };
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .inspect_err(|error| {
            let _ = logger.write(
                LogLevel::Error,
                "application.runtime.failed",
                &[("error_kind", &format!("{:?}", error.kind()))],
            );
        })?;
    let (sender, receiver) = mpsc::unbounded_channel();
    let state = Rc::new(RefCell::new(State {
        paths,
        logger: logger.clone(),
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

    let app = AppWindow::new().inspect_err(|_| {
        let _ = logger.write(LogLevel::Error, "application.window.failed", &[]);
    })?;
    initialize_window(&app, &state);
    let jobs = Jobs::new(&app, runtime.handle().clone()).with_logger(logger.clone());
    register_callbacks(
        &app,
        &state,
        runtime.handle().clone(),
        sender.clone(),
        jobs.clone(),
    );
    let (tools_session, api_session) =
        install_tool_sessions(&app, &jobs, &file_share_settings, &state);

    let (config_warning_text, file_share_warning_text, locale_warning_text) = {
        let state = state.borrow();
        let file_share = file_share_warning.map(|warning| match warning {
            LoadWarning::Recovered(name) => state
                .locale
                .tr("share.notice_recovered")
                .replace("{name}", &name),
            LoadWarning::Reset(name) => state
                .locale
                .tr("share.notice_reset")
                .replace("{name}", &name),
            LoadWarning::InvalidFields => state.locale.tr("share.notice_invalid"),
            LoadWarning::NewerVersion(schema) => state
                .locale
                .tr("share.notice_newer")
                .replace("{schema}", &schema.to_string()),
            LoadWarning::Unavailable => state.locale.tr("share.notice_unavailable"),
        });
        (
            config_warning.map(|warning| format_config_warning(&state.locale, warning)),
            file_share,
            locale_warnings.join("\n"),
        )
    };
    if let Some(warning) = config_warning_text {
        notify(&app, &state, warning);
    } else if let Some(warning) = file_share_warning_text {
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
                state
                    .borrow()
                    .log(LogLevel::Error, "application.window.failed", &[]);
                error.set(Some(err));
                let _ = slint::quit_event_loop();
                return;
            }
            request_refresh(&app, &state, handle, sender);
        }
    })
    .inspect_err(|_| {
        let _ = logger.write(LogLevel::Error, "application.event_loop.unavailable", &[]);
    })?;
    let _timer = start_timers(&app, &state, receiver);
    let result = slint::run_event_loop();
    jobs.shutdown();
    tools_session.shutdown();
    let api_save = api_session.shutdown();
    runtime.shutdown_timeout(Duration::from_secs(2));
    api_save?;
    result.inspect_err(|_| {
        let _ = logger.write(LogLevel::Error, "application.event_loop.failed", &[]);
    })?;
    if let Some(error) = startup_error.take() {
        return Err(error.into());
    }
    let _ = logger.write(
        LogLevel::Info,
        "application.stopped",
        &[("elapsed_ms", &started.elapsed().as_millis().to_string())],
    );
    Ok(())
}

fn install_tool_sessions(
    app: &AppWindow,
    jobs: &Jobs,
    file_share_settings: &crate::services::config::FileShareSettings,
    state: &SharedState,
) -> (
    crate::tools::ToolsSession,
    crate::tools::network::api::Session,
) {
    let (preferences, paths) = {
        let state = state.borrow();
        (state.config.tools.clone(), state.paths.clone())
    };
    let tools_session = crate::tools::install(app, jobs, &preferences, file_share_settings, &paths);
    let api_session = crate::tools::network::api::install(app, jobs, &paths);
    (tools_session, api_session)
}

fn self_check(paths: &Paths, logger: &Logger) -> Result<(), Box<dyn std::error::Error>> {
    let (config, _) = Config::load(paths)?;
    logger.set_level(config.log_level);
    let (_, issues) = Locale::load(paths, &config.locale);
    if !issues.is_empty() {
        return Err("app.self_check.locale_validation".into());
    }
    if !navigation::valid() || CHANGELOG.is_empty() {
        return Err("app.self_check.resources_missing".into());
    }
    let _app = AppWindow::new()?;
    let _hardware = collect();
    crate::tools::image::self_check(&paths.work)?;
    crate::tools::self_check()?;
    crate::tools::network::api::self_check(&paths.work)?;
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
    crate::about::install(app);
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
    app.global::<crate::Tools>().on_issue({
        let shared = shared.clone();
        move |reason| {
            shared
                .borrow()
                .log(LogLevel::Warn, "tool.issue", &[("reason", reason.as_str())]);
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
                shared
                    .borrow()
                    .log(LogLevel::Warn, "clipboard.copy.failed", &[]);
                if let Some(app) = app.upgrade() {
                    let message = shared.borrow().locale.tr("notice.copy_failed");
                    notify(&app, &shared, format!("{message}: {error}"));
                }
            } else if let Some(app) = app.upgrade() {
                shared
                    .borrow()
                    .log(LogLevel::Debug, "clipboard.copy.completed", &[]);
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
                    shared
                        .borrow()
                        .log(LogLevel::Debug, "clipboard.copy.completed", &[]);
                    if let Some(app) = app.upgrade() {
                        let message = shared.borrow().locale.tr("notice.copied");
                        notify(&app, &shared, message);
                    }
                }
                Err(error) => {
                    shared
                        .borrow()
                        .log(LogLevel::Warn, "clipboard.copy.failed", &[]);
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
            if open::that(path).is_err() {
                shared.borrow().log(LogLevel::Warn, "data.open.failed", &[]);
                if let Some(app) = app.upgrade() {
                    let message = shared.borrow().locale.tr("notice.open_failed");
                    notify(&app, &shared, message);
                }
            } else {
                shared
                    .borrow()
                    .log(LogLevel::Debug, "data.open.completed", &[]);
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
                    state.log(LogLevel::Info, "application.exit.confirmed", &[]);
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
                shared.borrow().log(
                    LogLevel::Debug,
                    "application.exit.confirmation_requested",
                    &[],
                );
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
                    if state.persist(&next, "tools").is_ok() {
                        state.config = next;
                    } else {
                        let message = state.locale.tr("notice.save_failed");
                        app.set_notice(message.into());
                        state.notice_until = Some(Instant::now() + NOTICE_DURATION);
                    }
                }
            }
            if state.instance.take_activation().unwrap_or(false) {
                state.log(LogLevel::Debug, "application.activated", &[]);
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
                        if state.persist(&next, "window").is_ok() {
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
            state.log(
                LogLevel::Warn,
                "hardware.collection.rejected",
                &[("reason", "still_running")],
            );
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
    let logger = shared.borrow().logger.clone();
    let _ = logger.write(
        LogLevel::Debug,
        "hardware.collection.started",
        &[("generation", &generation.to_string())],
    );
    runtime.spawn(async move {
        let started = Instant::now();
        let mut task = tokio::task::spawn_blocking(collect);
        match tokio::time::timeout(Duration::from_secs(45), &mut task).await {
            Ok(result) => {
                let (level, event) = if result.is_ok() {
                    (LogLevel::Info, "hardware.collection.completed")
                } else {
                    (LogLevel::Error, "hardware.collection.failed")
                };
                let _ = logger.write(
                    level,
                    event,
                    &[
                        ("elapsed_ms", &started.elapsed().as_millis().to_string()),
                        ("generation", &generation.to_string()),
                    ],
                );
                let snapshot = result.ok();
                let _ = sender.send(RefreshResult {
                    generation,
                    snapshot,
                    timed_out: false,
                    finished: true,
                });
            }
            Err(_) => {
                let _ = logger.write(
                    LogLevel::Error,
                    "hardware.collection.timeout",
                    &[
                        ("elapsed_ms", &started.elapsed().as_millis().to_string()),
                        ("generation", &generation.to_string()),
                    ],
                );
                let _ = sender.send(RefreshResult {
                    generation,
                    snapshot: None,
                    timed_out: true,
                    finished: false,
                });
                let _ = task.await;
                let _ = logger.write(
                    LogLevel::Debug,
                    "hardware.collection.late_result.discarded",
                    &[("generation", &generation.to_string())],
                );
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
    if state.persist(&next, "tools").is_ok() {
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
}

fn rescan_locales(app: &AppWindow, shared: &SharedState) {
    let mut state = shared.borrow_mut();
    let (locale, warnings) = Locale::load(&state.paths, &state.config.locale);
    let missing = !locale.code().eq_ignore_ascii_case(&state.config.locale);
    state.locale = locale;
    if missing {
        let mut next = state.config.clone();
        next.locale = state.locale.code().to_owned();
        if state.persist(&next, "locale_fallback").is_ok() {
            state.config = next;
        }
    }
    sync_locale(app, &state);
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
        if state.persist(&next, "window").is_ok() {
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
    parse_changelog(CHANGELOG)
}

fn parse_changelog(markdown: &str) -> Vec<ChangeLine> {
    crate::about::parse(markdown)
}

#[cfg(test)]
pub(crate) fn verify_logging_preferences() {
    use crate::services::path_service::fixture;
    use std::fs;

    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Info);
    let state = Rc::new(RefCell::new(State {
        instance: Instance::acquire(&paths).unwrap().unwrap(),
        paths: paths.clone(),
        logger: logger.clone(),
        config: Config::default(),
        locale: Locale::builtins(),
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
    let app = AppWindow::new().unwrap();
    initialize_window(&app, &state);
    app.set_log_level(3);
    save_preferences(&app, &state);
    assert!(logger.enabled(LogLevel::Debug));
    assert_eq!(Config::load(&paths).unwrap().0.log_level, LogLevel::Debug);
    app.set_log_level(1);
    save_preferences(&app, &state);
    assert!(!logger.enabled(LogLevel::Info));
    assert!(logger.enabled(LogLevel::Warn));
    // 保存失败时保留旧级别，并让设置控件退回实际生效值
    fs::remove_file(&paths.config).unwrap();
    fs::create_dir(&paths.config).unwrap();
    app.set_log_level(3);
    save_preferences(&app, &state);
    assert_eq!(app.get_log_level(), 1);
    assert_eq!(state.borrow().config.log_level, LogLevel::Warn);
    assert!(!logger.enabled(LogLevel::Debug));
    fs::remove_dir(&paths.config).unwrap();
    reset_preferences(&app, &state);
    assert_eq!(app.get_log_level(), 2);
    assert!(logger.enabled(LogLevel::Info));
    assert!(!logger.enabled(LogLevel::Debug));
    let log = fs::read_to_string(paths.logs.join(concat!(env!("CARGO_PKG_NAME"), ".log"))).unwrap();
    assert!(log.contains("log.level.changed"));
    assert!(log.contains("config.save.failed"));
    assert!(log.contains("preferences.reset"));
    assert!(!log.contains(paths.root.to_str().unwrap()));
}

#[cfg(test)]
pub(crate) fn verify_tool_installation_callbacks(runtime: &Handle) {
    use crate::services::path_service::fixture;

    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Info);
    let state = Rc::new(RefCell::new(State {
        instance: Instance::acquire(&paths).unwrap().unwrap(),
        paths: paths.clone(),
        logger: logger.clone(),
        config: Config::default(),
        locale: Locale::builtins(),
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
    let app = AppWindow::new().unwrap();
    initialize_window(&app, &state);
    let jobs = Jobs::new(&app, runtime.clone()).with_logger(logger);
    let (sender, _receiver) = mpsc::unbounded_channel();
    register_callbacks(&app, &state, runtime.clone(), sender, jobs.clone());
    let (tools_session, api_session) = install_tool_sessions(
        &app,
        &jobs,
        &crate::services::config::FileShareSettings::default(),
        &state,
    );
    assert!(
        state.borrow().tool_settings_changed.is_some(),
        "时间戳工具安装时应通知设置已变更"
    );
    tools_session.shutdown();
    api_session.shutdown().unwrap();
    jobs.shutdown();
    app.window().hide().unwrap();
}

#[cfg(test)]
mod markdown_tests {
    #[test]
    fn thematic_break_is_not_discarded() {
        assert!(
            pulldown_cmark::Parser::new("---\n")
                .any(|event| matches!(event, pulldown_cmark::Event::Rule))
        );
        assert_eq!(super::parse_changelog("---\n").len(), 1);
    }

    #[test]
    fn embedded_changelog_keeps_every_version_separator() {
        let rules = super::changelog()
            .into_iter()
            .filter(|line| line.kind == crate::ChangeKind::Rule)
            .count();
        let expected = super::CHANGELOG
            .lines()
            .filter(|line| *line == "---")
            .count();
        assert!(expected > 0);
        assert_eq!(rules, expected);
    }
}
