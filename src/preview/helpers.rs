use crate::{
    AppWindow, DeviceRow, I18n,
    app::{bind_language, initialize_resources},
    platform::system_info::{DeviceKind, HardwareRow},
    services::locale::Locale,
};
use crate::{ThemeMode, services::config::Window};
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

pub(super) fn light_layout(app: &AppWindow) {
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
}

pub(super) fn dark_and_compact(app: &AppWindow, page: &str) {
    app.set_theme(ThemeMode::Dark);
    snapshot(app, &format!("{page}-dark"));
    app.set_pure_black(true);
    snapshot(app, &format!("{page}-black"));
    language(app, 1);
    app.window().set_size(slint::LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
}

// 最后一组为英文最小窗口纯黑主题，后续交互可直接沿用
pub(super) fn for_each_layout(app: &AppWindow, mut check: impl FnMut(&str)) {
    for (width, height, size) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT, "default"),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT, "min"),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for (index, locale) in [(0, "zh"), (1, "en")] {
            language(app, index);
            for (mode, black, theme) in [
                (ThemeMode::Light, false, "light"),
                (ThemeMode::Dark, false, "dark"),
                (ThemeMode::Dark, true, "black"),
            ] {
                app.set_theme(mode);
                app.set_pure_black(black);
                check(&format!("{locale}-{size}-{theme}"));
            }
        }
    }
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

pub(super) fn key(app: &impl ComponentHandle, text: impl Into<SharedString>) {
    let text = text.into();
    app.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    app.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

pub(super) fn control(app: &AppWindow, text: impl Into<SharedString>) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, text);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

pub(super) fn click(app: &impl ComponentHandle, x: f32, y: f32) {
    press(app.window(), x, y, PointerEventButton::Left);
}

pub(super) fn right_click(app: &AppWindow, x: f32, y: f32) {
    press(app.window(), x, y, PointerEventButton::Right);
}

fn press(window: &slint::Window, x: f32, y: f32, button: PointerEventButton) {
    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

pub(super) fn type_into(app: &AppWindow, x: f32, y: f32, value: &str) {
    click(app, x, y);
    control(app, "a");
    key(app, value);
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

pub(super) fn move_pointer(app: &impl ComponentHandle, x: f32, y: f32) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(x, y),
    });
    slint::platform::update_timers_and_animations();
}

pub(super) fn move_away(app: &AppWindow) {
    move_pointer(app, 1270., 710.);
}

pub(super) fn hover(app: &AppWindow, x: f32, y: f32) {
    move_pointer(app, x, y);
    advance(500);
    advance(150);
}

pub(super) type Snapshot = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

pub(super) fn dark_pixels(
    snapshot: &Snapshot,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
) -> usize {
    let stride = snapshot.width() as usize * 4;
    let bytes = snapshot.as_bytes();
    (top..bottom)
        .flat_map(|row| (left..right).map(move |column| row * stride + column * 4))
        .filter(|offset| bytes[*offset] < 150)
        .count()
}

pub(super) fn changed_pixels(
    before: &Snapshot,
    after: &Snapshot,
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

pub(super) fn home_ready(app: &AppWindow) {
    app.set_machine("Casurea Tools 预览主机".into());
    app.set_os_name("Windows 11 Enterprise LTSC 24H2 (64 位)".into());
    app.set_busy(false);
}

pub(super) fn advance(ms: u64) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    slint::platform::update_timers_and_animations();
}

#[track_caller]
pub(super) fn snapshot(app: &impl ComponentHandle, name: &str) -> Snapshot {
    frame(app, name, 250)
}

// 像素断言直接使用内存中的帧，启用 png 时再保存同一帧
#[track_caller]
pub(super) fn frame(app: &impl ComponentHandle, name: &str, ms: u64) -> Snapshot {
    advance(ms);
    app.window().request_redraw();
    let image = app.window().take_snapshot().expect("离屏快照未生成");
    if !cfg!(feature = "png") {
        return image;
    }

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/preview");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_bytes()).unwrap();
    writer.finish().unwrap();
    image
}

// 中间帧和终态都要有变化，连续操作直接沿用上一段的终态
#[track_caller]
pub(super) fn transition(
    app: &AppWindow,
    before: &Snapshot,
    [left, top, right, bottom]: [usize; 4],
    min: usize,
    name: &str,
    [mid_name, end_name]: [&str; 2],
) -> Snapshot {
    let mid = frame(app, mid_name, 60);
    let end = snapshot(app, end_name);
    assert!(
        changed_pixels(before, &mid, left, top, right, bottom) > min,
        "{name}时应出现中间帧"
    );
    assert!(
        changed_pixels(&mid, &end, left, top, right, bottom) > min,
        "{name}动画应继续到终态"
    );
    end
}

pub(super) fn pixel(image: &Snapshot, x: usize, y: usize) -> [u8; 4] {
    let offset = (y * image.width() as usize + x) * 4;
    image.as_bytes()[offset..offset + 4].try_into().unwrap()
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
