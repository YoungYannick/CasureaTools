use crate::ThemeMode;
use crate::{
    AppWindow, DeviceRow, I18n,
    app::{bind_language, initialize_resources},
    platform::system_info::{DeviceKind, HardwareRow},
    services::locale::Locale,
};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Global, Model, ModelRc, SharedString, VecModel};
use std::path::Path;
use std::time::Duration;

pub(super) fn language(app: &AppWindow, index: i32) -> String {
    let mut locale = Locale::builtins();
    locale.select(index);
    let code = locale.code().to_owned();
    bind_language(app, &locale);
    I18n::get(app).on_tr(move |key| locale.tr(&key).into());
    code
}

pub(super) fn go(app: &AppWindow, name: &str) {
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

pub(super) fn key(app: &AppWindow, text: impl Into<SharedString>) {
    let text = text.into();
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

pub(super) fn open_search(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, "k");
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

pub(super) fn click(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

pub(super) fn drag(app: &AppWindow, from: (f32, f32), to: (f32, f32)) {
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

pub(super) fn move_away(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(1270.0, 710.0),
    });
    slint::platform::update_timers_and_animations();
}

pub(super) fn hover(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    app.window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
    slint::platform::update_timers_and_animations();
}

pub(super) fn dark_pixels(
    app: &AppWindow,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> usize {
    let snapshot = app.window().take_snapshot().unwrap();
    let stride = snapshot.width() as usize * 4;
    let bytes = snapshot.as_bytes();
    (top..bottom)
        .flat_map(|row| (left..right).map(move |column| row * stride + column * 4))
        .filter(|offset| bytes[*offset] < 150)
        .count()
}

pub(super) fn changed_pixels(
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

pub(super) fn right_click(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Right;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

pub(super) fn select_all(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, "a");
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

pub(super) fn control_enter(app: &AppWindow) {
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

pub(super) fn app() -> AppWindow {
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
        row(DeviceKind::Memory, "256 GB DDR5", "5600 MHz", "4 × 64 GB"),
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

pub(super) fn snapshot(app: &AppWindow, name: &str) {
    frame(app, name, 250);
}

pub(super) fn snapshot_pixel(app: &AppWindow, x: usize, y: usize) -> [u8; 4] {
    let image = app.window().take_snapshot().expect("离屏快照未生成");
    let offset = (y * image.width() as usize + x) * 4;
    let bytes = image.as_bytes();
    [
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]
}

pub(super) fn frame(app: &AppWindow, name: &str, ms: u64) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    app.window().request_redraw();
    capture(app, name);
}

pub(super) fn capture(app: &AppWindow, name: &str) {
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

// 推进输入定时器，再让工作线程的结果回到测试窗口
pub(super) fn settle(jobs: &crate::tools::Jobs) {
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

pub(super) fn editor_panes(app: &AppWindow) -> [std::ops::Range<f32>; 2] {
    let window = app.window();
    let right = window.size().to_logical(window.scale_factor()).width - 16.;
    let split = app.get_split_x();
    let gap = app.global::<crate::Tools>().get_pane_gap() / 2.;
    [2. * split - right..split - gap, split + gap..right]
}
