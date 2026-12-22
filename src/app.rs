mod geometry;
mod navigation;

use crate::platform::system_info::{HardwareSnapshot, collect, uptime_seconds};
use crate::platform::tray::{Tray, TrayError, TrayEvent, TrayLabels, TrayStatus, tray_guid_text};
use crate::services::config::{Config, ConfigWarning, LogLevel, Theme, Window as WindowConfig};
use crate::services::file_share_store::{self, LoadWarning};
use crate::services::instance::Instance;
use crate::services::jobs::Jobs;
use crate::services::locale::{LanguageCatalog, Locale};
use crate::services::log::Logger;
use crate::services::path_service::Paths;
use crate::tools::network::file_share::{Control as ShareControl, ServiceStatus};
use crate::{AppWindow, Confirmation, DeviceRow, I18n, ThemeMode};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::runtime::{Builder, Handle, Runtime};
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

#[derive(Default)]
struct TrayRuntime {
    tray: Option<Tray>,
    labels: Option<TrayLabels>,
    status: Option<TrayStatus>,
    healthy: bool,
    failure_reported: bool,
    last_check: Option<Instant>,
}

#[derive(Clone)]
struct Lifecycle {
    jobs: Jobs,
    share: ShareControl,
    api: crate::tools::network::api::Session,
    runtime: Rc<RefCell<Option<Runtime>>>,
    tray: Rc<RefCell<TrayRuntime>>,
    exit_from_hidden: Rc<Cell<bool>>,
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
    let handle = runtime.handle().clone();
    let runtime_cell = Rc::new(RefCell::new(Some(runtime)));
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
    let jobs = Jobs::new(&app, handle.clone()).with_logger(logger.clone());
    register_tool_callbacks(&app, &state);
    let (tools_session, api_session) =
        install_tool_sessions(&app, &jobs, &file_share_settings, &state);
    let lifecycle = Lifecycle {
        jobs: jobs.clone(),
        share: tools_session.share_control(),
        api: api_session.clone(),
        runtime: runtime_cell.clone(),
        tray: Rc::new(RefCell::new(TrayRuntime::default())),
        exit_from_hidden: Rc::new(Cell::new(false)),
    };
    register_callbacks(
        &app,
        &state,
        handle.clone(),
        sender.clone(),
        lifecycle.clone(),
    );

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
        let handle = handle.clone();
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
    sync_tray(&app, &state, &lifecycle);
    let _timer = start_timers(&app, &state, receiver);
    let _tray_timer = start_tray_timer(&app, &state, &lifecycle);
    let result = slint::run_event_loop_until_quit();
    if let Some(tray) = lifecycle.tray.borrow_mut().tray.take() {
        shutdown_tray(tray, &state);
    }
    jobs.shutdown();
    tools_session.shutdown();
    let api_save = api_session.shutdown();
    if let Some(runtime) = runtime_cell.borrow_mut().take() {
        runtime.shutdown_timeout(Duration::from_secs(2));
    }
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
    let (preferences, paths, language) = {
        let state = state.borrow();
        (
            state.config.tools.clone(),
            state.paths.clone(),
            LanguageCatalog::from_locale(&state.locale),
        )
    };
    let tools_session = crate::tools::install(
        app,
        jobs,
        &preferences,
        file_share_settings,
        &paths,
        language,
    );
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
    lifecycle: Lifecycle,
) {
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
        let lifecycle = lifecycle.clone();
        move || {
            if let Some(app) = app.upgrade() {
                save_preferences(&app, &shared, &lifecycle);
            }
        }
    });
    app.on_select_language({
        let app = app.as_weak();
        let shared = shared.clone();
        let lifecycle = lifecycle.clone();
        move |index| {
            if let Some(app) = app.upgrade() {
                select_language(&app, &shared, &lifecycle, index);
            }
        }
    });
    app.on_rescan({
        let app = app.as_weak();
        let shared = shared.clone();
        let lifecycle = lifecycle.clone();
        move || {
            if let Some(app) = app.upgrade() {
                rescan_locales(&app, &shared, &lifecycle);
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
        let lifecycle = lifecycle.clone();
        move |action| {
            let Some(app) = app.upgrade() else { return };
            match action {
                Confirmation::Reset => reset_preferences(&app, &shared, &lifecycle),
                Confirmation::Exit => finish_exit(&app, &shared, &lifecycle),
                Confirmation::None => cancel_exit(&app, &shared, &lifecycle),
            }
        }
    });
    app.window().on_close_requested({
        let weak = app.as_weak();
        let shared = shared.clone();
        let lifecycle = lifecycle.clone();
        move || {
            let Some(app) = weak.upgrade() else {
                return slint::CloseRequestResponse::HideWindow;
            };
            if hides_to_tray(&shared, &lifecycle) {
                save_window(&app, &shared);
                shared
                    .borrow()
                    .log(LogLevel::Info, "application.hidden_to_tray", &[]);
                return slint::CloseRequestResponse::HideWindow;
            }
            match request_exit(&app, &shared, &lifecycle) {
                ExitRequest::Confirming => slint::CloseRequestResponse::KeepWindowShown,
                ExitRequest::Quitting | ExitRequest::AlreadyClosing => {
                    slint::CloseRequestResponse::HideWindow
                }
            }
        }
    });
}

fn register_tool_callbacks(app: &AppWindow, shared: &SharedState) {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitRequest {
    Quitting,
    Confirming,
    AlreadyClosing,
}

fn hides_to_tray(shared: &SharedState, lifecycle: &Lifecycle) -> bool {
    let runtime = lifecycle.tray.borrow();
    let active = runtime.tray.is_some() && runtime.healthy;
    let state = shared.borrow();
    hide_policy(
        state.config.tray.enabled,
        state.config.tray.close_to_tray,
        active,
    )
}

fn hide_policy(tray_enabled: bool, close_to_tray: bool, tray_active: bool) -> bool {
    tray_enabled && close_to_tray && tray_active
}

fn close_action_value(tray_enabled: bool, close_to_tray: bool) -> bool {
    tray_enabled && close_to_tray
}

fn persisted_close_to_tray(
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

fn window_is_visible(app: &AppWindow) -> bool {
    app.window()
        .with_winit_window(|window| window.is_visible())
        .flatten()
        .unwrap_or(false)
}

fn restore_main_window(app: &AppWindow, page: Option<&str>) {
    if let Some(page) = page {
        navigation::navigate(app, page);
    }
    let _ = app.show();
    app.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.set_visible(true);
        window.focus_window();
    });
}

fn request_exit(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) -> ExitRequest {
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

fn cancel_exit(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
    app.set_exit_prompt(SharedString::default());
    if lifecycle.exit_from_hidden.replace(false) {
        shared
            .borrow()
            .log(LogLevel::Debug, "application.exit.cancelled", &[]);
        let _ = app.window().hide();
    }
}

fn finish_exit(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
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

fn tray_status(
    locale: &Locale,
    snapshot: &crate::tools::network::file_share::Snapshot,
) -> TrayStatus {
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

fn sync_tray(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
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

fn shutdown_tray(tray: Tray, shared: &SharedState) {
    tray.shutdown();
    shared
        .borrow()
        .log(LogLevel::Info, "application.tray.removed", &[]);
}

fn start_tray_timer(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) -> slint::Timer {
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
                restore_main_window(&app, None);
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

fn save_preferences(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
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

fn select_language(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle, index: i32) {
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

fn rescan_locales(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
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

fn sync_share_language(lifecycle: &Lifecycle, locale: &Locale) {
    lifecycle
        .share
        .update_language(LanguageCatalog::from_locale(locale));
}

fn reset_preferences(app: &AppWindow, shared: &SharedState, lifecycle: &Lifecycle) {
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
    sync_share_language(lifecycle, &state.locale);
    app.set_dialog(Confirmation::None);
    drop(state);
    lifecycle.exit_from_hidden.set(false);
    sync_tray(app, shared, lifecycle);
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
            // 临时补丁：官方修复可用后删除下方的兼容模块并恢复以下原实现
            // window.set_theme(theme);
            // if theme.is_none() {
            //     app.set_system_dark(window.theme() == Some(winit::window::Theme::Dark));
            // }
            winit_theme_workaround::apply(app, window, theme);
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

// 临时补丁：集中绕开 winit 0.30 的 Windows 应用主题判断问题，官方修复后可整模块删除
mod winit_theme_workaround {
    use super::*;

    pub(super) fn apply(
        app: &AppWindow,
        window: &winit::window::Window,
        theme: Option<winit::window::Theme>,
    ) {
        if theme.is_none() {
            #[cfg(windows)]
            {
                install_hook(app, window);
                app.set_system_dark(
                    apps_use_dark_theme()
                        .unwrap_or(window.theme() == Some(winit::window::Theme::Dark)),
                );
            }
            #[cfg(not(windows))]
            app.set_system_dark(window.theme() == Some(winit::window::Theme::Dark));
        }
        window.set_theme(theme);
        window.request_redraw();
    }

    #[cfg(windows)]
    static SYSTEM_THEME_HOOK: std::sync::atomic::AtomicPtr<SystemThemeHook> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

    #[cfg(windows)]
    struct SystemThemeHook {
        previous: isize,
        app: slint::Weak<AppWindow>,
    }

    #[cfg(windows)]
    fn install_hook(app: &AppWindow, window: &winit::window::Window) {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GWLP_WNDPROC, IsWindow, SetWindowLongPtrW},
        };

        if !SYSTEM_THEME_HOOK
            .load(std::sync::atomic::Ordering::Acquire)
            .is_null()
        {
            return;
        }
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        // SAFETY: 句柄来自当前窗口，调用前只读取其窗口状态
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return;
        }
        // SAFETY: 已确认窗口有效，新过程与程序同生命周期，原过程由系统返回并保存
        let previous = unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                system_theme_window_proc as *const () as usize as isize,
            )
        };
        if previous == 0 {
            return;
        }
        // 主程序只有一个主窗口，临时钩子随进程存活，官方修复后随模块一起移除
        let hook = Box::into_raw(Box::new(SystemThemeHook {
            previous,
            app: app.as_weak(),
        }));
        SYSTEM_THEME_HOOK.store(hook, std::sync::atomic::Ordering::Release);
    }

    #[cfg(windows)]
    unsafe extern "system" fn system_theme_window_proc(
        hwnd: windows::Win32::Foundation::HWND,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::{
            CallWindowProcW, DefWindowProcW, WM_SETTINGCHANGE, WNDPROC,
        };

        let pointer = SYSTEM_THEME_HOOK.load(std::sync::atomic::Ordering::Acquire);
        if pointer.is_null() {
            // SAFETY: 回调参数由 Windows 传入，空钩子时直接交给系统默认过程处理
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        // SAFETY: 钩子只注册一次，指向 Box 泄漏且进程存活期间不会被释放
        let hook = unsafe { &*pointer };
        // SAFETY: previous 由 SetWindowLongPtrW 返回，是同一窗口原窗口过程地址
        let previous = unsafe { std::mem::transmute::<isize, WNDPROC>(hook.previous) };
        // SAFETY: previous 为系统返回的有效过程地址，回调参数原样来自窗口消息
        let result = unsafe { CallWindowProcW(previous, hwnd, message, wparam, lparam) };
        if message == WM_SETTINGCHANGE
            && let Some(app) = hook.app.upgrade()
            && app.get_theme() == ThemeMode::System
            && let Some(dark) = apps_use_dark_theme()
            && app.get_system_dark() != dark
        {
            apply_native_theme(&app);
        }
        result
    }

    #[cfg(windows)]
    fn apps_use_dark_theme() -> Option<bool> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::w;

        let mut light = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: 输出缓冲区与字节长度匹配，只接收一个 DWORD 注册表值
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut light as *mut u32).cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(light == 0)
    }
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

#[cfg(test)]
fn test_lifecycle(app: &AppWindow, jobs: Jobs, paths: &Paths) -> Lifecycle {
    Lifecycle {
        jobs: jobs.clone(),
        share: crate::tools::network::file_share::control_for_test(),
        api: crate::tools::network::api::install(app, &jobs, paths),
        runtime: Rc::new(RefCell::new(None)),
        tray: Rc::new(RefCell::new(TrayRuntime::default())),
        exit_from_hidden: Rc::new(Cell::new(false)),
    }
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
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let jobs = Jobs::new(&app, runtime.handle().clone());
    let lifecycle = test_lifecycle(&app, jobs, &paths);
    app.set_log_level(3);
    save_preferences(&app, &state, &lifecycle);
    assert!(logger.enabled(LogLevel::Debug));
    assert_eq!(Config::load(&paths).unwrap().0.log_level, LogLevel::Debug);
    app.set_log_level(1);
    save_preferences(&app, &state, &lifecycle);
    assert!(!logger.enabled(LogLevel::Info));
    assert!(logger.enabled(LogLevel::Warn));
    // 保存失败时保留旧级别，并让设置控件退回实际生效值
    fs::remove_file(&paths.config).unwrap();
    fs::create_dir(&paths.config).unwrap();
    app.set_log_level(3);
    save_preferences(&app, &state, &lifecycle);
    assert_eq!(app.get_log_level(), 1);
    assert_eq!(state.borrow().config.log_level, LogLevel::Warn);
    assert!(!logger.enabled(LogLevel::Debug));
    fs::remove_dir(&paths.config).unwrap();
    reset_preferences(&app, &state, &lifecycle);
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
    register_tool_callbacks(&app, &state);
    let (tools_session, api_session) = install_tool_sessions(
        &app,
        &jobs,
        &crate::services::config::FileShareSettings::default(),
        &state,
    );
    let lifecycle = Lifecycle {
        jobs: jobs.clone(),
        share: tools_session.share_control(),
        api: api_session.clone(),
        runtime: Rc::new(RefCell::new(None)),
        tray: Rc::new(RefCell::new(TrayRuntime::default())),
        exit_from_hidden: Rc::new(Cell::new(false)),
    };
    register_callbacks(&app, &state, runtime.clone(), sender, lifecycle);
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
        let parsed = crate::services::markdown::parser::parse(
            "---\n",
            true,
            true,
            &crate::services::markdown::parser::ViewState::default(),
        )
        .unwrap();
        assert_eq!(
            parsed
                .blocks
                .iter()
                .filter(|block| {
                    block.kind_type() == crate::services::markdown::parser::BlockType::Rule
                })
                .count(),
            1
        );
    }
}

#[cfg(test)]
mod tray_tests {
    use super::*;

    #[test]
    fn close_to_tray_requires_enabled_preference_and_live_icon() {
        assert!(!super::hide_policy(true, false, true));
        assert!(!super::hide_policy(true, true, false));
        assert!(!super::hide_policy(false, true, true));
        assert!(super::hide_policy(true, true, true));
    }

    #[test]
    fn unavailable_tray_does_not_clear_close_preference() {
        assert!(super::close_action_value(true, true));
        assert!(!super::close_action_value(false, true));
        assert!(super::persisted_close_to_tray(true, false, true, false));
        assert!(super::persisted_close_to_tray(true, true, true, true));
        assert!(!super::persisted_close_to_tray(true, false, true, true));
        assert!(!super::persisted_close_to_tray(true, false, false, false));
    }

    #[test]
    fn tray_status_tracks_share_state_without_leaking_addresses() {
        let locale = Locale::builtins();
        let mut snapshot = crate::tools::network::file_share::Snapshot {
            status: ServiceStatus::Stopped,
            home_url: None,
            active_downloads: 0,
            visitors: 0,
        };
        let stopped = super::tray_status(&locale, &snapshot);
        assert!(stopped.share_toggle_enabled);
        assert!(!stopped.share_running);
        assert!(!stopped.open_home_enabled);
        assert_eq!(stopped.share_toggle, locale.tr("tray.start"));
        assert_eq!(stopped.tooltip, crate::product::NAME);

        snapshot.status = ServiceStatus::Running;
        snapshot.home_url = Some("http://192.168.1.20:8080/".into());
        snapshot.visitors = 3;
        let running = super::tray_status(&locale, &snapshot);
        assert!(running.share_toggle_enabled);
        assert!(running.share_running);
        assert!(running.open_home_enabled);
        assert_eq!(running.share_toggle, locale.tr("tray.stop"));
        assert!(running.status.contains('3'));
        assert_eq!(running.tooltip, crate::product::NAME);
        assert!(
            !running
                .tooltip
                .contains(locale.tr("nav.file_share").as_str())
        );
        assert!(!running.tooltip.contains("192.168.1.20"));
        assert!(!running.status.contains("192.168.1.20"));

        snapshot.status = ServiceStatus::Starting;
        let starting = super::tray_status(&locale, &snapshot);
        assert!(!starting.share_toggle_enabled);
        assert!(!starting.share_running);
        assert!(!starting.open_home_enabled);
    }
}
