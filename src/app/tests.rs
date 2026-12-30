use super::tray::{close_action_value, hide_policy, persisted_close_to_tray, tray_status};
use super::*;

fn test_lifecycle(app: &AppWindow, jobs: Jobs, paths: &Paths) -> Lifecycle {
    Lifecycle {
        jobs: jobs.clone(),
        share: crate::tools::network::file_share::control_for_test(),
        api: crate::tools::network::api::install(app, &jobs, paths),
        color_picker: crate::tools::image::color_picker::Session::idle(),
        hotkeys: super::hotkeys::HotkeyRuntime::disabled(),
        runtime: Rc::new(RefCell::new(None)),
        tray: Rc::new(RefCell::new(TrayRuntime::default())),
        exit_from_hidden: Rc::new(Cell::new(false)),
    }
}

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
        geometry_notice_until: None,
        tool_settings_changed: None,
        tool_settings_notice_until: None,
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
    // 自动保存失败后保留待保存状态，恢复可写时由定时器重试，连续失败不覆盖其他提示
    let case_insensitive = !state.borrow().config.tools.regex.case_insensitive;
    app.global::<crate::Regex>()
        .set_case_insensitive(case_insensitive);
    preferences::save_tool_preferences(&app, &state);
    assert!(state.borrow().tool_settings_changed.is_some());
    assert_ne!(
        state.borrow().config.tools.regex.case_insensitive,
        case_insensitive
    );
    app.set_notice("keep current notice".into());
    preferences::save_tool_preferences(&app, &state);
    assert_eq!(app.get_notice(), "keep current notice");
    state.borrow_mut().config.locale = "qaa-x-missing".into();
    rescan_locales(&app, &state, &lifecycle);
    assert_eq!(
        state.borrow().locale.code(),
        crate::services::locale::default_locale()
    );
    assert_eq!(state.borrow().config.locale, "qaa-x-missing");
    assert!(
        app.get_notice()
            .contains(&state.borrow().locale.tr("notice.save_failed"))
    );
    fs::remove_dir(&paths.config).unwrap();
    state.borrow_mut().tool_settings_changed = Some(Instant::now() - Duration::from_secs(1));
    let (_sender, receiver) = mpsc::unbounded_channel();
    let timer = start_timers(&app, &state, receiver);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
    slint::platform::update_timers_and_animations();
    assert!(state.borrow().tool_settings_changed.is_none());
    assert!(state.borrow().tool_settings_notice_until.is_none());
    assert_eq!(
        Config::load(&paths).unwrap().0.tools.regex.case_insensitive,
        case_insensitive
    );
    drop(timer);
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

pub(crate) fn verify_tray_menu_open() {
    use crate::services::path_service::fixture;

    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Debug);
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
        geometry_notice_until: None,
        tool_settings_changed: None,
        tool_settings_notice_until: None,
        last_geometry: None,
    }));
    let app = AppWindow::new().unwrap();
    initialize_window(&app, &state);
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let jobs = Jobs::new(&app, runtime.handle().clone()).with_logger(logger);
    let lifecycle = test_lifecycle(&app, jobs.clone(), &paths);
    super::tray::open_tray_menu(&app, &state, &lifecycle, 1535, 958);
    assert!(
        lifecycle.tray.borrow().menu.is_some(),
        "首次打开托盘菜单应创建菜单窗口"
    );
    let log =
        std::fs::read_to_string(paths.logs.join(concat!(env!("CARGO_PKG_NAME"), ".log"))).unwrap();
    assert!(
        log.contains("application.tray.menu.opened"),
        "托盘菜单打开后应记录日志"
    );
    let menu_weak = lifecycle.tray.borrow().menu.as_ref().unwrap().as_weak();
    super::tray::shutdown_tray_runtime(&state, &lifecycle);
    assert!(
        menu_weak.upgrade().is_none(),
        "事件循环退出兜底清理应释放托盘菜单及回调持有的生命周期"
    );
    super::tray::shutdown_tray_runtime(&state, &lifecycle);
    lifecycle.api.shutdown().unwrap();
    jobs.shutdown();
    app.window().hide().unwrap();
}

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
        geometry_notice_until: None,
        tool_settings_changed: None,
        tool_settings_notice_until: None,
        last_geometry: None,
    }));
    let app = AppWindow::new().unwrap();
    initialize_window(&app, &state);
    let jobs = Jobs::new(&app, runtime.clone()).with_logger(logger);
    let (sender, receiver) = mpsc::unbounded_channel();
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
        color_picker: tools_session.color_picker(),
        hotkeys: super::hotkeys::HotkeyRuntime::disabled(),
        runtime: Rc::new(RefCell::new(None)),
        tray: Rc::new(RefCell::new(TrayRuntime::default())),
        exit_from_hidden: Rc::new(Cell::new(false)),
    };
    register_callbacks(&app, &state, runtime.clone(), sender.clone(), lifecycle);
    assert!(
        state.borrow().tool_settings_changed.is_some(),
        "时间戳工具安装时应通知设置已变更"
    );
    // 采集超时后不重入底层采集，迟到结果及退出后的结果都不能覆盖当前首页
    {
        let mut state = state.borrow_mut();
        state.generation = 7;
        state.collector_in_flight = true;
        state.busy = true;
    }
    app.set_busy(true);
    app.set_machine("current hardware".into());
    let timer = start_timers(&app, &state, receiver);
    sender
        .send(RefreshResult {
            generation: 7,
            snapshot: None,
            timed_out: true,
            finished: false,
        })
        .unwrap();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
    slint::platform::update_timers_and_animations();
    assert_eq!(state.borrow().generation, 8);
    assert!(state.borrow().collector_in_flight);
    assert!(!state.borrow().busy);
    assert!(!app.get_busy());
    request_refresh(&app, &state, runtime.clone(), sender.clone());
    assert_eq!(state.borrow().generation, 8);
    let mut late = HardwareSnapshot::default();
    late.model = "late hardware".into();
    sender
        .send(RefreshResult {
            generation: 7,
            snapshot: Some(late.clone()),
            timed_out: false,
            finished: true,
        })
        .unwrap();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
    slint::platform::update_timers_and_animations();
    assert!(!state.borrow().collector_in_flight);
    assert!(state.borrow().snapshot.is_none());
    assert_eq!(app.get_machine(), "current hardware");
    state.borrow_mut().closing = true;
    sender
        .send(RefreshResult {
            generation: 8,
            snapshot: Some(late),
            timed_out: false,
            finished: true,
        })
        .unwrap();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
    slint::platform::update_timers_and_animations();
    assert!(state.borrow().snapshot.is_none());
    assert_eq!(app.get_machine(), "current hardware");
    drop(timer);
    tools_session.shutdown();
    api_session.shutdown().unwrap();
    jobs.shutdown();
    app.window().hide().unwrap();
}

#[test]
fn save_failure_notice_is_throttled() {
    let now = Instant::now();
    let mut until = None;
    assert!(allow_save_notice(&mut until, now));
    assert!(!allow_save_notice(
        &mut until,
        now + Duration::from_millis(900)
    ));
    assert!(allow_save_notice(&mut until, now + NOTICE_DURATION));
    assert!(!allow_save_notice(
        &mut until,
        now + NOTICE_DURATION + Duration::from_millis(1)
    ));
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
    use crate::tools::network::file_share::ServiceStatus;

    #[test]
    fn close_to_tray_requires_enabled_preference_and_live_icon() {
        assert!(!hide_policy(true, false, true));
        assert!(!hide_policy(true, true, false));
        assert!(!hide_policy(false, true, true));
        assert!(hide_policy(true, true, true));
    }

    #[test]
    fn unavailable_tray_does_not_clear_close_preference() {
        assert!(close_action_value(true, true));
        assert!(!close_action_value(false, true));
        assert!(persisted_close_to_tray(true, false, true, false));
        assert!(persisted_close_to_tray(true, true, true, true));
        assert!(!persisted_close_to_tray(true, false, true, true));
        assert!(!persisted_close_to_tray(true, false, false, false));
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
        let stopped = tray_status(&locale, &snapshot);
        assert!(stopped.share_toggle_enabled);
        assert!(!stopped.share_running);
        assert!(!stopped.open_home_enabled);
        assert_eq!(stopped.share_toggle, locale.tr("tray.start"));
        assert_eq!(stopped.tooltip, crate::product::NAME);

        snapshot.status = ServiceStatus::Running;
        snapshot.home_url = Some("http://192.168.1.20:8080/".into());
        snapshot.visitors = 3;
        let running = tray_status(&locale, &snapshot);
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
        let starting = tray_status(&locale, &snapshot);
        assert!(!starting.share_toggle_enabled);
        assert!(!starting.share_running);
        assert!(!starting.open_home_enabled);
    }
}
