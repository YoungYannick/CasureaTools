use crate::{
    AppWindow, DeviceRow, I18n,
    app::{bind_language, initialize_resources},
    platform::system_info::{DeviceKind, HardwareRow},
    services::{config::Window, locale::Locale},
};
use crate::{Confirmation, ThemeMode};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use std::{cell::RefCell, path::Path, rc::Rc};

mod about;
mod api;
mod images;
mod network;
mod radix;
mod scroll;
mod sixth;
mod ssh;
mod strings;

fn language(app: &AppWindow, index: i32) -> String {
    let mut locale = Locale::builtins();
    locale.select(index);
    let code = locale.code().to_owned();
    bind_language(app, &locale);
    I18n::get(app).on_tr(move |key| locale.tr(&key).into());
    code
}

fn go(app: &AppWindow, name: &str) {
    let page = app
        .get_main_pages()
        .iter()
        .chain(app.get_footer_pages().iter())
        .chain(
            app.get_groups()
                .iter()
                .flat_map(|g| g.pages.iter().collect::<Vec<_>>()),
        )
        .find(|item| item.id == name)
        .unwrap();
    app.set_page(page);
}

fn key(app: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

fn open_search(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, "k");
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn click(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

fn drag(app: &AppWindow, from: (f32, f32), to: (f32, f32)) {
    let window = app.window();
    let button = PointerEventButton::Left;
    let start = slint::LogicalPosition::new(from.0, from.1);
    let end = slint::LogicalPosition::new(to.0, to.1);
    window.dispatch_event(WindowEvent::PointerMoved { position: start });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: start,
        button,
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: end });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: end,
        button,
    });
    slint::platform::update_timers_and_animations();
}

fn hover(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    app.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(600));
    slint::platform::update_timers_and_animations();
}

fn dark_pixels(app: &AppWindow, left: usize, top: usize, right: usize, bottom: usize) -> usize {
    let snapshot = app.window().take_snapshot().unwrap();
    let stride = snapshot.width() as usize * 4;
    let bytes = snapshot.as_bytes();
    (top..bottom)
        .flat_map(|row| (left..right).map(move |column| row * stride + column * 4))
        .filter(|offset| bytes[*offset] < 150)
        .count()
}

fn changed_pixels(
    before: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    after: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> usize {
    let stride = before.width() as usize * 4;
    (top..bottom)
        .flat_map(|row| (left..right).map(move |column| row * stride + column * 4))
        .filter(|offset| {
            before.as_bytes()[*offset..*offset + 4] != after.as_bytes()[*offset..*offset + 4]
        })
        .count()
}

fn right_click(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Right;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

fn select_all(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, "a");
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn control_enter(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, Key::Return);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn row(kind: DeviceKind, first: &str, second: &str, third: &str) -> DeviceRow {
    HardwareRow {
        kind,
        values: [first.into(), second.into(), third.into()],
    }
    .into()
}

fn app() -> AppWindow {
    let app = AppWindow::new().unwrap();
    initialize_resources(&app);
    language(&app, 0);
    app.set_theme(ThemeMode::Dark);
    app.set_log_level(2);
    app.set_pure_black(true);
    app.set_uptime("10 天 14:45:14".into());
    app.set_data_path("D:\\Tools\\CasureaTools\\data".into());
    app.set_rows(ModelRc::new(VecModel::from(vec![
        row(
            DeviceKind::Cpu,
            "AMD Ryzen 9 9950X3D2",
            "4.30 GHz",
            "16 核 32 线程",
        ),
        row(DeviceKind::Board, "MSI MEG X870E GODLIKE", "AMD X870E", ""),
        row(
            DeviceKind::Memory,
            "256 GB DDR5",
            "5600 MT/s",
            "64 GB + 64 GB + 64 GB +64 GB",
        ),
        row(DeviceKind::Gpu, "NVIDIA GeForce RTX 5090", "32 GB", ""),
        row(DeviceKind::Gpu, "AMD Radeon Graphics", "共享显存", ""),
        row(
            DeviceKind::Display,
            "Samsung Odyssey G6 G60H",
            "27 英寸",
            "2560 × 1440  600 Hz",
        ),
        row(
            DeviceKind::Display,
            "LG UltraGear 25G590B-B",
            "24.5 英寸",
            "1920 × 1080  1000 Hz",
        ),
        row(DeviceKind::Disk, "Samsung SSD 9100 PRO", "SSD", "8 TB"),
        row(DeviceKind::Disk, "Samsung SSD 9100 PRO", "SSD", "8 TB"),
        row(DeviceKind::Disk, "Samsung SSD 9100 PRO", "SSD", "8 TB"),
        row(DeviceKind::Disk, "Samsung SSD 9100 PRO", "SSD", "8 TB"),
        row(DeviceKind::Audio, "Realtek ALC4082 + ESS ES9219Q", "", ""),
        row(DeviceKind::Audio, "NVIDIA High Definition Audio", "", ""),
        row(DeviceKind::Network, "Marvell AQtion 10GbE", "", ""),
        row(DeviceKind::Network, "Realtek 8126 5GbE", "", ""),
        row(
            DeviceKind::Network,
            "Qualcomm FastConnect 7800 Wi-Fi 7",
            "",
            "",
        ),
    ])));
    app
}

fn snapshot(app: &AppWindow, name: &str) {
    frame(app, name, 250);
}

fn frame(app: &AppWindow, name: &str, ms: u64) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    app.window().request_redraw();
    capture(app, name);
}

fn capture(app: &AppWindow, name: &str) {
    let image = app.window().take_snapshot().expect("离屏快照未生成");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/preview")
        .join(format!("{name}.png"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_bytes()).unwrap();
}

fn chevrons_follow_expanded_state() {
    let app = app();
    app.window().set_size(slint::LogicalSize::new(1280., 720.));
    app.window().show().unwrap();

    // 只比较箭头内部的亮像素，避开边框、焦点和悬停底色
    let arrow = |x: usize, y: usize, elapsed: u64| {
        app.window().dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(700., 500.),
        });
        slint::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(elapsed));
        app.window().request_redraw();
        let image = app.window().take_snapshot().unwrap();
        let bytes = image.as_bytes();
        let mask = (y..y + 20)
            .flat_map(|row| {
                let image = &image;
                (x..x + 20).map(move |col| bytes[(row * image.width() as usize + col) * 4] > 72)
            })
            .collect::<Vec<_>>();
        assert!(
            mask.iter().filter(|pixel| **pixel).count() > 4,
            "应采集到箭头字形"
        );
        mask
    };
    let rotating = |from: &[bool], early: &[bool], late: &[bool], to: &[bool], name: &str| {
        assert!(
            early != from && early != to && late != from && late != to && early != late,
            "{name}应连续旋转，45ms 和 105ms 的中间帧应区别于起点、终点和彼此"
        );
    };

    let category_closed = arrow(188, 100, 250);
    frame(&app, "sidebar-chevron-closed", 0);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(188, 100, 0),
        category_closed,
        "分类展开应从原角度开始"
    );
    let early = arrow(188, 100, 45);
    frame(&app, "sidebar-chevron-045ms", 0);
    let late = arrow(188, 100, 60);
    frame(&app, "sidebar-chevron-105ms", 0);
    let category_open = arrow(188, 100, 250);
    frame(&app, "sidebar-chevron-open", 0);
    rotating(
        &category_closed,
        &early,
        &late,
        &category_open,
        "分类展开时箭头",
    );
    click(&app, 80., 110.);
    assert_eq!(
        arrow(188, 100, 0),
        category_open,
        "分类收起应从当前角度开始"
    );
    let early = arrow(188, 100, 45);
    let late = arrow(188, 100, 60);
    let closed = arrow(188, 100, 250);
    rotating(&category_open, &early, &late, &closed, "分类收起时箭头");
    assert_eq!(closed, category_closed, "再次收起分类后应恢复原方向");
    click(&app, 80., 110.);
    assert_eq!(arrow(188, 100, 0), category_closed);
    let turning = arrow(188, 100, 60);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(188, 100, 0),
        turning,
        "转动中反向收起应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(188, 100, 250), category_closed);

    go(&app, "settings");
    let select_closed = arrow(1218, 464, 250);
    frame(&app, "select-chevron-closed", 0);
    click(&app, 1190., 474.);
    assert_eq!(
        arrow(1218, 464, 0),
        select_closed,
        "下拉框打开应从原角度开始"
    );
    let early = arrow(1218, 464, 45);
    frame(&app, "select-chevron-045ms", 0);
    let late = arrow(1218, 464, 60);
    frame(&app, "select-chevron-105ms", 0);
    let select_open = arrow(1218, 464, 250);
    frame(&app, "select-chevron-open", 0);
    rotating(
        &select_closed,
        &early,
        &late,
        &select_open,
        "下拉框打开时箭头",
    );
    key(&app, Key::Escape);
    assert_eq!(
        arrow(1218, 464, 0),
        select_open,
        "下拉框关闭应从当前角度开始"
    );
    let early = arrow(1218, 464, 45);
    let late = arrow(1218, 464, 60);
    let closed = arrow(1218, 464, 250);
    rotating(&select_open, &early, &late, &closed, "下拉框关闭时箭头");
    assert_eq!(closed, select_closed, "Esc 关闭下拉框后应恢复向下箭头");
    assert_eq!(app.get_log_level(), 2);
    key(&app, Key::Space);
    assert_eq!(arrow(1218, 464, 0), select_closed);
    let turning = arrow(1218, 464, 60);
    key(&app, Key::Escape);
    assert_eq!(
        arrow(1218, 464, 0),
        turning,
        "下拉框转动中关闭应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(1218, 464, 250), select_closed);

    // 关闭后焦点仍在选择器，空格应能重新展开
    key(&app, Key::Space);
    assert_eq!(
        arrow(1218, 464, 250),
        select_open,
        "键盘展开应与鼠标展开使用相同方向"
    );
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_log_level(), 3);
    assert_eq!(
        arrow(1218, 464, 250),
        select_closed,
        "提交选项后应恢复向下箭头"
    );

    click(&app, 1190., 474.);
    assert_eq!(arrow(1218, 464, 250), select_open);
    click(&app, 700., 500.);
    assert_eq!(
        arrow(1218, 464, 250),
        select_closed,
        "点击外部关闭下拉框后应恢复向下箭头"
    );
    assert!(
        category_closed != category_open && select_closed != select_open,
        "展开状态必须改变箭头方向：侧栏分类={}，普通下拉框={}",
        category_closed != category_open,
        select_closed != select_open
    );
    app.window().hide().unwrap();
}

#[test]
fn render_initial_pages_and_responsive_states() {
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
    crate::app::verify_logging_preferences();
    crate::app::verify_tool_installation_callbacks(runtime.handle());
    let (_log_dir, log_paths) = crate::services::path_service::fixture();
    let logger = crate::services::log::Logger::new(
        log_paths.clone(),
        crate::services::config::LogLevel::Debug,
    );
    let jobs = crate::tools::Jobs::new(&app, runtime.handle().clone()).with_logger(logger);
    crate::tools::install(
        &app,
        &jobs,
        &crate::services::config::ToolPreferences::default(),
        &crate::services::config::FileShareSettings::default(),
        &log_paths,
        crate::services::locale::LanguageCatalog::builtins(),
    );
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
            Base64Alphabet, HashOutput, PortProtocol, SshAlgorithm, TextEncoding, TimestampZone,
            ToolPreferences, UrlMode, UuidVersion,
        };

        let mut expected = ToolPreferences::default();
        expected.json_yaml.indent = 8;
        expected.json_yaml.compact = true;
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
        expected.open_port.protocol = PortProtocol::Udp;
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
    snapshot(&app, "home-loading");
    frame(&app, "home-loading-pulse", 650);
    app.set_machine("Casurea Tools-预览".into());
    app.set_os_name("Windows 11 专业工作站版".into());
    app.set_rows(rows);
    app.set_busy(false);
    snapshot(&app, "home-black");
    app.on_refresh({
        let weak = app.as_weak();
        move || weak.unwrap().set_busy(true)
    });
    click(&app, 1245., 30.);
    assert!(app.get_busy());
    frame(&app, "home-refreshing", 90);
    frame(&app, "home-refresh-progress", 480);
    app.set_busy(false);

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
    click(&app, 1190., 474.);
    key(&app, Key::DownArrow);
    snapshot(&app, "log-dropdown");
    key(&app, Key::Escape);
    assert_eq!(app.get_log_level(), 2, "Esc 不应写入临时选择");
    click(&app, 1190., 474.);
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_log_level(), 3, "下拉框应提交所选的日志级别");
    snapshot(&app, "settings-focus");
    app.set_log_level(2);
    go(&app, "about");
    app.window().request_redraw();
    snapshot(&app, "about-black");
    about::check(&app);

    app.set_theme(ThemeMode::Light);
    go(&app, "home");
    app.window().request_redraw();
    snapshot(&app, "home-light");

    let total = app.get_main_pages().row_count()
        + app.get_footer_pages().row_count()
        + groups
            .iter()
            .map(|group| group.pages.row_count())
            .sum::<usize>();
    open_search(&app);
    assert_eq!(app.get_results().row_count(), total);
    key(&app, "s");
    key(&app, "z");
    assert_eq!(app.get_results().row_data(0).unwrap().id, "settings");
    frame(&app, "search-entering", 55);
    snapshot(&app, "search");
    key(&app, Key::Return);
    assert_eq!(app.get_page().id, "settings", "搜索框应打开选中的设置页");

    open_search(&app);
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
    open_search(&app);
    key(&app, Key::UpArrow);
    snapshot(&app, "search-last-zh-light");
    key(&app, Key::Return);
    assert_eq!(app.get_page().id, "about", "上方向键应循环选择最后一项");

    app.set_dialog(Confirmation::Reset);
    app.window().request_redraw();
    snapshot(&app, "reset-confirmation");
    key(&app, Key::Escape);
    assert_eq!(app.get_dialog(), Confirmation::None);

    go(&app, "home");
    app.set_collapsed(true);
    app.set_theme(ThemeMode::Dark);
    app.set_pure_black(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    app.window().request_redraw();
    snapshot(&app, "home-dark-compact");
    app.set_collapsed(false);
    go(&app, "about");
    snapshot(&app, "about-zh-CN-dark-compact");
    go(&app, "settings");
    for index in 1..app.get_languages().row_count() {
        let code = language(&app, index as i32);
        snapshot(&app, &format!("settings-{code}"));
        go(&app, "about");
        snapshot(&app, &format!("about-{code}-dark-compact"));
        go(&app, "settings");
        if code == "en-US" {
            open_search(&app);
            snapshot(&app, "search-en-dark-compact");
            key(&app, Key::Escape);
            render_tools(&app, "en-dark-compact", &jobs);
            go(&app, "settings");
        }
    }
    app.set_theme(ThemeMode::Light);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    language(&app, 0);
    render_tools(&app, "zh-light", &jobs);
    realtime_tools(&app, &jobs);
    radix::check(&app, &jobs);
    network::check(&app, &jobs);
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
    sixth::check(&app, &jobs);
    ssh::check(&app, &jobs);
    strings::check(&app, &jobs);
    markdown_preview_editing(&app, &jobs);
    jobs.shutdown();
    runtime.shutdown_timeout(Duration::from_secs(2));
}

// 推进输入定时器，再让工作线程的结果回到测试窗口
fn settle(jobs: &crate::tools::Jobs) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    let start = std::time::Instant::now();
    while jobs.busy() {
        assert!(start.elapsed() < Duration::from_secs(8), "后台任务未完成");
        std::thread::sleep(Duration::from_millis(2));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
        slint::platform::update_timers_and_animations();
    }
}

fn editor_panes(app: &AppWindow) -> [std::ops::Range<f32>; 2] {
    let window = app.window();
    let right = window.size().to_logical(window.scale_factor()).width - 16.;
    let split = app.get_split_x();
    let gap = app.global::<crate::Tools>().get_pane_gap() / 2.;
    [2. * split - right..split - gap, split + gap..right]
}

fn realtime_tools(app: &AppWindow, jobs: &crate::tools::Jobs) {
    use crate::{Cron, Diff, EditorBus, HashTool, ImageCodec, Transform};
    let send = |slot: &str, value: &str| {
        app.global::<EditorBus>()
            .invoke_deliver(slot.into(), value.into());
        slint::platform::update_timers_and_animations();
    };
    let edit = |slot: &str, value: &str| {
        send(slot, value);
        settle(jobs);
    };
    let result = |id: &str| {
        app.global::<Transform>()
            .get_items()
            .iter()
            .find(|row| row.id == id)
            .unwrap()
    };
    go(app, "json_yaml");
    edit("json_yaml", r#"{"ready":true}"#);
    assert!(result("json_yaml").output.contains("ready: true"));
    let yaml = (0..100).map(|i| format!("entry{i}:\n  title: 第 {i} 项\n  address: https://example.org/long/path/that/wraps/across/the/editor/viewport/{i}\n")).collect::<String>();
    edit("json_yaml-result", &yaml);
    assert!(result("json_yaml").output.contains("\"entry99\""));
    snapshot(app, "json-yaml-live");
    scroll::check(app, jobs);
    go(app, "base64_text");
    edit("base64_text", "abc");
    assert_eq!(result("base64_text").output, "YWJj");
    // 比较结果栏首行的实际像素，检查等待输入和后台处理时是否闪空或移位
    let x = editor_panes(app)[1].start as usize + 45;
    let first_line = || {
        app.window().request_redraw();
        let frame = app.window().take_snapshot().unwrap();
        frame
            .as_slice()
            .chunks(frame.width() as usize)
            .skip(92)
            .take(25)
            .flat_map(|row| &row[x..x + 110])
            .copied()
            .collect::<Vec<_>>()
    };
    let before = first_line();
    send("base64_text", "abcd");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    assert!(before == first_line(), "输入后的首帧应保留转换结果");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
    assert!(
        jobs.busy() && before == first_line(),
        "转换期间应保持结果位置和内容"
    );
    settle(jobs);
    assert_eq!(result("base64_text").output, "YWJjZA==");
    assert!(before != first_line(), "计算完成后应显示新结果");
    edit("base64_text-result", "!?");
    assert!(!result("base64_text").error.is_empty());
    assert!(result("base64_text").output.is_empty());
    edit("base64_text-result", "YWJjZA==");
    assert_eq!(result("base64_text").output, "abcd");
    go(app, "hash");
    let hash = app.global::<HashTool>();
    edit("hash-text", "abc");
    let md5 = || hash.get_rows().row_data(0).unwrap().hex;
    assert_eq!(md5(), "900150983cd24fb0d6963f7d28e17f72");
    send("hash-text", "abcd");
    assert!(hash.get_pending() && hash.get_rows().row_count() == 4);
    settle(jobs);
    assert_eq!(md5(), "e2fc714c4727ee9395f324cd2e7f331f");
    go(app, "password");
    let password = app.global::<crate::Password>();
    password.set_shown(true);
    password.invoke_generate();
    settle(jobs);
    assert!(password.get_shown(), "生成密码后不应自动重新遮挡结果");
    assert!(password.get_rows().row_count() > 0);
    snapshot(app, "password-generated");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (630., 108.), (850., 108.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 620, 90, 900, 130),
        0,
        "密码结果不应被拖拽选中"
    );
    go(app, "uuid");
    let uuid = app.global::<crate::UuidTool>();
    uuid.invoke_generate();
    settle(jobs);
    assert!(uuid.get_rows().row_count() > 0);
    snapshot(app, "uuid-generated");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (630., 108.), (850., 108.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 620, 90, 900, 130),
        0,
        "UUID 结果不应被拖拽选中"
    );
    go(app, "base64_image");
    let image = app.global::<ImageCodec>();
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    edit("base64_image-text", png);
    assert_eq!(image.get_preview().size().width, 1);
    image.set_uri(false);
    image.invoke_encode();
    assert_eq!(image.get_text(), png);
    settle(jobs);
    assert_eq!(image.get_text(), png.split_once(',').unwrap().1);
    send("base64_image-text", "!?");
    assert_eq!(image.get_preview().size().width, 1);
    settle(jobs);
    assert_eq!(image.get_preview().size().width, 0);
    assert_eq!(image.get_text(), "!?");
    go(app, "diff");
    edit("diff-left", "alpha\nbeta\ngamma\n");
    edit("diff-right", "alpha\nBeta\ngamma\ndelta\n");
    let diff = app.global::<Diff>();
    assert_eq!((diff.get_modified(), diff.get_added()), (1, 1));
    snapshot(app, "diff-live");
    send("diff-right", "alpha\nbeta\ngamma\n");
    assert!(diff.get_ready());
    assert_eq!((diff.get_modified(), diff.get_added()), (1, 1));
    settle(jobs);
    assert!(diff.get_ready() && diff.get_marks().row_count() == 0);
    go(app, "cron");
    let cron = app.global::<Cron>();
    assert_eq!(cron.get_expression(), "", "首次打开应保持表达式为空");
    assert_eq!(cron.get_parts().row_count(), 5);
    assert!(
        cron.get_parts().iter().all(|part| part.as_str() == "*"),
        "空表达式应保留可直接编辑的默认规则"
    );
    assert_eq!(cron.get_times().row_count(), 0);
    settle(jobs);
    cron.set_expression("30 1 * * *".into());
    cron.invoke_update(true);
    settle(jobs);
    assert_eq!(cron.get_times().row_count(), 5);
    assert_eq!(cron.get_times().row_data(0).unwrap().time, "01:30:00");
    cron.set_expression("30 1".into());
    cron.invoke_update(true);
    settle(jobs);
    assert_eq!(cron.get_times().row_count(), 0);
    assert!(!cron.get_issue().is_empty());
    cron.invoke_clear();
    settle(jobs);
    assert_eq!(cron.get_expression(), "", "清空按钮应真正清空表达式");
    assert_eq!(cron.get_parts().row_count(), 5);
    assert!(
        cron.get_parts().iter().all(|part| part.as_str() == "*"),
        "清空后规则区仍应可编辑"
    );
    go(app, "timestamp");
    snapshot(app, "timestamp-drag-before");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (470., 254.), (580., 254.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 460, 240, 600, 270),
        0,
        "时间戳结果不应被拖拽选中"
    );
}

fn render_tools(app: &AppWindow, variant: &str, jobs: &crate::tools::Jobs) {
    for group in app.get_groups().iter() {
        for page in group.pages.iter() {
            assert_eq!(page.group_key, group.title_key);
            let name = format!("{}-{variant}", page.id);
            let window_info = page.id == "window_info";
            let file_share = page.id == "file_share";
            let markdown = page.id == "markdown";
            app.set_page(page);
            if file_share {
                // 先让切换页面触发的刷新跑完，避免示例状态被真实空配置覆盖
                slint::platform::update_timers_and_animations();
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
                populate_file_share_preview(app, variant.starts_with("en"));
            }
            if markdown {
                populate_markdown_preview(app, jobs, variant.starts_with("en"));
            }
            if window_info {
                let row = |key: &str, value: &str| crate::WindowInfoRow {
                    key: key.into(),
                    value: value.into(),
                };
                let inspector = app.global::<crate::WindowInspector>();
                inspector.set_window_rows(crate::tools::model(vec![
                    row("window_info.handle", "0x000305F6"),
                    row("window_info.title", "Example Editor"),
                    row("window_info.class", "EditorWindow"),
                    row("window_info.class_atom", "0xC094"),
                    row(
                        "window_info.style",
                        "WS_CLIPCHILDREN|WS_CLIPSIBLINGS|WS_VISIBLE|WS_CAPTION (0x16CF0000)",
                    ),
                    row("window_info.ex_style", "WS_EX_CONTROLPARENT (0x00010000)"),
                    row("window_info.window_id", ""),
                    row("window_info.thread_id", "7124"),
                ]));
                inspector.set_parent_rows(crate::tools::model(vec![
                    row("window_info.parent_handle", "[3082744][65548]"),
                    row("window_info.parent_title", "[ChatGPT][Desktop]"),
                    row("window_info.parent_class", "[Chrome_WidgetWin_1][#32769]"),
                ]));
                inspector.set_process_rows(crate::tools::model(vec![
                    row("window_info.process_id", "3408"),
                    row("window_info.process_name", "ExampleEditor.exe"),
                    row(
                        "window_info.process_path",
                        r"D:\Apps\ExampleEditor\ExampleEditor.exe",
                    ),
                ]));
                inspector.set_module_rows(crate::tools::model(vec![
                    row("window_info.instance_handle", "0x00007FF6A2C00000"),
                    row("window_info.module_name", "EditorUI.dll"),
                    row(
                        "window_info.module_path",
                        r"D:\Apps\ExampleEditor\EditorUI.dll",
                    ),
                ]));
                inspector.set_has_selection(true);
            }
            if file_share {
                app.window().request_redraw();
                capture(app, &name);
                if variant == "zh-light" {
                    let neutral = slint::LogicalPosition::new(760., 300.);
                    click(app, 370., 512.);
                    app.window().request_redraw();
                    assert!(
                        dark_pixels(app, 274, 538, 370, 568) > 40,
                        "请求方式下拉应显示可见的选项文字"
                    );
                    capture(app, "file_share-log-method-menu-zh-light");
                    click(app, 300., 512.);
                    assert_eq!(
                        app.global::<crate::FileShare>().get_log_method(),
                        "GET",
                        "点击请求方式选项后应切换筛选值"
                    );
                    populate_file_share_preview(app, false);
                    click(app, 490., 512.);
                    app.window().request_redraw();
                    assert!(
                        dark_pixels(app, 406, 538, 490, 568) > 40,
                        "状态码下拉应显示可见的选项文字"
                    );
                    capture(app, "file_share-log-status-menu-zh-light");
                    click(app, 430., 512.);
                    assert_eq!(
                        app.global::<crate::FileShare>().get_log_status(),
                        "200",
                        "点击状态码选项后应切换筛选值"
                    );
                    populate_file_share_preview(app, false);
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    let before = app.window().take_snapshot().unwrap();
                    drag(app, (347., 544.), (407., 544.));
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    app.window().request_redraw();
                    let after = app.window().take_snapshot().unwrap();
                    capture(app, "file_share-log-resized-zh-light");
                    let changed = |top: usize, bottom: usize| {
                        (top..bottom)
                            .flat_map(|row| {
                                let offset = row * before.width() as usize * 4;
                                (340..430).map(move |column| offset + column * 4)
                            })
                            .filter(|offset| {
                                before.as_bytes()[*offset..*offset + 4]
                                    != after.as_bytes()[*offset..*offset + 4]
                            })
                            .count()
                    };
                    assert!(changed(532, 558) > 20, "拖动列宽后表头应同步变宽");
                    assert!(changed(558, 642) > 20, "拖动列宽后日志行应与表头同步");
                    let state = app.global::<crate::FileShare>();
                    state.set_status(1);
                    state.set_active_downloads(0);
                    hover(app, 800., 607.);
                    app.window().request_redraw();
                    capture(app, "file_share-log-tip-zh-light");
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    state.set_status(2);
                    state.set_active_downloads(2);

                    state.set_edit_name("项目资料".into());
                    state.set_edit_path(r"D:\Workspace\Shared\项目资料".into());
                    state.set_edit_kind("目录".into());
                    state.set_edit_error("".into());
                    state.set_edit_can_upload(true);
                    state.set_edit_upload_enabled(true);
                    state.set_edit_enabled(true);
                    state.set_edit_open(true);
                    app.window().request_redraw();
                    capture(app, "file_share-edit-zh-light");
                    let modal = app.window().take_snapshot().unwrap();
                    let pixel = |x: usize, y: usize| {
                        let offset = (y * modal.width() as usize + x) * 4;
                        modal.as_bytes()[offset..offset + 4].to_vec()
                    };
                    assert_eq!(
                        pixel(100, 4),
                        vec![0xf8, 0xf8, 0xf8, 0xff],
                        "侧栏不应被遮罩覆盖"
                    );
                    assert_eq!(
                        pixel(240, 4),
                        vec![0xed, 0xed, 0xed, 0xff],
                        "遮罩应覆盖右侧边距"
                    );
                    assert_eq!(
                        pixel(1276, 716),
                        vec![0xed, 0xed, 0xed, 0xff],
                        "遮罩应覆盖右下角"
                    );
                    assert!(state.get_allow_external());
                    let before_hover = app.window().take_snapshot().unwrap();
                    app.window().dispatch_event(WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(907., 26.),
                    });
                    slint::platform::update_timers_and_animations();
                    app.window().request_redraw();
                    let after_hover = app.window().take_snapshot().unwrap();
                    assert_eq!(
                        changed_pixels(&before_hover, &after_hover, 890, 12, 1010, 40),
                        0,
                        "模态框出现后不应触发后方控件悬浮"
                    );
                    click(app, 907., 26.);
                    assert!(
                        state.get_allow_external(),
                        "模态框出现后不应触发后方控件点击"
                    );
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    state.set_edit_open(false);
                    state.set_edit_can_upload(false);
                    state.set_edit_upload_enabled(false);
                    state.set_edit_enabled(false);
                    state.set_upload_enabled(true);
                    state.set_upload_allowed_text("192.168.1.0/24\nfd12::/64".into());
                    state.set_upload_max_mib_text("1024".into());
                    state.set_upload_concurrency_text("3".into());
                    state.set_upload_error("".into());
                    state.set_upload_open(true);
                    app.window().request_redraw();
                    capture(app, "file_share-upload-zh-light");
                    state.set_upload_open(false);
                    state.set_log_detail_open(true);
                    app.window().request_redraw();
                    capture(app, "file_share-log-detail-zh-light");
                    state.set_status(1);
                    state.set_active_downloads(0);
                    let detail_pointer = slint::LogicalPosition::new(700., 423.);
                    app.window().dispatch_event(WindowEvent::PointerMoved {
                        position: detail_pointer,
                    });
                    slint::platform::update_timers_and_animations();
                    let waiting = app.window().take_snapshot().unwrap();
                    let border_offset = 450 * waiting.width() as usize * 4 + 700 * 4;
                    assert_eq!(
                        waiting.as_bytes()[border_offset..border_offset + 4],
                        [0xfc, 0xfc, 0xfc, 0xff],
                        "详细日志字段悬浮后不应立即显示提示"
                    );
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(600));
                    slint::platform::update_timers_and_animations();
                    let tip = app.window().take_snapshot().unwrap();
                    let hover_offset = 440 * tip.width() as usize * 4 + 690 * 4;
                    assert_eq!(
                        tip.as_bytes()[hover_offset..hover_offset + 4],
                        [0xfc, 0xfc, 0xfc, 0xff],
                        "详细日志字段悬浮时不应露出内置 ToolTipImpl 的浅灰底板"
                    );
                    assert_eq!(
                        tip.as_bytes()[border_offset..border_offset + 4],
                        [0x89, 0x89, 0x89, 0xff],
                        "详细日志字段悬浮片刻后应显示单个白色气泡"
                    );
                    app.window().request_redraw();
                    capture(app, "file_share-log-detail-tip-zh-light");
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    state.set_status(2);
                    state.set_active_downloads(2);
                    let copied = Rc::new(RefCell::new(String::new()));
                    app.global::<crate::Tools>().on_copy({
                        let copied = copied.clone();
                        move |value| *copied.borrow_mut() = value.to_string()
                    });
                    click(app, 650., 214.);
                    assert_eq!(*copied.borrow(), "req-1");
                    app.global::<crate::Tools>().on_copy(|_| {});
                    state.set_log_detail_open(false);
                    state.set_status(0);
                    state.set_endpoint_rows(crate::tools::model(vec![]));
                    state.set_transfers(crate::tools::model(vec![]));
                    state.set_visitors(0);
                    state.set_active_downloads(0);
                    state.set_message("".into());
                    app.window().request_redraw();
                    capture(app, "file_share-stopped-zh-light");
                }
            } else {
                snapshot(app, &name);
            }
            if file_share {
                clear_file_share_preview(app);
            }
            if markdown && variant == "zh-light" {
                let state = app.global::<crate::MarkdownTool>();
                state.set_view(2);
                app.window().request_redraw();
                capture(app, "markdown-preview-zh-light");
                state.set_view(0);
            }
            if window_info {
                let inspector = app.global::<crate::WindowInspector>();
                inspector.invoke_cancel_or_clear();
                assert!(!inspector.get_has_selection());
                assert_eq!(inspector.get_message(), "");
                assert!(
                    inspector
                        .get_window_rows()
                        .iter()
                        .all(|row| row.value.is_empty())
                );
            }
        }
    }
}

fn populate_markdown_preview(app: &AppWindow, jobs: &crate::tools::Jobs, english: bool) {
    let source = if english {
        r#"# Markdown editor

Preview **basic syntax**, `inline code`, and [links](https://example.org)

| Item | State |
| --- | --- |
| Editing | Ready |
| Preview | Ready |

- [x] Task complete

> [!NOTE]
> Forum extensions are optional

::: details More
Details keep **Markdown**
:::

:::: tabs
::: tab-item Notes
Current tab content
:::
::: tab-item Source
Second tab content
:::
::::

```rust
let ready = true;
```

```ansi
\x1b[1;32mANSI style\x1b[0m
```
"#
    } else {
        r#"# Markdown 编辑与预览

预览 **基础语法**、`行内代码` 与 [链接](https://example.org)

| 项目 | 状态 |
| --- | --- |
| 编辑 | 就绪 |
| 预览 | 就绪 |

- [x] 任务完成

> [!NOTE]
> 论坛扩展可选启用

::: details 更多
折叠正文保持 **Markdown**
:::

:::: tabs
::: tab-item 说明
当前标签内容
:::
::: tab-item 代码
第二个标签内容
:::
::::

```rust
let ready = true;
```

```ansi
\x1b[1;32mANSI 样式\x1b[0m
```
"#
    };
    let state = app.global::<crate::MarkdownTool>();
    state.set_view(0);
    state.set_forum(true);
    state.set_ansi(true);
    state.set_text(source.into());
    state.invoke_invalidate();
    state.invoke_render();
    settle(jobs);
    assert!(!state.get_parsing());
    let kinds = state
        .get_blocks()
        .iter()
        .map(|block| block.kind)
        .collect::<Vec<_>>();
    assert!(kinds.contains(&2), "预览应包含代码块");
    assert!(kinds.contains(&8), "预览应包含 details");
    assert!(kinds.contains(&9), "预览应包含 tabs");
    assert!(kinds.contains(&12), "预览应包含 ANSI");
}

fn set_markdown_preview(app: &AppWindow, jobs: &crate::tools::Jobs, source: &str, view: i32) {
    let state = app.global::<crate::MarkdownTool>();
    state.set_view(view);
    state.set_forum(true);
    state.set_ansi(true);
    state.set_text(source.into());
    state.invoke_invalidate();
    state.invoke_render();
    settle(jobs);
    assert!(!state.get_parsing());
}

fn markdown_preview_editing(app: &AppWindow, jobs: &crate::tools::Jobs) {
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    slint::platform::update_timers_and_animations();
    go(app, "markdown");
    let state = app.global::<crate::MarkdownTool>();
    set_markdown_preview(app, jobs, "# 标题\n\n正文\n", 0);
    app.window().request_redraw();
    capture(app, "markdown-toolbar-closed-zh-light");
    click(app, 803., 24.);
    assert_eq!(state.get_view(), 1, "点击仅编辑应切换到纯编辑视图");
    click(app, 891., 24.);
    assert_eq!(state.get_view(), 0, "点击分栏应切换到左右分栏视图");
    click(app, 979., 24.);
    assert_eq!(state.get_view(), 2, "点击仅预览应切换到纯预览视图");
    set_markdown_preview(app, jobs, "# 标题\n\n正文\n", 0);
    let closed = app.window().take_snapshot().unwrap();
    click(app, 260., 68.);
    app.window().request_redraw();
    capture(app, "markdown-toolbar-open-zh-light");
    let opened = app.window().take_snapshot().unwrap();
    let mut changed = 0;
    for y in 90..132 {
        for x in 250..1240 {
            let offset = (y * closed.width() as usize + x) * 4;
            if closed.as_bytes()[offset..offset + 4] != opened.as_bytes()[offset..offset + 4] {
                changed += 1;
            }
        }
    }
    assert!(changed > 1000, "打开格式工具栏后应显示整排插入按钮");
    click(app, 260., 68.);

    set_markdown_preview(app, jobs, "alpha\n", 0);
    click(app, 330., 143.);
    right_click(app, 360., 150.);
    capture(app, "markdown-editor-menu-zh-light");
    click(app, 700., 168.);
    settle(jobs);
    assert!(
        state.get_text().contains("# "),
        "分栏编辑区右键菜单应插入标题，当前正文：{}",
        state.get_text()
    );
    right_click(app, 360., 150.);
    click(app, 410., 168.);
    settle(jobs);
    assert_eq!(
        state.get_text().as_str(),
        "alpha\n",
        "分栏编辑区右键撤销应恢复插入前正文"
    );
    right_click(app, 360., 150.);
    click(app, 410., 299.);
    key(app, "Edited");
    assert_eq!(
        state.get_text().as_str(),
        "Edited",
        "分栏编辑区右键全选后输入应替换全部正文"
    );

    for (kind, y, expected) in [
        (13, 326., "> [!NOTE]"),
        (14, 352., "> [!TIP]"),
        (15, 378., "> [!IMPORTANT]"),
        (16, 404., "> [!WARNING]"),
        (17, 430., "> [!CRITICAL]"),
        (18, 456., "::: details"),
        (19, 482., ":::: tabs"),
        (20, 509., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "alpha\n", 0);
        right_click(app, 360., 150.);
        click(app, 410., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "分栏编辑区右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "alpha\n", 0);
    right_click(app, 360., 150.);
    click(app, 700., 454.);
    assert_eq!(
        state.get_text().as_str(),
        "alpha\n",
        "分栏编辑区打开表格弹窗时不应立即改写正文"
    );
    click(app, 772., 326.);
    select_all(app);
    key(app, "2");
    click(app, 927., 368.);
    select_all(app);
    key(app, "4");
    click(app, 937., 453.);
    settle(jobs);
    let inserted = state.get_text();
    assert!(
        inserted.contains("| 列 1 | 列 2 | 列 3 | 列 4 |"),
        "编辑区表格应使用弹窗配置的列数，当前正文：{inserted}"
    );

    set_markdown_preview(app, jobs, "alpha\n", 1);
    click(app, 330., 143.);
    right_click(app, 360., 150.);
    click(app, 700., 194.);
    settle(jobs);
    assert!(
        state.get_text().contains("**"),
        "纯编辑模式右键菜单应插入粗体，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(app, jobs, "alpha\n", 0);
    click(app, 360., 150.);
    key(app, "Z");
    assert!(
        state.get_text().starts_with("alphaZ"),
        "分栏编辑区应保留左键定位与直接输入，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(app, jobs, "右侧正文\n", 0);
    click(app, 900., 130.);
    select_all(app);
    key(app, "分栏编辑");
    control_enter(app);
    settle(jobs);
    assert!(
        state.get_text().contains("分栏编辑"),
        "分栏视图右侧预览应允许直接编辑内容块，当前正文：{}",
        state.get_text()
    );

    set_markdown_preview(
        app,
        jobs,
        "> [!NOTE]\n\n> [!TIP]\n\n> [!IMPORTANT]\n\n> [!WARNING]\n\n> [!CRITICAL]\n",
        2,
    );
    app.window().request_redraw();
    capture(app, "markdown-callouts-zh-light");

    let table = "| A | B |\n| --- | --- |\n| x | y |\n";
    set_markdown_preview(app, jobs, table, 2);
    app.window().request_redraw();
    capture(app, "markdown-table-preview-zh-light");
    click(app, 300., 158.);
    capture(app, "markdown-table-editing-zh-light");
    select_all(app);
    for character in "Edited".chars() {
        key(app, character.to_string());
    }
    key(app, Key::Return);
    settle(jobs);
    assert!(
        state.get_text().contains("| Edited | y |"),
        "预览单元格回车提交后应更新源码"
    );

    let link_table = "| [跳转](#目标) | B |\n| --- | --- |\n| x | y |\n\n## 目标\n";
    set_markdown_preview(app, jobs, link_table, 2);
    state.set_target_anchor("".into());
    click(app, 292., 126.);
    assert_eq!(
        state.get_target_anchor().as_str(),
        "目标",
        "表格单元格内的文档链接应保留点击导航"
    );

    let table_actions = [
        (0, "|  | A | B |\n| --- | --- | --- |\n|  | x | y |\n"),
        (1, "| A |  | B |\n| --- | --- | --- |\n| x |  | y |\n"),
        (2, "| B |\n| --- |\n| y |\n"),
        (3, "| A | B |\n| --- | --- |\n|  |  |\n| x | y |\n"),
        (4, "| A | B |\n| --- | --- |\n| x | y |\n|  |  |\n"),
        (5, "| A | B |\n| --- | --- |\n"),
    ];
    for (action, expected) in table_actions {
        set_markdown_preview(app, jobs, table, 2);
        right_click(app, 300., 158.);
        if action == 0 {
            capture(app, "markdown-table-menu-zh-light");
        }
        click(app, 400., 154. + action as f32 * 26.);
        settle(jobs);
        assert_eq!(
            state.get_text().as_str(),
            expected,
            "表格右键操作 {action} 应正确改写源码"
        );
    }

    let direct_blocks = [
        ("标题", "# 标题\n"),
        ("段落", "正文\n"),
        ("列表", "- 项目\n"),
        ("引用", "> 引用\n"),
        ("任务", "- [ ] 任务\n"),
        ("代码", "```rust\nlet value = 1;\n```\n"),
        ("分隔线", "---\n"),
        ("ANSI", "```ansi\n\\x1b[31m红色\\x1b[0m\n```\n"),
    ];
    for (name, source) in direct_blocks {
        set_markdown_preview(app, jobs, source, 2);
        click(app, 450., 120.);
        select_all(app);
        key(app, "Edited");
        control_enter(app);
        settle(jobs);
        assert!(
            state.get_text().contains("Edited"),
            "预览中的{name}块应支持左键直接编辑，当前正文：{}",
            state.get_text()
        );
    }

    let menu_blocks = [
        ("带链接标题", "# [标题](https://example.org)\n"),
        ("带链接段落", "正文 [链接](https://example.org)\n"),
        ("带链接列表", "- [项目](https://example.org)\n"),
        ("带链接引用", "> [引用](https://example.org)\n"),
        ("代码", "```rust\nlet value = 1;\n```\n"),
        ("分隔线", "---\n"),
        ("任务", "- [ ] 任务\n"),
        ("ANSI", "```ansi\n\\x1b[31m红色\\x1b[0m\n```\n"),
        ("提示块", "> [!NOTE]\n> 提示正文\n"),
        ("折叠块", "::: details 更多\n折叠正文\n:::\n"),
        (
            "标签页",
            ":::: tabs\n::: tab-item 说明\n标签正文\n:::\n::::\n",
        ),
        ("表格", "| A | B |\n| --- | --- |\n| x | y |\n"),
        ("远程图片", "![远程](https://example.org/image.png)\n"),
        ("缺失图片", "![缺失](missing.png)\n"),
    ];
    for (name, source) in menu_blocks {
        set_markdown_preview(app, jobs, source, 2);
        right_click(app, 600., 120.);
        if name == "带链接标题" {
            capture(app, "markdown-block-menu-zh-light");
        }
        click(app, 650., 130.);
        select_all(app);
        key(app, "Edited");
        control_enter(app);
        settle(jobs);
        assert!(
            state.get_text().contains("Edited"),
            "预览中的{name}块应能通过右键菜单进入编辑，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "[跳转](#目标)\n\n## 目标\n", 2);
    state.set_target_anchor("".into());
    click(app, 282., 122.);
    assert_eq!(
        state.get_target_anchor().as_str(),
        "目标",
        "预览文本链接应保留左键导航"
    );

    let insertions = [
        (1, "# 内容"),
        (2, "**内容**"),
        (3, "*内容*"),
        (4, "~~内容~~"),
        (5, "`内容`"),
        (6, "[内容](https://)"),
        (7, "![内容](images/example.png)"),
        (8, "> 内容"),
        (9, "- 内容"),
        (10, "1. 内容"),
        (11, "- [ ] 内容"),
        (13, "---"),
    ];
    for (menu_index, expected) in insertions {
        set_markdown_preview(app, jobs, "正文\n", 2);
        right_click(app, 400., 122.);
        if menu_index == 1 {
            capture(app, "markdown-paragraph-menu-zh-light");
        }
        click(app, 700., 127. + (menu_index - 1) as f32 * 26.);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "右键常用插入项 {menu_index} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    for (kind, y, expected) in [
        (13, 154., "> [!NOTE]"),
        (14, 180., "> [!TIP]"),
        (15, 206., "> [!IMPORTANT]"),
        (16, 232., "> [!WARNING]"),
        (17, 258., "> [!CRITICAL]"),
        (18, 284., "::: details"),
        (19, 310., ":::: tabs"),
        (20, 337., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "正文\n", 2);
        right_click(app, 400., 122.);
        click(app, 500., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "预览块右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    for (kind, y, expected) in [
        (13, 140., "> [!NOTE]"),
        (14, 166., "> [!TIP]"),
        (15, 192., "> [!IMPORTANT]"),
        (16, 218., "> [!WARNING]"),
        (17, 244., "> [!CRITICAL]"),
        (18, 270., "::: details"),
        (19, 296., ":::: tabs"),
        (20, 323., "```ansi"),
    ] {
        set_markdown_preview(app, jobs, "", 2);
        right_click(app, 400., 122.);
        click(app, 700., y);
        settle(jobs);
        assert!(
            state.get_text().contains(expected),
            "空预览右键插入项 {kind} 应写入 {expected}，当前正文：{}",
            state.get_text()
        );
    }

    set_markdown_preview(app, jobs, "正文\n", 2);
    right_click(app, 400., 122.);
    click(app, 700., 413.);
    capture(app, "markdown-insert-table-zh-light");
    assert_eq!(
        state.get_text().as_str(),
        "正文\n",
        "打开表格弹窗时不应立即改写正文"
    );
    click(app, 772., 326.);
    select_all(app);
    key(app, "2");
    click(app, 927., 368.);
    select_all(app);
    key(app, "4");
    click(app, 937., 453.);
    settle(jobs);
    let inserted = state.get_text();
    assert!(
        inserted.contains("| 列 1 | 列 2 | 列 3 | 列 4 |"),
        "应按指定列数生成表格，当前正文：{inserted}"
    );
    assert_eq!(
        inserted.matches("|  |  |  |  |").count(),
        1,
        "两行表格应包含一行数据"
    );
}

fn populate_file_share_preview(app: &AppWindow, english: bool) {
    let label =
        |zh: &'static str, en: &'static str| -> &'static str { if english { en } else { zh } };
    let state = app.global::<crate::FileShare>();
    state.set_status(2);
    state.set_port_text("8080".into());
    state.set_allow_external(true);
    state.set_visitors(3);
    state.set_active_downloads(2);
    let endpoint = |family: &str, url: &str| crate::ShareEndpoint {
        family: family.into(),
        url: url.into(),
    };
    state.set_endpoint_rows(crate::tools::model(vec![
        crate::ShareEndpointRow {
            first: endpoint("IPv4", "http://192.168.1.20:8080/"),
            second: endpoint("IPv6", "http://[fd12:3456:789a::20]:8080/"),
            has_second: true,
        },
        crate::ShareEndpointRow {
            first: endpoint("IPv6", "http://[2409:8a04:5f12:39a0::20]:8080/"),
            second: endpoint("", ""),
            has_second: false,
        },
    ]));
    state.set_shares(crate::tools::model(vec![
        crate::ShareRow {
            id: "docs".into(),
            name: "项目资料".into(),
            path: r"D:\Workspace\Shared\项目资料".into(),
            kind: label("目录", "Folder").into(),
            kind_code: 0,
            available: true,
            status: label("可用", "Available").into(),
        },
        crate::ShareRow {
            id: "release".into(),
            name: "发布说明".into(),
            path: r"D:\Workspace\Shared\发布说明.md".into(),
            kind: label("文件", "File").into(),
            kind_code: 1,
            available: true,
            status: label("可用", "Available").into(),
        },
    ]));
    state.set_transfers(crate::tools::model(vec![
        crate::ShareTransfer {
            file: "2026年度华东区域渠道合作方案与最终发布版设计规范.pdf".into(),
            source: "192.168.1.42".into(),
            progress: 0.64,
            sent: "64.0 MiB".into(),
            total: "100.0 MiB".into(),
            speed: "18.6 MiB/s".into(),
            state: label("传输中", "Transferring").into(),
            active: true,
            kind: label("下载", "Download").into(),
        },
        crate::ShareTransfer {
            file: "演示视频.mp4".into(),
            source: "192.168.1.31".into(),
            progress: 0.28,
            sent: "8.4 MiB".into(),
            total: "30.0 MiB".into(),
            speed: "2.1 MiB/s".into(),
            state: label("传输中", "Transferring").into(),
            active: true,
            kind: label("预览", "Preview").into(),
        },
        crate::ShareTransfer {
            file: "更新日志.txt".into(),
            source: "192.168.1.18".into(),
            progress: 1.0,
            sent: "12.4 KiB".into(),
            total: "12.4 KiB".into(),
            speed: "—".into(),
            state: label("传输完成", "Sent").into(),
            active: false,
            kind: label("下载", "Download").into(),
        },
    ]));
    state.set_log_methods(crate::tools::model(vec![
        "".into(),
        "GET".into(),
        "POST".into(),
        "PUT".into(),
        "PATCH".into(),
        "DELETE".into(),
        "HEAD".into(),
        "OPTIONS".into(),
    ]));
    state.set_log_method("".into());
    state.set_log_statuses(crate::tools::model(vec![
        "".into(),
        "200".into(),
        "206".into(),
        "400".into(),
        "403".into(),
        "404".into(),
        "405".into(),
        "500".into(),
    ]));
    state.set_log_status("".into());
    state.set_log_limits(crate::tools::model(vec![
        "200".into(),
        "500".into(),
        "1000".into(),
    ]));
    state.set_log_limit_index(0);
    state.set_log_query("".into());
    state.set_log_count("5 / 200".into());
    let log = |id: &str,
               time: &str,
               method: &str,
               status: &str,
               status_code: i32,
               source: &str,
               target: &str,
               duration: &str,
               outcome: &str| {
        crate::ShareRequestLog {
            id: id.into(),
            time: time.into(),
            method: method.into(),
            status: status.into(),
            status_code,
            source: source.into(),
            target: target.into(),
            duration: duration.into(),
            outcome: outcome.into(),
        }
    };
    state.set_request_logs(crate::tools::model(vec![
        log(
            "req-1",
            "14:36:18.421",
            "GET",
            "200",
            200,
            "192.168.1.42",
            "/view/docs/项目资料/年度报告.pdf",
            "18 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-2",
            "14:36:16.097",
            "POST",
            "201",
            201,
            "192.168.1.31",
            "/api/upload/docs/交付文档?name=最终清单.xlsx",
            "42 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-3",
            "14:36:12.540",
            "HEAD",
            "206",
            206,
            "192.168.1.18",
            "/d/docs/演示/产品视频.mp4",
            "4 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-4",
            "14:36:08.113",
            "GET",
            "404",
            404,
            "192.168.1.24",
            "/view/docs/已移除目录/旧文件.txt",
            "6 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-5",
            "14:36:03.806",
            "GET",
            "403",
            403,
            "203.0.113.8",
            "/",
            "2 ms",
            label("已完成", "Completed"),
        ),
    ]));
    let section = |label: &str| crate::ShareLogDetailRow {
        kind: 0,
        label: label.into(),
        value: "".into(),
        tone: 0,
    };
    let field = |label: &str, value: &str, tone| crate::ShareLogDetailRow {
        kind: 1,
        label: label.into(),
        value: value.into(),
        tone,
    };
    let detail_rows = vec![
        section("请求信息"),
        field("请求 ID", "req-1", 0),
        field("请求时间", "2026-12-24T14:36:18.421+08:00", 0),
        field("请求方式", "GET", 0),
        field("协议", "HTTP/1.1", 0),
        field(
            "请求地址",
            "/view/docs/项目资料/年度报告.pdf?from=web&name=2026年度华东区域渠道合作方案最终发布版.pdf",
            0,
        ),
        field("响应状态", "200", 1),
        field("结果", label("已完成", "Completed"), 0),
        field("耗时", "18 ms", 0),
        field("错误", "—", 0),
        section("客户端信息"),
        field("来源 IP", "192.168.1.42", 0),
        field(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            0,
        ),
        field("Host", "192.168.1.20:8080", 0),
        field("Referer", "http://192.168.1.20:8080/view/docs/项目资料/", 0),
        field("Accept-Language", "zh-CN,zh;q=0.9", 0),
        field("Range", "bytes=0-1048575", 0),
        section("HTTP 信息"),
        field("请求 Content-Type", "—", 0),
        field("请求长度", "—", 0),
        field("响应 Content-Type", "application/pdf", 0),
        field("响应长度", "1048576 B", 0),
        section("共享项"),
        field("共享项 ID", "docs", 0),
        field("共享项名称", "项目资料", 0),
        field("相对路径", "项目资料/年度报告.pdf", 0),
        section("请求头"),
        field("host", "192.168.1.20:8080", 0),
        field("user-agent", "Mozilla/5.0", 0),
        field("range", "bytes=0-1048575", 0),
    ];
    let mut detail_text = String::new();
    for row in &detail_rows {
        if row.kind == 0 {
            if !detail_text.is_empty() {
                detail_text.push('\n');
            }
            detail_text.push_str(&row.label);
            detail_text.push('\n');
        } else {
            detail_text.push_str(&row.label);
            detail_text.push_str(": ");
            detail_text.push_str(&row.value);
            detail_text.push('\n');
        }
    }
    state.set_log_detail_text(detail_text.trim_end().to_owned().into());
    state.set_log_detail_rows(crate::tools::model(detail_rows));
    state.set_log_detail_open(false);
}

fn clear_file_share_preview(app: &AppWindow) {
    let state = app.global::<crate::FileShare>();
    state.set_edit_open(false);
    state.set_edit_error("".into());
    state.set_upload_open(false);
    state.set_upload_error("".into());
    state.set_status(0);
    state.set_visitors(0);
    state.set_active_downloads(0);
    state.set_endpoint_rows(crate::tools::model(vec![]));
    state.set_shares(crate::tools::model(vec![]));
    state.set_transfers(crate::tools::model(vec![]));
    state.set_request_logs(crate::tools::model(vec![]));
    state.set_log_method("".into());
    state.set_log_status("".into());
    state.set_log_query("".into());
    state.set_log_detail_open(false);
    state.set_log_detail_text("".into());
    state.set_log_detail_rows(crate::tools::model(vec![]));
}
