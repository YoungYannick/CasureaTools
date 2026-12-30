use super::helpers::settle;
use crate::services::{
    config::{LogLevel, ToolPreferences},
    jobs::Jobs,
    log::Logger,
    path_service::fixture,
};
use crate::{AppWindow, ImageBatch, MarkdownTool, QrCode};
use slint::{ComponentHandle, Model};

pub(super) fn check(runtime: &tokio::runtime::Handle) {
    let (_directory, paths) = fixture();
    let source = paths.root.join("private-image-source");
    std::fs::create_dir(&source).unwrap();
    let valid = source.join("private-blank-image.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 255, 255, 255]))
        .save(&valid)
        .unwrap();
    let corrupt = source.join("private-corrupt-image.png");
    std::fs::write(&corrupt, b"private-image-bytes").unwrap();
    let app = AppWindow::new().unwrap();
    super::helpers::language(&app, 0);
    let jobs =
        Jobs::new(&app, runtime.clone()).with_logger(Logger::new(paths.clone(), LogLevel::Debug));
    crate::tools::image::install(&app, &jobs);
    crate::tools::image::sync_preferences(&app, &ToolPreferences::default());
    crate::tools::image::qr_code::install(&app, &jobs);
    crate::tools::text::markdown::install(&app, &jobs, &ToolPreferences::default().markdown);

    assert!(jobs.dispatch(&app, "image_compress", vec![valid.clone(), corrupt.clone()]));
    settle(&jobs);
    assert_eq!(app.global::<ImageBatch>().get_sessions().row_count(), 2);
    app.global::<ImageBatch>().invoke_run(0);
    settle(&jobs);
    assert!(jobs.dispatch(&app, "qr_code", vec![valid.clone()]));
    settle(&jobs);
    assert!(!app.global::<QrCode>().get_result_error().is_empty());

    let markdown = app.global::<MarkdownTool>();
    markdown.set_text("![private-image-alt](private-missing-image.png)".into());
    markdown.invoke_render();
    settle(&jobs);
    markdown.invoke_render();
    settle(&jobs);

    // 移除源目录后保存已生成的结果，真实触发批次内写入失败
    std::fs::remove_file(valid).unwrap();
    std::fs::remove_file(corrupt).unwrap();
    std::fs::remove_dir(source).unwrap();
    app.global::<ImageBatch>().invoke_save(0);
    settle(&jobs);

    let text = std::fs::read_to_string(paths.logs.join("CasureaTools.log")).unwrap();
    let event = |name: &str| text.lines().find(|line| line.contains(name)).unwrap();
    let import = event("[Warn] image.import.summary");
    assert!(import.contains("total=\"2\""));
    assert!(import.contains("failed=\"1\""));
    assert!(event("[Warn] image.process.summary").contains("failed=\"1\""));
    let save = event("[Warn] image.save.summary");
    assert!(save.contains("failed=\"1\""));
    assert!(save.contains("tool.write"));
    assert!(event("[Warn] qr.recognition.failed").contains("reason=\"qr.not_found\""));
    assert!(event("[Warn] markdown.images.failed").contains("markdown.image_no_base"));
    assert_eq!(text.matches("markdown.images.failed").count(), 1);
    assert!(!text.contains("private-"));
    assert!(!text.contains(&paths.root.to_string_lossy().to_string()));
    jobs.shutdown();
}
