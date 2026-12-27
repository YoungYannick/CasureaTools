use super::helpers::*;
use crate::services::config::Window;
use crate::tools::image::qr_code::qr;
use crate::{AppWindow, QrCode, ThemeMode, Tools};
use image::{Rgba, RgbaImage};
use slint::{ComponentHandle, LogicalSize};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

fn type_into(app: &AppWindow, x: f32, y: f32, value: &str) {
    click(app, x, y);
    select_all(app);
    key(app, value);
}

fn move_away(app: &AppWindow) {
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(1270.0, 710.0),
        });
    slint::platform::update_timers_and_animations();
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let copied = Rc::new(RefCell::new(String::new()));
    {
        let copied = copied.clone();
        app.global::<Tools>()
            .on_copy(move |text| *copied.borrow_mut() = text.to_string());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let dir = tempfile::tempdir_in(root).unwrap();
    go(app, "qr_code");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<QrCode>();
    snapshot(app, "qr-empty-light");
    assert_eq!(ui.get_mode(), 0);
    assert!(!ui.get_has_preview());
    assert!(!ui.get_can_export());
    assert_eq!(ui.get_text_error(), "");
    assert_eq!(ui.get_scale_text(), "8");
    assert_eq!(ui.get_quiet_text(), "4");
    assert_eq!(ui.get_level(), 1);

    click(app, 1175.0, 24.0);
    assert_eq!(ui.get_text(), "");
    assert!(!ui.get_has_preview());
    assert_eq!(ui.get_text_error(), "");

    type_into(app, 1100.0, 196.0, "https://example.com/qr");
    assert_eq!(ui.get_text(), "https://example.com/qr");
    assert!(ui.get_has_preview());
    assert!(ui.get_can_export());
    assert_eq!(ui.get_text_error(), "");
    assert!(ui.get_info().contains("版本"));
    assert_eq!(ui.get_preview_caption(), "264 × 264");
    snapshot(app, "qr-generate-light");

    ui.set_scale_text("0".into());
    ui.invoke_changed();
    assert!(!ui.get_has_preview());
    assert!(!ui.get_can_export());
    assert!(
        ui.get_scale_error().contains("1–64"),
        "{}",
        ui.get_scale_error()
    );
    ui.set_scale_text("8".into());
    ui.set_quiet_text("17".into());
    ui.invoke_changed();
    assert!(
        ui.get_quiet_error().contains("0–16"),
        "{}",
        ui.get_quiet_error()
    );
    ui.set_quiet_text("4".into());
    ui.set_level(0);
    ui.set_text("a".repeat(3000).into());
    ui.invoke_changed();
    assert!(
        ui.get_text_error().contains("2953"),
        "{}",
        ui.get_text_error()
    );
    assert!(!ui.get_has_preview());
    ui.set_text("a".repeat(5000).into());
    ui.invoke_changed();
    assert!(
        ui.get_text_error().contains("4096"),
        "{}",
        ui.get_text_error()
    );
    ui.set_text("a".repeat(200).into());
    ui.set_level(1);
    ui.set_scale_text("64".into());
    ui.set_quiet_text("16".into());
    ui.invoke_changed();
    assert!(
        ui.get_scale_error().contains("4096"),
        "{}",
        ui.get_scale_error()
    );
    assert!(!ui.get_has_preview());
    snapshot(app, "qr-error-light");
    ui.set_text("https://example.com/qr".into());
    ui.set_scale_text("8".into());
    ui.set_quiet_text("4".into());
    ui.invoke_changed();
    assert_eq!(ui.get_scale_error(), "");
    assert_eq!(ui.get_quiet_error(), "");
    assert_eq!(ui.get_text_error(), "");
    assert!(ui.get_has_preview());

    click(app, 1175.0, 24.0);
    assert_eq!(ui.get_text(), "");
    assert!(!ui.get_has_preview());
    assert!(!ui.get_can_export());
    type_into(app, 1100.0, 196.0, "https://example.com/qr");
    assert!(ui.get_has_preview());

    let target = dir.path().join("exported.png");
    crate::tools::set_test_save_path(Some(target.clone()));
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert!(target.exists());
    let bytes = fs::read(&target).unwrap();
    let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
    let matrix = qr::encode("https://example.com/qr", qr::Level::M).unwrap();
    let edge = (matrix.modules + 8) * 8;
    assert_eq!(decoded.dimensions(), (edge, edge));
    let recognized = qr::recognize(&decoded).unwrap();
    assert_eq!(recognized.text, "https://example.com/qr");
    assert_eq!(recognized.level, qr::Level::M);
    assert!(
        ui.get_message().contains("exported.png"),
        "{}",
        ui.get_message()
    );

    click(app, 1100.0, 24.0);
    assert_eq!(ui.get_mode(), 1);
    move_away(app);
    snapshot(app, "qr-recognize-empty-light");
    assert!(!ui.get_has_source());
    assert!(!ui.get_has_result());

    click(app, 1175.0, 24.0);
    assert!(!ui.get_has_source());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_result_error(), "");
    assert_eq!(ui.get_message(), "");

    assert!(jobs.dispatch(app, "qr_code", vec![target.clone()]));
    settle(jobs);
    assert!(ui.get_has_source());
    assert!(ui.get_has_result());
    assert_eq!(ui.get_result_text(), "https://example.com/qr");
    assert!(ui.get_result_format().contains("版本"));
    assert!(ui.get_result_level().contains("M · 15%"));
    assert_eq!(ui.get_result_error(), "");
    assert_eq!(ui.get_multiple_note(), "");
    snapshot(app, "qr-recognize-light");

    click(app, 1237.0, 24.0);
    assert_eq!(copied.borrow().as_str(), "https://example.com/qr");

    click(app, 1175.0, 24.0);
    assert!(!ui.get_has_source());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_result_text(), "");
    assert_eq!(ui.get_result_error(), "");
    assert_eq!(ui.get_message(), "");

    let first = qr::render_rgba(&qr::encode("first-code", qr::Level::M).unwrap(), 6, 4).unwrap();
    let second = qr::render_rgba(&qr::encode("second-code", qr::Level::Q).unwrap(), 6, 4).unwrap();
    let gap = 24u32;
    let width = first.width() + gap + second.width();
    let height = first.height().max(second.height());
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    image::imageops::overlay(&mut canvas, &first, 0, 0);
    image::imageops::overlay(&mut canvas, &second, i64::from(first.width() + gap), 0);
    let multiple = dir.path().join("multiple.png");
    canvas.save(&multiple).unwrap();
    assert!(jobs.dispatch(app, "qr_code", vec![multiple]));
    settle(jobs);
    assert!(ui.get_has_result());
    assert_eq!(ui.get_multiple_note(), crate::tools::tr(app, "qr.multiple"));
    assert!(
        ui.get_result_text() == "first-code" || ui.get_result_text() == "second-code",
        "{}",
        ui.get_result_text()
    );
    move_away(app);
    snapshot(app, "qr-recognize-multiple-light");

    let blank = dir.path().join("blank.png");
    RgbaImage::from_pixel(160, 160, Rgba([255, 255, 255, 255]))
        .save(&blank)
        .unwrap();
    assert!(jobs.dispatch(app, "qr_code", vec![blank.clone()]));
    settle(jobs);
    assert!(ui.get_has_source());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_result_error(), crate::tools::tr(app, "qr.not_found"));
    assert_eq!(ui.get_result_text(), "");

    assert!(jobs.dispatch(app, "qr_code", vec![target.clone(), blank.clone()]));
    settle(jobs);
    assert_eq!(ui.get_message(), crate::tools::tr(app, "qr.single_file"));
    assert!(ui.get_has_result());

    click(app, 1023.0, 24.0);
    assert_eq!(ui.get_mode(), 0);
    move_away(app);
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "qr-generate-dark");
    app.set_pure_black(true);
    snapshot(app, "qr-generate-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    ui.invoke_changed();
    snapshot(app, "qr-generate-en-compact");
    ui.set_mode(1);
    assert!(jobs.dispatch(app, "qr_code", vec![target.clone()]));
    settle(jobs);
    snapshot(app, "qr-recognize-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    app.global::<Tools>().on_copy(|_| {});
}
