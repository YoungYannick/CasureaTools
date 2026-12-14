use crate::{
    AppWindow, DeviceRow, I18n,
    app::{bind_language, initialize_resources},
    platform::system_info::{DeviceKind, HardwareRow},
    services::{config::Window, locale::Locale},
};
use crate::{Confirmation, ThemeMode};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, Model, ModelRc, SharedString, VecModel};
use std::path::Path;
use std::time::Duration;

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
    app.set_uptime("3 天 08:42:16".into());
    app.set_data_path("D:\\Tools\\CasureaTools\\data".into());
    app.set_rows(ModelRc::new(VecModel::from(vec![
        row(
            DeviceKind::Cpu,
            "Intel Core i7-13700",
            "2.10 GHz",
            "16 核 24 线程",
        ),
        row(DeviceKind::Board, "Lenovo 30GS", "Intel W680", ""),
        row(
            DeviceKind::Memory,
            "64 GB  DDR5",
            "4800 MT/s",
            "32 GB + 32 GB",
        ),
        row(DeviceKind::Gpu, "NVIDIA RTX A4000", "16 GB", ""),
        row(DeviceKind::Gpu, "Intel UHD Graphics 770", "共享显存", ""),
        row(
            DeviceKind::Display,
            "Dell U2723QE",
            "27 英寸",
            "3840 × 2160   60 Hz",
        ),
        row(
            DeviceKind::Display,
            "Dell U2422H",
            "23.8 英寸",
            "1920 × 1080   60 Hz",
        ),
        row(DeviceKind::Disk, "Samsung SSD 990 PRO", "SSD", "2 TB"),
        row(DeviceKind::Disk, "WD_BLACK SN770", "SSD", "1 TB"),
        row(DeviceKind::Disk, "Seagate BarraCuda", "HDD", "4 TB"),
        row(DeviceKind::Audio, "Realtek High Definition Audio", "", ""),
        row(DeviceKind::Audio, "NVIDIA High Definition Audio", "", ""),
        row(
            DeviceKind::Network,
            "Intel Ethernet Connection I219-LM",
            "",
            "",
        ),
        row(DeviceKind::Network, "Intel Wi-Fi 6E AX211", "", ""),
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
    let image = app.window().take_snapshot().expect("离屏快照未生成");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".build/preview")
        .join(format!("{name}.png"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_bytes()).unwrap();
}

#[test]
fn render_initial_pages_and_responsive_states() {
    slint::platform::set_platform(Box::new(i_slint_backend_testing::TestingBackend::new(
        i_slint_backend_testing::TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        },
    )))
    .expect("测试渲染后端已初始化");

    let app = app();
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
    app.set_machine("ThinkStation P3 Tower".into());
    app.set_os_name("Windows 11 专业版".into());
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
    click(&app, 26., 692.);
    assert!(!app.get_collapsed());
    frame(&app, "sidebar-expanding", 90);
    snapshot(&app, "sidebar-expanded");

    go(&app, "settings");
    frame(&app, "settings-entering", 55);
    snapshot(&app, "settings-black");
    click(&app, 1190., 370.);
    key(&app, Key::DownArrow);
    snapshot(&app, "log-dropdown");
    key(&app, Key::Escape);
    assert_eq!(app.get_log_level(), 2, "Esc 不应写入临时选择");
    click(&app, 1190., 370.);
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_log_level(), 3, "下拉框应提交所选的日志级别");
    snapshot(&app, "settings-focus");
    app.set_log_level(2);
    go(&app, "about");
    app.window().request_redraw();
    snapshot(&app, "about-black");

    app.set_theme(ThemeMode::Light);
    go(&app, "home");
    app.window().request_redraw();
    snapshot(&app, "home-light");

    let total = app.get_main_pages().row_count() + app.get_footer_pages().row_count();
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
    go(&app, "settings");
    for index in 1..app.get_languages().row_count() {
        let code = language(&app, index as i32);
        snapshot(&app, &format!("settings-{code}"));
    }
}
