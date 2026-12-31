use super::helpers::*;
use crate::{
    AppWindow, I18n, ImageBatch, ImageOptions, ImageSession, ThemeMode, tools::image::codec,
};
use image::{Frame, Rgba, RgbaImage};
use slint::{ComponentHandle, Model};
use std::path::Path;
use std::time::Duration;
use std::{fs, path::PathBuf};

fn session(app: &AppWindow, index: usize) -> ImageSession {
    app.global::<ImageBatch>()
        .get_sessions()
        .row_data(index)
        .unwrap()
}

fn edit(app: &AppWindow, index: usize, change: impl FnOnce(&mut ImageOptions)) {
    let api = app.global::<ImageBatch>();
    let options = api.get_options();
    let mut value = options.row_data(index).unwrap();
    change(&mut value);
    options.set_row_data(index, value);
    api.invoke_settings();
}

fn fixture() -> RgbaImage {
    RgbaImage::from_fn(192, 96, |x, y| {
        if !(28..164).contains(&x) || !(12..84).contains(&y) {
            Rgba([10, 130, 180, 0])
        } else if x < 96 {
            Rgba([26, 150, 175, 255])
        } else {
            Rgba([200, 65 + y as u8, 75, 255])
        }
    })
}

fn ico_flags(options: &ImageOptions) -> [bool; 7] {
    [
        options.ico16,
        options.ico24,
        options.ico32,
        options.ico48,
        options.ico64,
        options.ico128,
        options.ico256,
    ]
}

fn save_retry(app: &AppWindow, jobs: &crate::tools::Jobs, root: &Path, bytes: &[u8]) {
    let api = app.global::<ImageBatch>();
    api.invoke_clear(1);
    edit(app, 1, |options| {
        options.format = codec::Format::Png.index();
        options.same_directory = true;
        options.suffix = "_retry".into();
    });
    let directory = root.join("save-retry");
    fs::create_dir(&directory).unwrap();
    let source = directory.join("source.png");
    fs::write(&source, bytes).unwrap();
    assert!(jobs.dispatch(app, "image_convert", vec![source.clone()]));
    settle(jobs);
    api.invoke_run(1);
    settle(jobs);
    let processed = session(app, 1);
    assert_eq!(processed.success, 1);
    assert!(processed.can_save);
    assert!(processed.result.size().width > 0);
    assert_eq!(
        processed.rows.row_data(0).unwrap().output.as_str(),
        "source_retry.png"
    );
    assert!(!directory.join("source_retry.png").exists());

    // 处理结果保存在内存中，保存失败后重试无需重新读取源图
    fs::remove_file(&source).unwrap();
    fs::remove_dir(&directory).unwrap();
    api.invoke_save(1);
    settle(jobs);
    let failed = session(app, 1);
    assert_eq!(failed.success, 1);
    assert!(failed.can_save && !failed.saving);
    assert_eq!(failed.result.size(), processed.result.size());
    assert_eq!(
        failed.rows.row_data(0).unwrap().output,
        processed.rows.row_data(0).unwrap().output
    );
    assert_eq!(
        failed.rows.row_data(0).unwrap().status,
        crate::tools::tr(app, "tool.write")
    );
    assert_eq!(failed.message, crate::tools::tr(app, "image.save_partial"));

    fs::create_dir(&directory).unwrap();
    api.invoke_save(1);
    settle(jobs);
    let saved = session(app, 1);
    assert_eq!(saved.success, 1);
    assert!(!saved.can_save && !saved.saving);
    assert!(!source.exists());
    let output = PathBuf::from(saved.rows.row_data(0).unwrap().output.as_str());
    assert_eq!(output.parent(), Some(directory.as_path()));
    assert_ne!(output, source);
    let reopened = codec::decode(&fs::read(output).unwrap()).unwrap();
    assert_eq!(reopened.format, codec::Format::Png);
    assert_eq!(reopened.best_layer(), &fixture());
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let original_size = app.window().size();
    let original_theme = app.get_theme();
    let original_collapsed = app.get_collapsed();
    let original_black = app.get_pure_black();
    let dir = crate::services::path_service::test_dir();
    let source = dir.path().join("transparent-source.png");
    let bytes = codec::encode(
        &fixture(),
        &codec::Options::default(),
        &codec::Metadata::default(),
    )
    .unwrap();
    fs::write(&source, &bytes).unwrap();
    let corrupt = dir.path().join("corrupt.png");
    fs::write(&corrupt, [137, 80, 78, 71, 13, 10, 26, 10]).unwrap();
    let missing = dir.path().join("missing.png");
    let animated = dir.path().join("animated.gif");
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(fs::File::create(&animated).unwrap());
        encoder.encode_frame(Frame::new(fixture())).unwrap();
        encoder.encode_frame(Frame::new(fixture())).unwrap();
    }
    let api = app.global::<ImageBatch>();
    go(app, "image_convert");
    light_layout(app);
    api.invoke_clear(1);
    edit(app, 1, |options| {
        options.format = codec::Format::Jpeg.index();
        options.quality = "95".into();
        options.background = 0;
        options.resize = false;
        options.keep_metadata = false;
        options.same_directory = true;
        options.suffix = "_converted".into();
    });
    assert!(jobs.dispatch(
        app,
        "image_convert",
        vec![source.clone(), corrupt, animated, missing],
    ));
    settle(jobs);
    let imported = session(app, 1);
    assert_eq!(
        (imported.total, imported.failed, imported.skipped),
        (4, 2, 1)
    );
    assert_eq!(imported.rows.row_count(), 4);
    assert_eq!(imported.original.size().width, 192);

    api.invoke_run(1);
    api.invoke_stop(1);
    let stopped = session(app, 1);
    assert!(!stopped.busy);
    // 给取消前已提交的任务回调交付机会，旧结果不能重新出现在界面
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(3));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
    }
    assert_eq!(session(app, 1).success, stopped.success);
    assert_eq!(session(app, 1).can_save, stopped.can_save);
    assert!(!session(app, 1).busy);
    api.invoke_run(1);
    go(app, "home");
    settle(jobs);
    go(app, "image_convert");
    let processed = session(app, 1);
    assert_eq!(
        (processed.success, processed.failed, processed.skipped),
        (1, 2, 1)
    );
    assert!(processed.can_save);
    assert!(processed.result.size().width > 0);
    assert_eq!(processed.original.size(), processed.result.size());
    assert_eq!(
        processed.rows.row_data(0).unwrap().output.as_str(),
        "transparent-source_converted.jpg"
    );
    api.invoke_save(1);
    settle(jobs);
    let saved = session(app, 1);
    assert!(!saved.can_save && !saved.saving);
    let output = PathBuf::from(saved.rows.row_data(0).unwrap().output.as_str());
    assert_ne!(output, source);
    assert_eq!(output.extension().unwrap(), "jpg");
    assert_eq!(fs::read(&source).unwrap(), bytes);
    let jpeg = codec::decode(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(jpeg.format, codec::Format::Jpeg);
    assert_eq!(jpeg.best_layer().dimensions(), (192, 96));
    let white = jpeg.best_layer()[(0, 0)];
    assert!(white.0[..3].iter().all(|channel| *channel >= 252));
    assert_eq!(white[3], 255);
    snapshot(app, "image-convert-zh-light");
    app.set_theme(ThemeMode::Dark);
    app.set_collapsed(true);
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    snapshot(app, "image-convert-zh-dark-compact");
    let chinese = session(app, 1);
    let revision = app.global::<I18n>().get_revision();
    language(app, 1);
    assert_eq!(
        app.global::<I18n>().get_revision(),
        revision.wrapping_add(1)
    );
    snapshot(app, "image-convert-en-dark-compact");
    let english = session(app, 1);
    assert_eq!(
        english.rows.row_data(0).unwrap().status,
        crate::tools::tr(app, "image.saved")
    );
    assert_eq!(english.message, crate::tools::tr(app, "image.saved"));
    assert_eq!(
        english.metadata_note.as_str(),
        format!(
            "{}\n{}",
            crate::tools::tr(app, "image.metadata_remove_note"),
            crate::tools::tr(app, "image.depth_note")
        )
        .as_str()
    );
    assert_ne!(
        english.rows.row_data(0).unwrap().status,
        chinese.rows.row_data(0).unwrap().status
    );
    assert_ne!(english.message, chinese.message);
    assert_ne!(english.metadata_note, chinese.metadata_note);

    let changed = codec::encode(
        &RgbaImage::from_pixel(80, 40, Rgba([240, 120, 20, 255])),
        &codec::Options::default(),
        &codec::Metadata::default(),
    )
    .unwrap();
    fs::write(&source, changed).unwrap();
    api.invoke_run(1);
    settle(jobs);
    assert_eq!(session(app, 1).success, 0);
    assert_eq!(
        session(app, 1).rows.row_data(0).unwrap().status,
        crate::tools::tr(app, "image.changed")
    );

    save_retry(app, jobs, dir.path(), &bytes);
    api.invoke_clear(1);
    edit(app, 1, |options| {
        options.format = codec::Format::Ico.index();
        options.ico16 = true;
        options.ico24 = false;
        options.ico32 = true;
        options.ico48 = false;
        options.ico64 = false;
        options.ico128 = false;
        options.ico256 = true;
        options.custom_sizes = "".into();
        options.suffix = "_icon".into();
    });
    let inputs: Vec<_> = ["badge-one", "badge-two", "badge-three"]
        .into_iter()
        .map(|name| {
            let path = dir.path().join(format!("{name}.png"));
            fs::write(&path, &bytes).unwrap();
            path
        })
        .collect();
    assert!(jobs.dispatch(app, "image_convert", inputs.clone()));
    settle(jobs);
    api.invoke_run(1);
    settle(jobs);
    assert_eq!(session(app, 1).success, 3);
    api.invoke_save(1);
    settle(jobs);
    let outputs: Vec<PathBuf> = session(app, 1)
        .rows
        .iter()
        .map(|row| PathBuf::from(row.output.as_str()))
        .collect();
    assert_eq!(outputs.len(), 3);
    for (input, output) in inputs.iter().zip(&outputs) {
        assert_ne!(input, output);
        assert_eq!(fs::read(input).unwrap(), bytes);
        let ico = codec::decode(&fs::read(output).unwrap()).unwrap();
        assert_eq!(ico.format, codec::Format::Ico);
        assert_eq!(
            ico.layers
                .iter()
                .map(RgbaImage::dimensions)
                .collect::<Vec<_>>(),
            [(16, 16), (32, 32), (256, 256)]
        );
    }
    light_layout(app);
    snapshot(app, "image-convert-ico-zh-light");

    api.invoke_clear(0);
    assert!(jobs.dispatch(app, "image_compress", vec![outputs[0].clone()]));
    settle(jobs);
    let source_layers = session(app, 0);
    assert_eq!(source_layers.layers.row_count(), 3);
    assert_eq!(source_layers.layer, 2);
    let before = api.get_options().row_data(0).unwrap();
    api.invoke_layer(0, 0);
    settle(jobs);
    assert_eq!(session(app, 0).layer, 0);
    assert_eq!(session(app, 0).original.size().width, 16);
    let after = api.get_options().row_data(0).unwrap();
    assert_eq!(ico_flags(&after), ico_flags(&before));
    assert_eq!(after.custom_sizes, before.custom_sizes);
    edit(app, 0, |options| {
        options.ico16 = false;
        options.ico24 = false;
        options.ico32 = false;
        options.ico48 = false;
        options.ico64 = false;
        options.ico128 = false;
        options.ico256 = true;
        options.custom_sizes = "".into();
        options.same_directory = true;
        options.suffix = "_preview-independent".into();
    });
    api.invoke_run(0);
    settle(jobs);
    let processed_ico = session(app, 0);
    assert_eq!(processed_ico.layer, 0);
    assert_eq!(processed_ico.success, 1);
    assert!(processed_ico.can_save);
    api.invoke_layer(0, 1);
    settle(jobs);
    let previewed_ico = session(app, 0);
    assert_eq!(previewed_ico.layer, 1);
    assert_eq!(previewed_ico.original.size().width, 256);
    assert_eq!(previewed_ico.original.size(), previewed_ico.result.size());
    assert_eq!(
        previewed_ico.layers.row_data(1).unwrap().as_str(),
        "32 x 32"
    );
    assert_eq!(previewed_ico.success, processed_ico.success);
    assert!(previewed_ico.can_save);
    assert_eq!(previewed_ico.result.size(), processed_ico.result.size());
    assert_eq!(
        previewed_ico.rows.row_data(0).unwrap().result_size,
        processed_ico.rows.row_data(0).unwrap().result_size
    );
    api.invoke_save(0);
    settle(jobs);
    let saved_ico = session(app, 0);
    assert!(!saved_ico.can_save);
    let output = PathBuf::from(saved_ico.rows.row_data(0).unwrap().output.as_str());
    let reopened = codec::decode(&fs::read(output).unwrap()).unwrap();
    assert_eq!(reopened.layers.len(), 1);
    assert_eq!(reopened.best_layer().dimensions(), (256, 256));
    // 以正常编码最大源图层为基准，同时排除从最小预览层放大的结果
    let original_ico = codec::decode(&fs::read(&outputs[0]).unwrap()).unwrap();
    let settings = codec::Options {
        format: codec::Format::Ico,
        ico_sizes: vec![256],
        ..Default::default()
    };
    let reencode = |layer: &RgbaImage| {
        let bytes = codec::encode(layer, &settings, &codec::Metadata::default()).unwrap();
        codec::decode(&bytes).unwrap()
    };
    let expected = reencode(original_ico.best_layer());
    let enlarged_preview = reencode(&original_ico.layers[0]);
    assert!(
        expected.best_layer() != enlarged_preview.best_layer(),
        "测试源必须区分最大图层与最小预览层放大的结果"
    );
    let mut mismatch_count = 0;
    let mut first_mismatches = Vec::new();
    for (x, y, actual) in reopened.best_layer().enumerate_pixels() {
        let expected = expected.best_layer()[(x, y)];
        if actual != &expected {
            mismatch_count += 1;
            if first_mismatches.len() < 6 {
                first_mismatches.push((x, y, actual.0, expected.0));
            }
        }
    }
    assert!(
        mismatch_count == 0,
        "ICO 输出未使用最大源图层，差异像素 {mismatch_count}，前六项坐标、实际值与期望值 {first_mismatches:?}"
    );
    api.invoke_layer(0, 0);
    settle(jobs);
    edit(app, 0, |options| {
        options.ico16 = false;
        options.ico24 = true;
        options.custom_sizes = "20".into();
    });
    assert_eq!(session(app, 0).layer, 0);
    api.invoke_layer(0, 0);
    settle(jobs);
    assert_eq!(session(app, 0).original.size().width, 16);
    go(app, "image_compress");
    snapshot(app, "image-compress-ico-layer-zh-light");

    api.invoke_clear(0);
    assert!(jobs.dispatch(app, "image_compress", vec![inputs[0].clone()]));
    settle(jobs);
    edit(app, 0, |options| {
        options.compression = 2;
        options.resize = false;
        options.keep_metadata = false;
        options.suffix = "_compressed".into();
    });
    api.invoke_run(0);
    settle(jobs);
    assert_eq!(session(app, 0).success, 1);
    assert!(session(app, 0).can_save);
    assert_eq!(
        session(app, 0).original.size(),
        session(app, 0).result.size()
    );
    snapshot(app, "image-compress-zh-light");
    let neutral = slint::LogicalPosition::new(900., 300.);
    hover(app, 500., 100.);
    let tip = frame(app, "image-compress-tip-zh-light", 0);
    assert_eq!(
        pixel(&tip, 500, 140),
        [0x89, 0x89, 0x89, 0xff],
        "图片列表悬浮片刻后应显示单个白色气泡"
    );
    assert_eq!(
        pixel(&tip, 510, 140),
        [0xfc, 0xfc, 0xfc, 0xff],
        "图片列表悬浮气泡应保持白色背景"
    );
    assert_eq!(
        pixel(&tip, 495, 140),
        [0xff, 0xff, 0xff, 0xff],
        "图片列表悬浮提示不应露出内置 ToolTipImpl 的浅灰底板"
    );
    app.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved { position: neutral });
    let closing_border = pixel(
        &frame(app, "image-compress-tip-closing-zh-light", 60),
        500,
        140,
    )[0];
    assert!(
        closing_border > 0x89 && closing_border < 0xfc,
        "提示气泡关闭时应在 120ms 内淡出"
    );
    assert_eq!(
        pixel(
            &frame(app, "image-compress-tip-unmounted-zh-light", 150),
            500,
            140
        ),
        [0xff, 0xff, 0xff, 0xff],
        "提示气泡卸载后不应残留"
    );
    language(app, 1);
    app.set_collapsed(true);
    app.set_theme(ThemeMode::Dark);
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    snapshot(app, "image-compress-en-dark-compact");

    api.invoke_clear(1);
    assert!(jobs.dispatch(
        app,
        "image_convert",
        vec![outputs[0].clone(), outputs[1].clone()]
    ));
    settle(jobs);
    api.invoke_layer(1, 0);
    api.invoke_select(1, 1);
    settle(jobs);
    api.invoke_select(1, 0);
    let restored_layer = session(app, 1);
    assert_eq!(restored_layer.layer, 0);
    assert_eq!(
        restored_layer.original.size().width,
        16,
        "切走后再切回应显示已完成的图层预览"
    );
    api.invoke_layer(1, 1);
    api.invoke_select(1, 1);
    api.invoke_select(1, 0);
    settle(jobs);
    let restored_layer = session(app, 1);
    assert_eq!(restored_layer.layer, 1);
    assert_eq!(restored_layer.original.size().width, 32);

    api.invoke_clear(1);
    edit(app, 1, |options| {
        options.format = codec::Format::Png.index();
        options.same_directory = true;
        options.suffix = "_stats".into();
    });
    let stats_corrupt = dir.path().join("stats-corrupt.png");
    fs::write(&stats_corrupt, [137, 80, 78, 71, 13, 10, 26, 10]).unwrap();
    let stats_missing = dir.path().join("stats-missing.png");
    let stats_animated = dir.path().join("stats-animated.gif");
    {
        let mut encoder =
            image::codecs::gif::GifEncoder::new(fs::File::create(&stats_animated).unwrap());
        encoder.encode_frame(Frame::new(fixture())).unwrap();
        encoder.encode_frame(Frame::new(fixture())).unwrap();
    }
    assert!(jobs.dispatch(
        app,
        "image_convert",
        vec![source.clone(), stats_corrupt, stats_animated, stats_missing]
    ));
    settle(jobs);
    api.invoke_run(1);
    settle(jobs);
    let processed = session(app, 1);
    assert_eq!(
        (
            processed.completed,
            processed.total,
            processed.success,
            processed.failed,
            processed.skipped
        ),
        (4, 4, 1, 2, 1)
    );
    fs::write(&source, &bytes).unwrap();
    api.invoke_run(1);
    settle(jobs);
    let failed = session(app, 1);
    assert_eq!(failed.success, 0);
    assert_eq!(
        failed.rows.row_data(0).unwrap().status,
        crate::tools::tr(app, "image.changed")
    );
    edit(app, 1, |options| {
        options.quality = "80".into();
    });
    let reset = session(app, 1);
    assert_eq!(reset.completed, 0, "修改参数后应重置上一轮进度");
    assert_eq!(reset.success, 0);
    assert_eq!(reset.failed, 2, "导入失败信息应保留");
    assert_eq!(reset.skipped, 1);
    assert_eq!(
        reset.rows.row_data(0).unwrap().status,
        crate::tools::tr(app, "image.ready")
    );
    assert_eq!(reset.message, "");
    assert_ne!(
        reset.rows.row_data(1).unwrap().status,
        crate::tools::tr(app, "image.ready")
    );
    assert_ne!(
        reset.rows.row_data(2).unwrap().status,
        crate::tools::tr(app, "image.ready")
    );

    app.set_page(entry);
    language(app, 0);
    app.window().set_size(original_size);
    app.set_theme(original_theme);
    app.set_collapsed(original_collapsed);
    app.set_pure_black(original_black);
}
