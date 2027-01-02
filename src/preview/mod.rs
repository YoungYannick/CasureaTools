use crate::services::config::Window;
use crate::{Confirmation, ThemeMode};
use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc};
use std::time::Duration;

mod about;
mod api;
mod color_picker;
mod connections;
mod exif;
mod file_share;
mod gzip_lorem;
mod helpers;
mod images;
mod jwt;
mod layout;
mod lifecycle;
mod markdown;
mod motion;
mod network;
mod promotion;
mod qr_code;
mod quick_launch;
mod radix;
mod regex;
mod scroll;
mod sidebar;
mod ssh;
mod strings;
mod structured;
mod subnet;
mod tools;
mod tray;
mod units;

use helpers::*;
use markdown::markdown_preview_editing;
use sidebar::chevrons_follow_expanded_state;
use tools::{realtime_tools, render_tools};

#[test]
fn render_initial_pages_and_responsive_states() {
    let result = std::thread::Builder::new()
        .name("preview".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(render_initial_pages_and_responsive_states_inner)
        .expect("无法启动预览测试线程")
        .join();
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

fn render_initial_pages_and_responsive_states_inner() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: true,
            renderer_name: Some("software".into()),
        },
    )))
    .expect("测试渲染后端已初始化");

    chevrons_follow_expanded_state();
    let app = app();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .unwrap();
    crate::services::jobs::verify_logging_lifecycle(&app, runtime.handle());
    crate::tools::network::file_share::verify_lifecycle_logging(&app, runtime.handle());
    crate::tools::network::verify_logging_lifecycle(runtime.handle());
    lifecycle::check(runtime.handle());
    crate::app::verify_logging_preferences();
    crate::app::verify_tool_installation_callbacks(runtime.handle());
    let (_log_dir, log_paths) = crate::services::path_service::fixture();
    let logger = crate::services::log::Logger::new(
        log_paths.clone(),
        crate::services::config::LogLevel::Debug,
    );
    let jobs = crate::tools::Jobs::new(&app, runtime.handle().clone()).with_logger(logger);
    let tools = crate::tools::install(
        &app,
        &jobs,
        &crate::services::config::ToolPreferences::default(),
        &crate::services::config::FileShareSettings::default(),
        &log_paths,
        crate::services::locale::LanguageCatalog::builtins(),
    );
    settle(&jobs);
    file_share::check_modal_keyboard(&app);
    let api_session = crate::tools::network::api::install(&app, &jobs, &log_paths);
    api::check(&app, &jobs);
    let api_state = app.global::<crate::ApiWorkbench>();
    let saved_api_tree = api_state.get_tree().row_count();
    api_session.shutdown().unwrap();
    let restored_api = crate::tools::network::api::install(&app, &jobs, &log_paths);
    assert_eq!(
        api_state.get_tree().row_count(),
        saved_api_tree,
        "重启只保留显式保存的数据"
    );
    assert_eq!(
        api_state.get_tabs().row_count(),
        1,
        "标签页和未发送草稿不跨重启保存"
    );
    assert!(api_state.get_url().is_empty(), "启动只创建空白标签");
    assert!(api_state.get_status().is_empty(), "响应不跨重启保存");
    assert!(!api_state.get_busy(), "重启恢复不能自动发送");
    restored_api.shutdown().unwrap();
    {
        use crate::services::config::{
            Base64Alphabet, HashOutput, PortMode, PortProtocol, SshAlgorithm, TextEncoding,
            TimestampZone, ToolPreferences, UrlMode, UuidVersion,
        };

        let mut expected = ToolPreferences::default();
        expected.structured_data.indent = 8;
        expected.structured_data.compact = true;
        expected.structured_data.output = 2;
        expected.regex.case_insensitive = true;
        expected.regex.multi_line = true;
        expected.regex.dot_newline = true;
        expected.regex.ignore_whitespace = true;
        expected.units.group = 2;
        expected.units.unit = 2;
        expected.units.root_size = "18".into();
        expected.units.parent_size = "24".into();
        expected.timestamp.zone = TimestampZone::Custom;
        expected.timestamp.offset = "+05:30".into();
        expected.timestamp.millis = false;
        expected.radix.from_base = 16;
        expected.radix.to_base = 2;
        expected.radix.upper = false;
        expected.cron.dialect = 3;
        expected.url.mode = UrlMode::Form;
        expected.url.encoding = TextEncoding::Gb18030;
        expected.base64_text.alphabet = Base64Alphabet::UrlSafe;
        expected.base64_text.encoding = TextEncoding::Utf16;
        expected.base64_text.padding = false;
        expected.base64_text.columns = 76;
        expected.base64_image.data_uri = false;
        expected.hash.file_mode = true;
        expected.hash.hmac = true;
        expected.hash.encoding = TextEncoding::Gbk;
        expected.hash.output = HashOutput::Base64;
        expected.password.length = 32;
        expected.password.count = 4;
        expected.password.upper = false;
        expected.password.lower = true;
        expected.password.digits = false;
        expected.password.symbols = true;
        expected.password.special = "abc!".into();
        expected.password.exclude = "x".into();
        expected.password.avoid_similar = false;
        expected.password.require_all = false;
        expected.password.shown = true;
        expected.uuid.version = UuidVersion::V7;
        expected.uuid.count = 99;
        expected.uuid.upper = true;
        expected.uuid.hyphens = false;
        expected.uuid.braces = true;
        expected.diff.encoding = TextEncoding::Gbk;
        expected.diff.ignore_case = true;
        expected.diff.trim = true;
        expected.diff.normalize = false;
        expected.diff.filtered = true;
        expected.diff.sync = false;
        expected.proxy.concurrency = 32;
        expected.asn.large = true;
        expected.open_port.mode = PortMode::Remote;
        expected.open_port.protocol = PortProtocol::Udp;
        expected.open_port.local_ports = "80,443,8000-8100".into();
        expected.open_port.target = "192.168.1.0/24".into();
        expected.open_port.ports = "22,80,443,8000-8002".into();
        expected.open_port.concurrency = 512;
        expected.open_port.timeout_ms = 800;
        expected.open_port.service_type = true;
        expected.open_port.port_description = false;
        expected.open_port.service_version = true;
        expected.open_port.http_status = true;
        expected.open_port.server_header = true;
        expected.open_port.tls_protocol = true;
        expected.open_port.http_features = true;
        expected.open_port.response_summary = true;
        expected.connections.refresh_seconds = 10;
        expected.window_info.top_only = true;
        expected.window_info.hexadecimal = false;
        expected.image_compress.format = 2;
        expected.image_compress.quality = 73;
        expected.image_compress.compression = 2;
        expected.image_compress.resize = true;
        expected.image_compress.width = 1024;
        expected.image_compress.height = 768;
        expected.image_compress.keep_ratio = false;
        expected.image_compress.background = 1;
        expected.image_compress.keep_metadata = true;
        expected.image_compress.suffix = "_small".into();
        expected.image_compress.same_directory = false;
        expected.image_compress.ico_sizes = vec![24, 64, 128];
        expected.image_compress.custom_sizes = "17, 33".into();
        expected.image_convert.format = 4;
        expected.image_convert.quality = 95;
        expected.image_convert.compression = 0;
        expected.image_convert.height = 2048;
        expected.image_convert.ico_sizes = vec![16, 32, 256];
        expected.image_convert.custom_sizes = "20; 40".into();
        expected.subnet.full_groups = true;
        expected.qr_code.mode = 1;
        expected.qr_code.level = 3;
        expected.qr_code.scale = 12;
        expected.qr_code.quiet = 2;
        expected.gzip.encoding = TextEncoding::Utf16;
        expected.gzip.level = 9;
        expected.lorem.kind = 1;
        expected.lorem.count = 25;
        expected.lorem.prefix = false;
        expected.ssh_key.algorithm = SshAlgorithm::Rsa;
        expected.ssh_key.curve = 2;
        expected.ssh_key.bits = 4096;
        expected.strings.category = 1;
        expected.strings.operation = 4;
        expected.strings.scope = 1;
        expected.strings.ignore_case = false;
        expected.strings.encoding = TextEncoding::Gb18030;
        expected.strings.distribution_case = true;

        crate::tools::sync_preferences(&app, &expected);
        let mut actual = ToolPreferences::default();
        crate::tools::update_preferences(&app, &mut actual);
        assert_eq!(actual, expected);
        crate::tools::sync_preferences(&app, &ToolPreferences::default());
    }
    let groups = app.get_groups();
    let rows = app.get_rows();
    app.set_rows(ModelRc::default());
    app.set_busy(true);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    app.window().show().unwrap();
    slint::platform::update_timers_and_animations();
    strings::check(&app, &jobs);
    snapshot(&app, "home-loading");
    frame(&app, "home-loading-pulse", 650);
    app.set_rows(rows);
    home_ready(&app);
    snapshot(&app, "home-black");
    app.on_refresh({
        let weak = app.as_weak();
        move || weak.unwrap().set_busy(true)
    });
    click(&app, 1245., 30.);
    assert!(app.get_busy());
    let notice = |name, ms| pixel(&frame(&app, name, ms), 575, 675);
    let opening_notice = notice("home-refreshing", 90);
    assert!(
        opening_notice[0] > 20 && opening_notice[0] < 0xed,
        "通知栏出现时应在 120ms 内淡入"
    );
    frame(&app, "home-refresh-progress", 480);
    app.set_busy(false);
    let closing_notice = notice("home-notice-closing", 60);
    assert!(
        closing_notice[0] > 20 && closing_notice[0] < 0xed,
        "通知栏关闭时应在 120ms 内淡出"
    );
    app.set_busy(true);
    let reopened_notice = notice("home-notice-reopening", 60);
    assert!(
        reopened_notice[0] > closing_notice[0],
        "通知栏退场期间重新打开应取消卸载并恢复显示"
    );
    app.set_busy(false);
    frame(&app, "home-notice-closing-again", 60);
    assert_eq!(
        notice("home-notice-closed", 250),
        [0, 0, 0, 255],
        "通知栏关闭后不应残留"
    );

    click(&app, 26., 692.);
    assert!(app.get_collapsed());
    frame(&app, "sidebar-transition", 90);
    snapshot(&app, "sidebar-collapsed");
    click(&app, 28., 119.);
    snapshot(&app, "sidebar-popup");
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(
        app.get_page().id,
        groups.row_data(0).unwrap().pages.row_data(1).unwrap().id,
        "收起侧栏时应能通过分类弹窗和方向键选择工具"
    );
    assert!(app.get_collapsed());
    click(&app, 28., 149.);
    click(&app, 150., 188.);
    assert_eq!(
        app.get_page().id,
        groups.row_data(1).unwrap().pages.row_data(1).unwrap().id,
        "收起侧栏时应能点击另一分类的弹窗选项切换工具"
    );
    assert!(app.get_collapsed());
    click(&app, 28., 73.);
    assert_eq!(app.get_page().id, "home");
    click(&app, 26., 692.);
    assert!(!app.get_collapsed());
    frame(&app, "sidebar-expanding", 90);
    snapshot(&app, "sidebar-expanded");

    go(&app, "settings");
    frame(&app, "settings-entering", 55);
    snapshot(&app, "settings-black");
    click(&app, 1154., 586.);
    key(&app, Key::DownArrow);
    snapshot(&app, "log-dropdown");
    key(&app, Key::Escape);
    assert_eq!(app.get_log_level(), 2, "Esc 不应写入临时选择");
    frame(&app, "log-dropdown-closed", 160);
    click(&app, 1154., 586.);
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_log_level(), 3, "下拉框应提交所选的日志级别");
    snapshot(&app, "settings-focus");
    app.set_log_level(2);
    go(&app, "about");
    snapshot(&app, "about-black");
    about::check(&app);

    app.set_theme(ThemeMode::Light);
    assert_eq!(
        pixel(&frame(&app, "about-light-immediate", 0), 230, 700),
        [0xf8, 0xf8, 0xf8, 0xff],
        "切换浅色主题后侧栏背景应立即更新"
    );
    go(&app, "home");
    snapshot(&app, "home-light");

    let total = app.get_main_pages().row_count()
        + app.get_footer_pages().row_count()
        + groups
            .iter()
            .map(|group| group.pages.row_count())
            .sum::<usize>();
    control(&app, "k");
    assert_eq!(app.get_results().row_count(), total);
    key(&app, "s");
    key(&app, "z");
    assert_eq!(app.get_results().row_data(0).unwrap().id, "settings");
    frame(&app, "search-entering", 55);
    snapshot(&app, "search");
    key(&app, Key::Return);
    assert_eq!(app.get_page().id, "settings", "搜索框应打开选中的设置页");

    control(&app, "k");
    assert_eq!(app.get_results().row_count(), total, "再次打开时清空旧查询");
    key(&app, "a");
    key(&app, "b");
    assert_eq!(app.get_results().row_data(0).unwrap().id, "about");
    frame(&app, "search-reopening", 65);
    key(&app, Key::Escape);
    assert_eq!(
        app.get_page().id,
        "settings",
        "Esc 关闭搜索框后不应切换页面"
    );
    frame(&app, "search-closing", 60);
    control(&app, "k");
    key(&app, Key::UpArrow);
    snapshot(&app, "search-last-zh-light");
    key(&app, Key::Return);
    assert_eq!(app.get_page().id, "about", "上方向键应循环选择最后一项");

    let confirmations = std::rc::Rc::new(std::cell::Cell::new(0));
    app.on_confirm({
        let confirmations = confirmations.clone();
        move |_| confirmations.set(confirmations.get() + 1)
    });
    app.set_dialog(Confirmation::Reset);
    snapshot(&app, "reset-confirmation");
    key(&app, Key::Escape);
    assert_eq!(app.get_dialog(), Confirmation::None);
    let cancelled = confirmations.get();
    key(&app, Key::Return);
    assert_eq!(
        confirmations.get(),
        cancelled,
        "确认框取消后退场期间不能再次提交操作"
    );

    go(&app, "home");
    // 先结束确认框退场和侧栏选中动画，再检查切换主题的首帧
    advance(250);
    app.set_theme(ThemeMode::Dark);
    app.set_pure_black(false);
    let dark = frame(&app, "home-dark-theme-000ms", 0);
    assert_eq!(
        pixel(&dark, 230, 700),
        [0x1c, 0x1c, 0x1c, 0xff],
        "切换深色主题后侧栏背景应立即更新"
    );
    assert_eq!(
        pixel(&dark, 62, 68),
        [0xed, 0xed, 0xed, 0xff],
        "切换主题后侧栏文字颜色应立即更新"
    );
    assert_eq!(
        pixel(&frame(&app, "home-dark-theme-060ms", 60), 62, 68),
        [0xed, 0xed, 0xed, 0xff],
        "切换主题 60ms 后侧栏文字颜色不应仍在过渡"
    );
    app.set_collapsed(true);
    app.window().set_size(slint::LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    snapshot(&app, "home-dark-compact");
    app.set_collapsed(false);
    snapshot(&app, "home-dark-min-expanded");
    go(&app, "about");
    snapshot(&app, "about-zh-CN-dark-compact");
    go(&app, "settings");
    connections::install(&app, &jobs);
    for index in 1..app.get_languages().row_count() {
        let code = language(&app, index as i32);
        snapshot(&app, &format!("settings-{code}"));
        go(&app, "about");
        snapshot(&app, &format!("about-{code}-dark-compact"));
        go(&app, "settings");
        if code == "en-US" {
            control(&app, "k");
            snapshot(&app, "search-en-dark-compact");
            key(&app, Key::Escape);
            render_tools(&app, "en-dark-compact", &jobs);
            go(&app, "settings");
        }
    }
    light_layout(&app);
    render_tools(&app, "zh-light", &jobs);
    realtime_tools(&app, &jobs);
    radix::check(&app, &jobs);
    network::check(&app, &jobs);
    connections::check(&app, &jobs);
    network::ports(&app, &jobs);
    let log = std::fs::read_to_string(log_paths.logs.join("CasureaTools.log")).unwrap();
    assert!(log.contains("proxy.parse.completed"));
    assert!(log.contains("proxy.batch.completed"));
    assert!(log.contains("total=\"2\" completed=\"2\" ok=\"0\" failed=\"2\""));
    assert!(log.contains("reasons=\"proxy.auth\""));
    assert!(log.contains("[Warn] asn.summary"));
    assert!(!log.contains("proxy.test"));
    assert!(!log.contains("sample"));
    assert!(!log.contains("demo"));
    images::check(&app, &jobs);
    gzip_lorem::check(&app, &jobs);
    ssh::check(&app, &jobs);
    markdown_preview_editing(&app, &jobs);
    color_picker::check(&app, &tools);
    subnet::check(&app);
    quick_launch::check(&app, &log_paths.logs);
    qr_code::check(&app, &jobs);
    exif::check(&app, &jobs);
    units::check(&app);
    jwt::check(&app, &jobs);
    regex::check(&app, &jobs);
    structured::check(&app, &jobs);
    motion::check(&app, &jobs);
    layout::check(&app, &jobs);
    tray::check();
    jobs.shutdown();
    runtime.shutdown_timeout(Duration::from_secs(2));
}
