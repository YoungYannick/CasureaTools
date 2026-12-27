use super::helpers::*;
use crate::services::config::Window;
use crate::tools::image::codec;
use crate::tools::image::exif::fixtures;
use crate::{AppWindow, ImageExif, ThemeMode, Tools};
use slint::{ComponentHandle, LogicalSize, Model};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

fn scroll(app: &AppWindow, x: f32, y: f32, delta: f32) {
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(x, y),
            delta_x: 0.0,
            delta_y: delta,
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
    let write = |name: &str, bytes: Vec<u8>| {
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let jpeg = write("fixture.jpg", fixtures::jpeg(1, true));
    let oriented = write("oriented.jpg", fixtures::jpeg(6, false));
    let long_comment = write("long-comment.jpg", fixtures::jpeg_with_long_comment());
    let other_apps = write("other-apps.jpg", fixtures::jpeg_with_other_apps());
    let png = write("fixture.png", fixtures::png_with_text());
    let webp = write("fixture.webp", fixtures::webp(1));
    let gif = write("fixture.gif", fixtures::gif());
    let ico = write("fixture.ico", fixtures::ico());
    let tiff = write("fixture.tiff", fixtures::tiff_file());
    let bmp = write("fixture.bmp", fixtures::bmp_with_icc());
    let tga = write("fixture.tga", fixtures::tga());
    let qoi = write("fixture.qoi", fixtures::qoi());
    let corrupt = write("corrupt.png", b"\x89PNG\r\n\x1a\nbroken".to_vec());

    go(app, "image_exif");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<ImageExif>();
    snapshot(app, "exif-empty-light");
    assert!(!ui.get_has_image());
    assert!(!ui.get_can_clear());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_rows().row_count(), 0);

    click(app, 1113.0, 24.0);
    assert!(!ui.get_has_image());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");

    assert!(jobs.dispatch(app, "image_exif", vec![jpeg.clone()]));
    settle(jobs);
    assert!(ui.get_has_image());
    assert_eq!(ui.get_file_name(), "fixture.jpg");
    assert!(ui.get_file_info().contains("64 × 48"));
    assert!(ui.get_file_info().contains("JPEG"));
    assert!(ui.get_can_clear());
    assert!(!ui.get_has_result());
    let text = ui.get_all_text();
    assert!(text.contains("FixtureCam X1"));
    assert!(text.contains("Fixture 50mm F1.8"));
    assert!(text.contains("31.2300° N, 121.4700° E"));
    assert!(text.contains("120.0 m"));
    assert!(text.contains("隐私元数据"));
    assert!(text.contains("色彩配置"));
    assert!(text.contains("容器信息"));
    assert!(!text.contains("保留项"));
    snapshot(app, "exif-jpeg-light");

    click(app, 1219.0, 73.0);
    assert_eq!(copied.borrow().as_str(), ui.get_all_text().as_str());

    let source_bytes = fs::read(&jpeg).unwrap();
    click(app, 1175.0, 24.0);
    settle(jobs);
    assert!(ui.get_has_result());
    assert_eq!(ui.get_message(), "");
    assert_eq!(ui.get_result_path(), "");
    assert!(ui.get_result_source().contains("JPEG"));
    assert!(ui.get_result_copy().contains("JPEG"));
    assert!(ui.get_result_removed().contains("EXIF"));
    assert!(ui.get_result_removed().contains("ICC"));
    assert_eq!(fs::read(&jpeg).unwrap(), source_bytes, "源文件不应被修改");

    let copy = dir.path().join("fixture_cleaned.jpg");
    crate::tools::set_test_save_path(Some(copy.clone()));
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert!(copy.exists());
    assert_eq!(fs::read(&jpeg).unwrap(), source_bytes, "源文件不应被修改");
    assert!(ui.get_has_result());
    assert!(ui.get_result_path().contains("fixture_cleaned.jpg"));
    assert_eq!(ui.get_message(), "");
    let cleaned = fs::read(&copy).unwrap();
    let reopened = codec::decode(&cleaned).unwrap();
    assert_eq!(reopened.format, codec::Format::Jpeg);
    assert_eq!(
        reopened.best_layer(),
        codec::decode(&source_bytes).unwrap().best_layer()
    );
    snapshot(app, "exif-result-light");

    crate::tools::set_test_save_path(Some(jpeg.clone()));
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert_eq!(ui.get_message(), crate::tools::tr(app, "exif.same_file"));
    assert_eq!(fs::read(&jpeg).unwrap(), source_bytes, "源文件不应被修改");
    assert!(ui.get_result_path().contains("fixture_cleaned.jpg"));

    crate::tools::set_test_save_path(None);
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert_eq!(ui.get_message(), "");
    assert!(ui.get_result_path().contains("fixture_cleaned.jpg"));

    assert!(jobs.dispatch(app, "image_exif", vec![copy.clone()]));
    settle(jobs);
    assert!(ui.get_has_image());
    assert!(!ui.get_can_clear());
    assert!(ui.get_all_text().contains("未发现可清除元数据"));
    assert!(!ui.get_has_result());
    ui.invoke_process();
    settle(jobs);
    assert!(!ui.get_has_result());

    assert!(jobs.dispatch(app, "image_exif", vec![long_comment.clone()]));
    settle(jobs);
    assert!(ui.get_has_image());
    assert!(ui.get_all_text().contains("较长的 EXIF 用户注释"));
    scroll(app, 1050.0, 400.0, -2000.0);
    snapshot(app, "exif-long-comment-light");
    scroll(app, 1050.0, 400.0, 2000.0);

    assert!(jobs.dispatch(app, "image_exif", vec![other_apps.clone()]));
    settle(jobs);
    assert!(ui.get_has_image());
    assert!(!ui.get_can_clear());
    let text = ui.get_all_text();
    assert!(text.contains("APP3 · CustomApp"), "{text}");
    assert!(text.contains("APP4 · "), "{text}");
    assert!(!text.contains("其他应用段 2"), "{text}");

    assert!(jobs.dispatch(app, "image_exif", vec![oriented.clone()]));
    settle(jobs);
    assert!(ui.get_file_info().contains("48 × 64"));
    assert!(ui.get_all_text().contains("6 · 顺时针 90°"));
    click(app, 1175.0, 24.0);
    settle(jobs);
    assert!(ui.get_has_result());
    assert!(ui.get_result_copy().contains("48 × 64"));
    let oriented_copy = dir.path().join("oriented_cleaned.jpg");
    crate::tools::set_test_save_path(Some(oriented_copy.clone()));
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert!(oriented_copy.exists());
    let rotated = codec::decode(&fs::read(&oriented_copy).unwrap()).unwrap();
    assert_eq!(rotated.best_layer().dimensions(), (48, 64));
    assert!(rotated.metadata.exif.is_none());

    for (path, format, marker) in [
        (&png, codec::Format::Png, "Example Author"),
        (&webp, codec::Format::WebP, "FixtureCam X1"),
        (&gif, codec::Format::Gif, "fixture gif comment"),
        (&ico, codec::Format::Ico, "FixtureCam X1"),
        (&tiff, codec::Format::Tiff, "ICC"),
        (&bmp, codec::Format::Bmp, "ICC"),
        (&tga, codec::Format::Tga, "Image ID"),
    ] {
        assert!(jobs.dispatch(app, "image_exif", vec![path.clone()]));
        settle(jobs);
        assert!(ui.get_has_image(), "{path:?}");
        assert!(ui.get_can_clear(), "{path:?}");
        assert!(
            ui.get_all_text().contains(marker),
            "{path:?}: {}",
            ui.get_all_text()
        );
        click(app, 1175.0, 24.0);
        settle(jobs);
        assert!(ui.get_has_result(), "{path:?}");
        let target = dir.path().join(format!(
            "{}_cleaned.{}",
            path.file_stem().unwrap().to_string_lossy(),
            format.extension()
        ));
        let source = fs::read(path).unwrap();
        crate::tools::set_test_save_path(Some(target.clone()));
        click(app, 1237.0, 24.0);
        settle(jobs);
        assert!(target.exists(), "{path:?}");
        assert_eq!(fs::read(path).unwrap(), source, "{path:?}");
        assert!(ui.get_has_result(), "{path:?}");
        assert!(
            ui.get_result_path()
                .contains(&target.file_name().unwrap().to_string_lossy().into_owned()),
            "{path:?}: {}",
            ui.get_result_path()
        );
        let reopened = codec::decode(&fs::read(&target).unwrap()).unwrap();
        assert_eq!(reopened.format, format);
        assert_eq!(
            reopened.best_layer(),
            codec::decode(&source).unwrap().best_layer(),
            "{path:?}"
        );
    }

    assert!(jobs.dispatch(app, "image_exif", vec![jpeg.clone()]));
    settle(jobs);
    let custom = dir.path().join("custom-name.jpg");
    let before = fs::read(&jpeg).unwrap();
    click(app, 1175.0, 24.0);
    settle(jobs);
    crate::tools::set_test_save_path(Some(custom.clone()));
    click(app, 1237.0, 24.0);
    settle(jobs);
    assert!(custom.exists());
    assert_eq!(fs::read(&jpeg).unwrap(), before);
    assert!(ui.get_result_path().contains("custom-name.jpg"));

    assert!(jobs.dispatch(app, "image_exif", vec![qoi.clone()]));
    settle(jobs);
    assert!(ui.get_has_image());
    assert!(!ui.get_can_clear());
    assert!(ui.get_all_text().contains("未发现可清除元数据"));
    snapshot(app, "exif-qoi-light");

    assert!(jobs.dispatch(app, "image_exif", vec![corrupt.clone()]));
    settle(jobs);
    assert!(!ui.get_has_image());
    assert_eq!(ui.get_message(), crate::tools::tr(app, "image.corrupt"));

    assert!(jobs.dispatch(app, "image_exif", vec![jpeg.clone(), png.clone()]));
    settle(jobs);
    assert_eq!(ui.get_message(), crate::tools::tr(app, "exif.single_file"));
    assert_eq!(ui.get_file_name(), "fixture.jpg");
    assert!(ui.get_has_image());

    click(app, 1113.0, 24.0);
    assert!(!ui.get_has_image());
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");

    assert!(jobs.dispatch(app, "image_exif", vec![jpeg.clone()]));
    settle(jobs);
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "exif-dark");
    app.set_pure_black(true);
    snapshot(app, "exif-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    assert!(jobs.dispatch(app, "image_exif", vec![jpeg.clone()]));
    settle(jobs);
    snapshot(app, "exif-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    app.global::<Tools>().on_copy(|_| {});
}
