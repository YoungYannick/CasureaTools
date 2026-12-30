use super::helpers::*;
use crate::platform::RawCapture;
use crate::platform::capture::{Display, Rect};
use crate::services::config::Window;
use crate::{AppWindow, ColorOverlay, ColorPicker, Theme, ThemeMode};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, SharedString};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

fn key_window(window: &slint::Window, text: impl Into<SharedString>) {
    let text = text.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

fn hover_window(window: &slint::Window, x: f32, y: f32) {
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    slint::platform::update_timers_and_animations();
}

fn snapshot_window(window: &slint::Window, name: &str) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    window.request_redraw();
    let image = window.take_snapshot().expect("离屏快照未生成");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/preview")
        .join(format!("{name}.png"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_bytes()).unwrap();
}

fn raw_snapshot(
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> RawCapture {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for py in 0..height {
        for px in 0..width {
            pixels.extend_from_slice(&pixel(px, py));
        }
    }
    RawCapture {
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        pixels,
    }
}

fn displays_for(bounds: Rect) -> Vec<Display> {
    vec![Display {
        bounds,
        primary: true,
        name: r"\\.\DISPLAY1".into(),
    }]
}

fn move_away(app: &AppWindow) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(1270.0, 710.0),
    });
    slint::platform::update_timers_and_animations();
}

fn type_into(app: &AppWindow, x: f32, y: f32, value: &str) {
    click(app, x, y);
    select_all(app);
    key(app, value);
}

fn hotkeys(app: &AppWindow) {
    crate::app::verify_recording(app);
    app.set_busy(false);
    let recorded = Rc::new(RefCell::new(Vec::<i32>::new()));
    let cleared = Rc::new(RefCell::new(Vec::<i32>::new()));
    {
        let recorded = recorded.clone();
        app.on_record_hotkey(move |action| recorded.borrow_mut().push(action));
    }
    {
        let cleared = cleared.clone();
        app.on_clear_hotkey(move |action| cleared.borrow_mut().push(action));
    }
    app.set_color_hotkey("F8".into());
    go(app, "settings");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    snapshot(app, "settings-hotkeys-light");
    click(app, 1164.0, 120.0);
    assert_eq!(recorded.borrow().as_slice(), [0]);
    click(app, 1220.0, 120.0);
    assert_eq!(cleared.borrow().as_slice(), [0]);
    move_away(app);
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "settings-hotkeys-dark");
    app.set_pure_black(true);
    snapshot(app, "settings-hotkeys-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    snapshot(app, "settings-hotkeys-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    go(app, "color_picker");
    click(app, 1080.0, 32.0);
    assert_eq!(recorded.borrow().as_slice(), [0, 0]);
    app.set_color_hotkey("".into());
}

fn color_page(app: &AppWindow, copied: &Rc<RefCell<Option<String>>>) {
    go(app, "color_picker");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    snapshot(app, "color-picker-light");
    let ui = app.global::<ColorPicker>();
    assert_eq!(ui.get_hex_text(), "#FFFFFF");
    assert_eq!(ui.get_rgb_value(), "rgb(255, 255, 255)");
    assert_eq!(ui.get_int_value(), "255, 255, 255");

    type_into(app, 1112.0, 274.0, "ff8000");
    assert_eq!(ui.get_hex_text(), "#FF8000");
    assert_eq!((ui.get_red(), ui.get_green(), ui.get_blue()), (255, 128, 0));
    assert_eq!(ui.get_hex_value(), "#FF8000");
    assert_eq!(ui.get_rgb_value(), "rgb(255, 128, 0)");
    assert_eq!(ui.get_int_value(), "255, 128, 0");
    assert_eq!(ui.get_hex_error(), "");

    type_into(app, 1112.0, 274.0, "12");
    assert_eq!(ui.get_hex_error(), "color.hex_invalid");
    assert_eq!(ui.get_hex_text(), "12");
    assert_eq!(ui.get_hex_value(), "#FF8000");
    assert_eq!(ui.get_red(), 255);
    snapshot(app, "color-picker-invalid-light");

    type_into(app, 1112.0, 274.0, "00ff00");
    assert_eq!(ui.get_hex_text(), "#00FF00");
    assert_eq!(ui.get_hex_error(), "");

    type_into(app, 1016.0, 336.0, "10");
    assert_eq!(ui.get_red(), 10);
    assert_eq!(ui.get_hex_text(), "#0AFF00");
    type_into(app, 1016.0, 336.0, "300");
    assert_eq!(ui.get_channel_error(), "color.channel_invalid");
    assert_eq!(ui.get_r_text(), "300");
    assert_eq!(ui.get_red(), 10);
    assert_eq!(ui.get_hex_value(), "#0AFF00");
    type_into(app, 1016.0, 336.0, "20");
    assert_eq!(ui.get_channel_error(), "");
    assert_eq!(ui.get_red(), 20);
    type_into(app, 1112.0, 336.0, "128");
    type_into(app, 1208.0, 336.0, "64");
    assert_eq!(ui.get_hex_text(), "#148040");
    assert_eq!(ui.get_rgb_value(), "rgb(20, 128, 64)");

    click(app, 1237.0, 384.0);
    assert_eq!(copied.borrow().as_deref(), Some("#148040"));
    click(app, 1237.0, 422.0);
    assert_eq!(copied.borrow().as_deref(), Some("rgb(20, 128, 64)"));
    click(app, 1237.0, 460.0);
    assert_eq!(copied.borrow().as_deref(), Some("20, 128, 64"));

    click(app, 584.0, 376.0);
    let saturation = ui.get_saturation();
    key(app, Key::RightArrow);
    assert!((ui.get_saturation() - saturation - 0.01).abs() < 0.001);
    let saturation = ui.get_saturation();
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    key(app, Key::RightArrow);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    assert!((ui.get_saturation() - saturation - 0.05).abs() < 0.001);

    click(app, 937.0, 376.0);
    let hue = ui.get_hue();
    key(app, Key::DownArrow);
    assert!((ui.get_hue() - hue - 1.0).abs() < 0.001);
    let hue = ui.get_hue();
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    key(app, Key::DownArrow);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    assert!((ui.get_hue() - hue - 10.0).abs() < 0.001);

    click(app, 584.0, 80.0);
    assert!(ui.get_value() > 0.9, "色盘顶部应接近最高明度");
    click(app, 584.0, 680.0);
    assert!(ui.get_value() < 0.1, "色盘底部应接近最低明度");
    drag(app, (584.0, 100.0), (584.0, 600.0));
    assert!(ui.get_value() < 0.2, "向下拖动应降低明度");
    snapshot(app, "color-picker-live-light");

    app.set_theme(ThemeMode::Dark);
    snapshot(app, "color-picker-dark");
    app.set_pure_black(true);
    snapshot(app, "color-picker-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    snapshot(app, "color-picker-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
}

fn color_overlay(app: &AppWindow, tools: &crate::tools::ToolsSession) {
    let session = tools.color_picker();
    let raw = raw_snapshot(640, 360, -10, 5, |x, y| {
        if x == 50 && y == 50 {
            [200, 100, 50, 255]
        } else {
            [10, 20, 30, 255]
        }
    });
    let bounds = raw.bounds;
    session.start_with(app, raw, displays_for(bounds));
    let overlay = session.overlay_window().expect("取色浮层未打开");
    overlay.window().set_size(LogicalSize::new(640.0, 360.0));
    overlay.invoke_focus_keys();
    slint::platform::update_timers_and_animations();
    assert!(!overlay.global::<Theme>().get_dark());
    hover_window(overlay.window(), 50.0, 50.0);
    let ui = overlay.global::<ColorOverlay>();
    assert_eq!(ui.get_primary(), "#C86432");
    assert_eq!(ui.get_secondary(), "rgb(200, 100, 50)");
    assert!(ui.get_display().contains('1'));
    assert_eq!(ui.get_position(), "X 40  Y 55");
    assert_eq!(ui.get_loupe().size().width, 15);
    snapshot_window(overlay.window(), "color-overlay-light");

    key_window(overlay.window(), Key::Shift);
    assert_eq!(ui.get_primary(), "rgb(200, 100, 50)");
    assert_eq!(ui.get_secondary(), "#C86432");
    hover_window(overlay.window(), 50.0, 50.0);
    assert_eq!(ui.get_primary(), "rgb(200, 100, 50)");
    key_window(overlay.window(), "c");
    assert_eq!(
        crate::tools::take_test_clipboard().as_deref(),
        Some("rgb(200, 100, 50)")
    );
    assert_eq!(ui.get_copied(), crate::tools::tr(app, "color.copied"));
    assert!(session.overlay_window().is_some());
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1300));
    slint::platform::update_timers_and_animations();
    assert_eq!(ui.get_copied(), "");

    key_window(overlay.window(), Key::Shift);
    assert_eq!(ui.get_primary(), "#C86432");
    key_window(overlay.window(), "C");
    assert_eq!(
        crate::tools::take_test_clipboard().as_deref(),
        Some("#C86432")
    );
    assert_eq!(ui.get_copied(), crate::tools::tr(app, "color.copied"));
    let _ = crate::tools::take_test_clipboard();
    key_window(overlay.window(), Key::Escape);
    assert!(session.overlay_window().is_none());
    assert!(session.capture_active().is_none());
    assert!(crate::tools::take_test_clipboard().is_none());

    app.set_theme(ThemeMode::Dark);
    let raw = raw_snapshot(640, 360, -10, 5, |_, _| [10, 20, 30, 255]);
    let bounds = raw.bounds;
    session.start_with(app, raw, displays_for(bounds));
    overlay.global::<ColorOverlay>().invoke_copy();
    assert!(crate::tools::take_test_clipboard().is_none());
    overlay.global::<ColorOverlay>().invoke_exit();
    assert!(session.capture_active().is_some());
    let overlay = session.overlay_window().expect("取色浮层未打开");
    overlay.window().set_size(LogicalSize::new(640.0, 360.0));
    overlay.invoke_focus_keys();
    slint::platform::update_timers_and_animations();
    assert!(overlay.global::<Theme>().get_dark());
    snapshot_window(overlay.window(), "color-overlay-dark");
    key_window(overlay.window(), Key::Escape);
    assert!(session.overlay_window().is_none());
}

pub(super) fn check(app: &AppWindow, tools: &crate::tools::ToolsSession) {
    let copied = Rc::new(RefCell::new(None));
    {
        let copied = copied.clone();
        app.on_copy(move |text| *copied.borrow_mut() = Some(text.to_string()));
    }
    hotkeys(app);
    color_page(app, &copied);
    color_overlay(app, tools);
    go(app, "home");
    app.set_theme(ThemeMode::Dark);
    app.set_pure_black(true);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    language(app, 0);
}
