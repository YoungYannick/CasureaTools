use super::file_share::{clear_file_share_preview, populate_file_share_preview};
use super::helpers::*;
use crate::services::config::Window;
use crate::{
    ApiWorkbench, AppWindow, Cron, EditorBus, ExifRow, HashTool, ImageBatch, ImageCodec, ImageExif,
    ImageOptions, ImageSession, Jwt, MarkdownTool, NetworkRow, OpenPort, QrCode, Regex, RegexMatch,
    SshKey, Strings, ThemeMode, Transform, TransformResult, Units, UuidTool, tools::model,
};
use slint::{ComponentHandle, LogicalSize, Model, SharedString};

fn checker(size: u32) -> slint::Image {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let tone = if (x / 4 + y / 4) % 2 == 0 { 0x20 } else { 0xe0 };
            pixels.extend_from_slice(&[tone, tone, tone, 0xff]);
        }
    }
    slint::Image::from_rgba8(
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, size, size),
    )
}

fn api_edit(app: &AppWindow, field: &str, value: &str) {
    app.global::<ApiWorkbench>()
        .invoke_edit(field.into(), value.into());
    slint::platform::update_timers_and_animations();
}

fn markdown(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "markdown");
    let md = app.global::<MarkdownTool>();
    md.set_view(0);
    md.set_forum(false);
    md.set_ansi(false);
    md.set_text("# 标题\n\n正文\n".into());
    md.invoke_invalidate();
    md.invoke_render();
    settle(jobs);
    snapshot(app, "layout-markdown-split-light");
    let split = app.window().take_snapshot().unwrap();

    click(app, 979., 24.);
    assert_eq!(md.get_view(), 2);
    frame(app, "layout-markdown-preview-entering", 60);
    let preview_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-markdown-preview-light");
    let preview = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&split, &preview_mid, 252, 92, 1264, 708) > 500,
        "Markdown 切换到仅预览时应出现中间帧"
    );
    assert!(
        changed_pixels(&preview_mid, &preview, 252, 92, 1264, 708) > 500,
        "Markdown 预览切换动画应继续到终态"
    );

    click(app, 803., 24.);
    assert_eq!(md.get_view(), 1);
    frame(app, "layout-markdown-edit-entering", 60);
    let edit_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-markdown-edit-light");
    let edit = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&preview, &edit_mid, 252, 92, 1264, 708) > 500,
        "Markdown 切换到仅编辑时应出现中间帧"
    );
    assert!(
        changed_pixels(&edit_mid, &edit, 252, 92, 1264, 708) > 500,
        "Markdown 编辑切换动画应继续到终态"
    );

    click(app, 891., 24.);
    assert_eq!(md.get_view(), 0);
    snapshot(app, "layout-markdown-split-restored-light");
    let restored = app.window().take_snapshot().unwrap();

    click(app, 260., 68.);
    frame(app, "layout-markdown-toolbar-opening", 60);
    let opening = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-markdown-toolbar-open-light");
    let open = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&restored, &opening, 252, 90, 1264, 132) > 100,
        "Markdown 格式栏展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&opening, &open, 252, 90, 1264, 132) > 100,
        "Markdown 格式栏展开动画应继续到终态"
    );
    click(app, 260., 68.);
    frame(app, "layout-markdown-toolbar-closing", 60);
    let closing = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-markdown-toolbar-closed-light");
    let closed = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&open, &closing, 252, 90, 1264, 132) > 100,
        "Markdown 格式栏收起时应出现中间帧"
    );
    assert!(
        changed_pixels(&closing, &closed, 252, 90, 1264, 132) > 100,
        "Markdown 格式栏收起动画应继续到终态"
    );
}

fn diff(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "diff");
    app.global::<EditorBus>()
        .invoke_deliver("diff-left".into(), "alpha\nbeta\ngamma\n".into());
    app.global::<EditorBus>()
        .invoke_deliver("diff-right".into(), "alpha\nBeta\ngamma\ndelta\n".into());
    settle(jobs);
    snapshot(app, "layout-diff-ready-light");
    let ready = app.window().take_snapshot().unwrap();

    click(app, 1230., 22.);
    frame(app, "layout-diff-expanding", 60);
    let expanding = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-diff-expanded-light");
    let expanded = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&ready, &expanding, 252, 52, 1264, 360) > 500,
        "文本对比展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&expanding, &expanded, 252, 52, 1264, 360) > 500,
        "文本对比展开动画应继续到终态"
    );

    click(app, 1230., 22.);
    frame(app, "layout-diff-collapsing", 60);
    let collapsing = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-diff-restored-light");
    let restored = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&expanded, &collapsing, 252, 52, 1264, 360) > 500,
        "文本对比收起时应出现中间帧"
    );
    assert!(
        changed_pixels(&collapsing, &restored, 252, 52, 1264, 360) > 500,
        "文本对比收起动画应继续到终态"
    );
}

fn strings(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "strings");
    let ui = app.global::<Strings>();
    ui.set_category(0);
    ui.set_operation(2);
    ui.set_scope(0);
    ui.set_distribution_kind(1);
    ui.set_distribution_scope(0);
    ui.set_distribution_case(false);
    ui.set_filter("".into());
    app.global::<EditorBus>()
        .invoke_deliver("strings.source".into(), "A\r\n😀".into());
    slint::platform::update_timers_and_animations();
    settle(jobs);
    snapshot(app, "layout-strings-closed-light");
    let closed = app.window().take_snapshot().unwrap();

    click(app, 1237., 25.);
    frame(app, "layout-strings-statistics-opening", 60);
    let opening = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-strings-statistics-open-light");
    let open = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&closed, &opening, 252, 400, 1264, 708) > 500,
        "字符串统计区展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&opening, &open, 252, 400, 1264, 708) > 500,
        "字符串统计区展开动画应继续到终态"
    );

    click(app, 1237., 25.);
    frame(app, "layout-strings-statistics-closing", 60);
    let closing = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-strings-statistics-closed-light");
    let restored = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&open, &closing, 252, 400, 1264, 708) > 500,
        "字符串统计区收起时应出现中间帧"
    );
    assert!(
        changed_pixels(&closing, &restored, 252, 400, 1264, 708) > 500,
        "字符串统计区收起动画应继续到终态"
    );
}

fn units(app: &AppWindow) {
    go(app, "units");
    let ui = app.global::<Units>();
    ui.set_group(0);
    ui.set_value("".into());
    ui.set_unit(0);
    ui.invoke_changed();
    ui.invoke_clear();
    snapshot(app, "layout-units-empty-light");
    let empty = app.window().take_snapshot().unwrap();

    ui.set_value("1".into());
    ui.invoke_changed();
    frame(app, "layout-units-result-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-units-result-light");
    let result = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&empty, &entering, 252, 52, 1264, 708) > 500,
        "单位换算结果显示时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &result, 252, 52, 1264, 708) > 500,
        "单位换算结果动画应继续到终态"
    );

    ui.set_value("-1".into());
    ui.invoke_changed();
    frame(app, "layout-units-error-entering", 60);
    let error_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-units-error-light");
    let error = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&result, &error_mid, 252, 52, 1264, 190) > 20,
        "单位换算错误行出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&error_mid, &error, 252, 52, 1264, 190) > 20,
        "单位换算错误行动画应继续到终态"
    );

    ui.set_group(2);
    ui.set_value("16".into());
    ui.set_unit(0);
    ui.invoke_changed();
    frame(app, "layout-units-css-entering", 60);
    let css_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-units-css-light");
    let css = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&error, &css_mid, 252, 52, 1264, 708) > 500,
        "单位换算切换 CSS 分组时应出现中间帧"
    );
    assert!(
        changed_pixels(&css_mid, &css, 252, 52, 1264, 708) > 500,
        "单位换算 CSS 分组动画应继续到终态"
    );

    ui.set_group(0);
    ui.set_value("".into());
    ui.set_unit(0);
    ui.invoke_changed();
    ui.invoke_clear();
    snapshot(app, "layout-units-restored-light");
}

fn transform(app: &AppWindow) {
    go(app, "base64_text");
    let ui = app.global::<Transform>();
    let items = ui.get_items();
    let index = items
        .iter()
        .position(|item| item.id == "base64_text")
        .expect("应存在 Base64 页面");
    let mut item: TransformResult = items.row_data(index).unwrap();
    item.status = "".into();
    items.set_row_data(index, item.clone());
    snapshot(app, "layout-transform-status-closed-light");
    let closed = app.window().take_snapshot().unwrap();

    item.status = "已转换 4 字节".into();
    items.set_row_data(index, item.clone());
    frame(app, "layout-transform-status-opening", 60);
    let opening = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-transform-status-open-light");
    let open = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&closed, &opening, 252, 640, 1264, 712) > 5,
        "转换状态行出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&opening, &open, 252, 640, 1264, 712) > 5,
        "转换状态行动画应继续到终态"
    );

    item.status = "".into();
    items.set_row_data(index, item);
}

fn jwt(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "jwt");
    let ui = app.global::<Jwt>();
    ui.invoke_clear();
    snapshot(app, "layout-jwt-empty-light");
    let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJkZXZlbG9wZXIiLCJleHAiOjE3OTk5OTk5OTl9.4f8vQ1x7_c9e2";
    ui.set_token(token.into());
    ui.invoke_decode();
    settle(jobs);
    snapshot(app, "layout-jwt-decoded-light");
    let decoded = app.window().take_snapshot().unwrap();

    ui.invoke_clear();
    frame(app, "layout-jwt-button-switching", 60);
    let switching = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-jwt-cleared-light");
    let cleared = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&decoded, &switching, 1080, 4, 1264, 40) > 20,
        "JWT 解码与重新编码按钮互换时应出现中间帧"
    );
    assert!(
        changed_pixels(&switching, &cleared, 1080, 4, 1264, 40) > 20,
        "JWT 按钮互换动画应继续到终态"
    );

    ui.set_error(crate::tools::tr(app, "jwt.empty_token"));
    frame(app, "layout-jwt-error-entering", 60);
    let error_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-jwt-error-light");
    let error = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&cleared, &error_mid, 252, 660, 1264, 712) > 5,
        "JWT 错误行出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&error_mid, &error, 252, 660, 1264, 712) > 5,
        "JWT 错误行动画应继续到终态"
    );
    ui.invoke_clear();
    snapshot(app, "layout-jwt-restored-light");
}

fn regex(app: &AppWindow) {
    go(app, "regex");
    let ui = app.global::<Regex>();
    ui.set_pattern("".into());
    ui.set_text("".into());
    ui.set_matches(model(vec![]));
    ui.set_error("".into());
    ui.set_truncated(false);
    snapshot(app, "layout-regex-empty-light");
    let empty = app.window().take_snapshot().unwrap();

    ui.set_matches(model(vec![
        RegexMatch {
            index: "1".into(),
            display: "alpha".into(),
            raw: "alpha".into(),
            groups: "".into(),
            start: "0".into(),
            end: "5".into(),
            position: "1:1".into(),
        },
        RegexMatch {
            index: "2".into(),
            display: "beta".into(),
            raw: "beta".into(),
            groups: "".into(),
            start: "6".into(),
            end: "10".into(),
            position: "1:7".into(),
        },
    ]));
    frame(app, "layout-regex-matches-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-regex-matches-light");
    let filled = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&empty, &entering, 252, 360, 1264, 676) > 100,
        "正则匹配列表出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &filled, 252, 360, 1264, 676) > 100,
        "正则匹配列表动画应继续到终态"
    );

    ui.set_error("正则表达式缺少右括号".into());
    frame(app, "layout-regex-error-entering", 60);
    let error_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-regex-error-light");
    let error = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&filled, &error_mid, 252, 660, 1264, 712) > 5,
        "正则错误行出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&error_mid, &error, 252, 660, 1264, 712) > 5,
        "正则错误行动画应继续到终态"
    );
    ui.set_matches(model(vec![]));
    ui.set_error("".into());
    snapshot(app, "layout-regex-restored-light");
}

fn cron(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "cron");
    let ui = app.global::<Cron>();
    ui.invoke_clear();
    settle(jobs);
    snapshot(app, "layout-cron-mode-light");
    let baseline = app.window().take_snapshot().unwrap();

    ui.invoke_select_mode(1);
    frame(app, "layout-cron-mode-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-cron-mode-expanded-light");
    let expanded = app.window().take_snapshot().unwrap();
    settle(jobs);
    assert!(
        changed_pixels(&baseline, &entering, 380, 240, 1010, 460) > 50,
        "Cron 模式输入行出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &expanded, 380, 240, 1010, 460) > 50,
        "Cron 模式输入行动画应继续到终态"
    );
    ui.invoke_clear();
    settle(jobs);
    snapshot(app, "layout-cron-restored-light");
}

fn qr(app: &AppWindow) {
    go(app, "qr_code");
    let ui = app.global::<QrCode>();
    ui.invoke_clear_recognize();
    ui.set_mode(0);
    ui.invoke_mode_changed();
    ui.set_text("".into());
    ui.set_scale_text("8".into());
    ui.set_quiet_text("4".into());
    ui.set_level(1);
    ui.invoke_changed();
    snapshot(app, "layout-qr-generate-empty-light");
    let generate = app.window().take_snapshot().unwrap();

    ui.set_mode(1);
    ui.invoke_mode_changed();
    frame(app, "layout-qr-mode-switching", 60);
    let switching = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-qr-recognize-empty-light");
    let recognize = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&generate, &switching, 252, 90, 1264, 680) > 500,
        "二维码切换识别模式时应出现中间帧"
    );
    assert!(
        changed_pixels(&switching, &recognize, 252, 90, 1264, 680) > 500,
        "二维码模式切换动画应继续到终态"
    );

    ui.set_mode(0);
    ui.invoke_mode_changed();
    snapshot(app, "layout-qr-generate-restored-light");
    let restored = app.window().take_snapshot().unwrap();
    ui.set_text("https://example.com/qr".into());
    ui.invoke_changed();
    frame(app, "layout-qr-preview-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-qr-preview-light");
    let preview = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&restored, &entering, 252, 100, 830, 680) > 500,
        "二维码预览出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &preview, 252, 100, 830, 680) > 500,
        "二维码预览动画应继续到终态"
    );
    ui.set_text("".into());
    ui.invoke_changed();
    snapshot(app, "layout-qr-restored-light");
}

fn exif(app: &AppWindow) {
    go(app, "image_exif");
    let ui = app.global::<ImageExif>();
    ui.set_loading(false);
    ui.set_busy(false);
    ui.set_saving(false);
    ui.set_has_image(false);
    ui.set_has_result(false);
    ui.set_file_name("".into());
    ui.set_file_info("".into());
    ui.set_file_path("".into());
    ui.set_result_source("".into());
    ui.set_result_copy("".into());
    ui.set_result_removed("".into());
    ui.set_result_path("".into());
    ui.set_message("".into());
    ui.set_rows(model(vec![]));
    ui.set_preview(Default::default());
    snapshot(app, "layout-exif-empty-light");
    let empty = app.window().take_snapshot().unwrap();

    ui.set_preview(checker(16));
    ui.set_has_image(true);
    ui.set_file_name("fixture.png".into());
    ui.set_file_info("PNG · 16 × 16".into());
    ui.set_file_path(r"D:\Workspace\fixture.png".into());
    frame(app, "layout-exif-image-entering", 60);
    let image_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-exif-image-light");
    let image = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&empty, &image_mid, 252, 52, 840, 708) > 500,
        "EXIF 图片预览出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&image_mid, &image, 252, 52, 840, 708) > 500,
        "EXIF 图片预览动画应继续到终态"
    );

    ui.set_has_result(true);
    ui.set_result_source("PNG".into());
    ui.set_result_copy("已复制 3 项".into());
    ui.set_result_removed("已移除 1 项".into());
    ui.set_result_path(r"D:\Workspace\fixture-clean.png".into());
    ui.set_rows(model(vec![
        ExifRow {
            group: "相机".into(),
            label: "型号".into(),
            value: "Example".into(),
            tag: "Model".into(),
        },
        ExifRow {
            group: "图像".into(),
            label: "宽度".into(),
            value: "16".into(),
            tag: "ImageWidth".into(),
        },
    ]));
    ui.set_message("已处理".into());
    frame(app, "layout-exif-result-entering", 60);
    let result_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-exif-result-light");
    let result = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&image, &result_mid, 252, 52, 840, 708) > 200,
        "EXIF 结果区出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&result_mid, &result, 252, 52, 840, 708) > 200,
        "EXIF 结果区动画应继续到终态"
    );
    ui.set_has_image(false);
    ui.set_has_result(false);
    ui.set_rows(model(vec![]));
    ui.set_message("".into());
    snapshot(app, "layout-exif-restored-light");
}

fn image(app: &AppWindow) {
    go(app, "image_convert");
    let batch = app.global::<ImageBatch>();
    batch.set_sessions(model(vec![
        ImageSession::default(),
        ImageSession::default(),
    ]));
    batch.set_options(model(vec![
        ImageOptions::default(),
        ImageOptions::default(),
    ]));
    snapshot(app, "layout-image-convert-light");
    let baseline = app.window().take_snapshot().unwrap();

    let options = batch.get_options();
    options.set_row_data(
        1,
        ImageOptions {
            format: 4,
            ..Default::default()
        },
    );
    frame(app, "layout-image-format-entering", 60);
    let format_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-image-format-light");
    let format = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&baseline, &format_mid, 960, 52, 1264, 708) > 100,
        "图片转换格式选项切换时应出现中间帧"
    );
    assert!(
        changed_pixels(&format_mid, &format, 960, 52, 1264, 708) > 100,
        "图片转换格式选项动画应继续到终态"
    );

    let sessions = batch.get_sessions();
    sessions.set_row_data(
        1,
        ImageSession {
            busy: true,
            ..Default::default()
        },
    );
    frame(app, "layout-image-locked-entering", 60);
    let locked_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-image-locked-light");
    let locked = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&format, &locked_mid, 960, 52, 1264, 708) > 50,
        "图片转换锁定参数区时应出现中间帧"
    );
    assert!(
        changed_pixels(&locked_mid, &locked, 960, 52, 1264, 708) > 50,
        "图片转换锁定参数区动画应继续到终态"
    );
    sessions.set_row_data(1, ImageSession::default());
    options.set_row_data(1, ImageOptions::default());
    snapshot(app, "layout-image-restored-light");
}

fn base64_image(app: &AppWindow) {
    go(app, "base64_image");
    let ui = app.global::<ImageCodec>();
    ui.set_name("".into());
    ui.set_details("".into());
    ui.set_message("".into());
    ui.set_preview(Default::default());
    ui.set_board(Default::default());
    snapshot(app, "layout-base64_image-empty-light");
    let empty = app.window().take_snapshot().unwrap();

    ui.set_preview(checker(16));
    ui.set_board(checker(16));
    ui.set_name("preview.png".into());
    ui.set_details("16 × 16".into());
    ui.set_message("已载入示例图片".into());
    frame(app, "layout-base64_image-preview-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-base64_image-preview-light");
    let preview = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&empty, &entering, 252, 52, 752, 708) > 500,
        "Base64 图片预览出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &preview, 252, 52, 752, 708) > 500,
        "Base64 图片预览动画应继续到终态"
    );
    ui.set_name("".into());
    ui.set_details("".into());
    ui.set_message("".into());
    ui.set_preview(Default::default());
    ui.set_board(Default::default());
    snapshot(app, "layout-base64_image-restored-light");
}

fn hash(app: &AppWindow) {
    go(app, "hash");
    let ui = app.global::<HashTool>();
    ui.set_file_mode(false);
    ui.set_hmac(false);
    ui.set_key("".into());
    ui.set_text("".into());
    ui.set_files(model(vec![]));
    ui.set_expected("".into());
    snapshot(app, "layout-hash-text-light");
    let text = app.window().take_snapshot().unwrap();

    ui.set_hmac(true);
    frame(app, "layout-hash-hmac-entering", 60);
    let hmac_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-hash-hmac-light");
    let hmac = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&text, &hmac_mid, 252, 50, 1264, 360) > 50,
        "哈希 HMAC 密钥字段出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&hmac_mid, &hmac, 252, 50, 1264, 360) > 50,
        "哈希 HMAC 密钥字段动画应继续到终态"
    );
    ui.set_hmac(false);
    snapshot(app, "layout-hash-hmac-closed-light");
    let closed = app.window().take_snapshot().unwrap();

    ui.set_file_mode(true);
    frame(app, "layout-hash-files-entering", 60);
    let files_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-hash-files-light");
    let files = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&closed, &files_mid, 252, 52, 1264, 360) > 500,
        "哈希文本与文件模式切换时应出现中间帧"
    );
    assert!(
        changed_pixels(&files_mid, &files, 252, 52, 1264, 360) > 500,
        "哈希文本与文件模式动画应继续到终态"
    );
    ui.set_file_mode(false);
    ui.set_text("".into());
    snapshot(app, "layout-hash-restored-light");
}

fn ssh(app: &AppWindow) {
    go(app, "ssh_key");
    let ui = app.global::<SshKey>();
    ui.set_algorithm(0);
    ui.set_curve(0);
    ui.set_bits(1);
    ui.set_comment("".into());
    ui.set_passphrase("".into());
    ui.set_confirmation("".into());
    snapshot(app, "layout-ssh-ed25519-light");
    let ed = app.window().take_snapshot().unwrap();

    ui.set_algorithm(1);
    frame(app, "layout-ssh-ecdsa-entering", 60);
    let mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-ssh-ecdsa-light");
    let ecdsa = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&ed, &mid, 252, 90, 570, 520) > 100,
        "SSH 算法条件字段展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&mid, &ecdsa, 252, 90, 570, 520) > 100,
        "SSH 算法条件字段动画应继续到终态"
    );
    ui.set_algorithm(0);
    snapshot(app, "layout-ssh-restored-light");
}

fn uuid(app: &AppWindow) {
    go(app, "uuid");
    let ui = app.global::<UuidTool>();
    ui.set_version(0);
    ui.set_count("8".into());
    ui.set_namespace("".into());
    ui.set_name("".into());
    snapshot(app, "layout-uuid-v4-light");
    let v4 = app.window().take_snapshot().unwrap();

    ui.set_version(1);
    frame(app, "layout-uuid-v5-entering", 60);
    let mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-uuid-v5-light");
    let v5 = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&v4, &mid, 252, 90, 570, 500) > 100,
        "UUID v5 条件字段展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&mid, &v5, 252, 90, 570, 500) > 100,
        "UUID v5 条件字段动画应继续到终态"
    );
    ui.set_version(0);
    snapshot(app, "layout-uuid-restored-light");
}

fn api(app: &AppWindow) {
    go(app, "api");
    let ui = app.global::<ApiWorkbench>();
    api_edit(app, "request-view", "1");
    snapshot(app, "layout-api-headers-light");
    let headers = app.window().take_snapshot().unwrap();

    api_edit(app, "request-view", "2");
    frame(app, "layout-api-request-switching", 60);
    let request_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-api-body-light");
    let body = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&headers, &request_mid, 470, 200, 1264, 390) > 100,
        "API 请求视图切换时应出现中间帧"
    );
    assert!(
        changed_pixels(&request_mid, &body, 470, 200, 1264, 390) > 100,
        "API 请求视图切换动画应继续到终态"
    );

    api_edit(app, "body-mode", "1");
    api_edit(app, "raw-text", r#"{"draft":"layout"}"#);
    snapshot(app, "layout-api-body-raw-light");
    let raw = app.window().take_snapshot().unwrap();
    api_edit(app, "body-mode", "4");
    frame(app, "layout-api-body-switching", 60);
    let body_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-api-body-binary-light");
    let binary = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&raw, &body_mid, 470, 236, 1264, 390) > 30,
        "API 正文类型切换时应出现中间帧"
    );
    assert!(
        changed_pixels(&body_mid, &binary, 470, 236, 1264, 390) > 30,
        "API 正文类型动画应继续到终态"
    );

    api_edit(app, "response-view", "0");
    snapshot(app, "layout-api-response-text-light");
    let response_text = app.window().take_snapshot().unwrap();
    api_edit(app, "response-view", "3");
    frame(app, "layout-api-response-switching", 60);
    let response_mid = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-api-response-image-light");
    let response_image = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&response_text, &response_mid, 470, 400, 1264, 708) > 100,
        "API 响应视图切换时应出现中间帧"
    );
    assert!(
        changed_pixels(&response_mid, &response_image, 470, 400, 1264, 708) > 100,
        "API 响应视图切换动画应继续到终态"
    );
    api_edit(app, "response-view", "0");
    api_edit(app, "request-view", "0");
    api_edit(app, "body-mode", "0");
    api_edit(app, "raw-text", "");
    snapshot(app, "layout-api-tree-shown-light");
    let shown = app.window().take_snapshot().unwrap();

    click(app, 484., 67.);
    frame(app, "layout-api-tree-hiding", 60);
    let hiding = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-api-tree-hidden-light");
    let hidden = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&shown, &hiding, 252, 52, 470, 708) > 500,
        "API 树面板隐藏时应出现中间帧"
    );
    assert!(
        changed_pixels(&hiding, &hidden, 252, 52, 470, 708) > 500,
        "API 树面板隐藏动画应继续到终态"
    );
    click(app, 266., 67.);
    snapshot(app, "layout-api-tree-restored-light");
    let restored = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&hidden, &restored, 252, 52, 470, 708) > 500,
        "API 树面板恢复显示后应回到完整宽度"
    );
    assert!(!ui.get_busy());
}

fn file_share(app: &AppWindow) {
    go(app, "file_share");
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(250));
    clear_file_share_preview(app);
    snapshot(app, "layout-file_share-empty-light");
    let empty = app.window().take_snapshot().unwrap();

    populate_file_share_preview(app, false);
    frame(app, "layout-file_share-filling", 60);
    let filling = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-file_share-filled-light");
    let filled = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&empty, &filling, 252, 60, 1264, 708) > 500,
        "文件共享空状态切换到列表时应出现中间帧"
    );
    assert!(
        changed_pixels(&filling, &filled, 252, 60, 1264, 708) > 500,
        "文件共享列表进入动画应继续到终态"
    );

    clear_file_share_preview(app);
    frame(app, "layout-file_share-clearing", 60);
    let clearing = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-file_share-cleared-light");
    let cleared = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&filled, &clearing, 252, 60, 1264, 708) > 500,
        "文件共享列表切换回空状态时应出现中间帧"
    );
    assert!(
        changed_pixels(&clearing, &cleared, 252, 60, 1264, 708) > 500,
        "文件共享空状态动画应继续到终态"
    );
}

fn open_port(app: &AppWindow) {
    go(app, "open_port");
    let ui = app.global::<OpenPort>();
    ui.set_filter("".into());
    ui.set_message("".into());
    ui.set_busy(false);
    ui.set_closing(false);
    ui.set_tcp(3);
    ui.set_udp(0);
    let row = |id, cells: [&str; 9]| NetworkRow {
        id,
        cells: model(cells.map(SharedString::from).to_vec()),
        can_close: true,
        ..Default::default()
    };
    ui.set_rows(model(vec![
        row(
            0,
            [
                "80",
                "@port.listening",
                "TCP",
                "127.0.0.1",
                "4180",
                "web.exe",
                "LocalWeb",
                "本地静态文件服务",
                r"D:\Tools\web.exe",
            ],
        ),
        row(
            1,
            [
                "443",
                "@port.bound",
                "UDP",
                "::1",
                "3336",
                "test.exe",
                "",
                "",
                r"D:\Tools\test.exe",
            ],
        ),
        row(
            2,
            [
                "8080",
                "@port.listening",
                "TCP",
                "127.0.0.1",
                "12340",
                "preview.exe",
                "Preview",
                "本地预览服务",
                r"D:\Programs\Example\Preview\bin\preview.exe",
            ],
        ),
    ]));
    snapshot(app, "layout-open_port-list-light");
    let list = app.window().take_snapshot().unwrap();

    click(app, 400., 226.);
    frame(app, "layout-open_port-selection-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "layout-open_port-selected-light");
    let selected = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&list, &entering, 252, 600, 1264, 712) > 50,
        "端口选中操作区出现时应出现中间帧"
    );
    assert!(
        changed_pixels(&entering, &selected, 252, 600, 1264, 712) > 50,
        "端口选中操作区动画应继续到终态"
    );
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    language(app, 0);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    move_away(app);

    markdown(app, jobs);
    diff(app, jobs);
    strings(app, jobs);
    units(app);
    transform(app);
    jwt(app, jobs);
    regex(app);
    cron(app, jobs);
    qr(app);
    exif(app);
    image(app);
    base64_image(app);
    hash(app);
    ssh(app);
    uuid(app);
    api(app);
    file_share(app);
    open_port(app);

    // 全页基础图之外，用复杂页面交叉补足繁中、纯黑与紧凑英文布局
    for (locale, theme, pure_black, width, height, appearance) in [
        (
            "zh-TW",
            ThemeMode::Dark,
            true,
            Window::MIN_WIDTH,
            Window::MIN_HEIGHT,
            "black",
        ),
        (
            "en-US",
            ThemeMode::Light,
            false,
            Window::MIN_WIDTH,
            Window::MIN_HEIGHT,
            "light",
        ),
        (
            "zh-CN",
            ThemeMode::Dark,
            false,
            Window::DEFAULT_WIDTH,
            Window::DEFAULT_HEIGHT,
            "dark",
        ),
    ] {
        let index = (0..app.get_languages().row_count())
            .find(|index| language(app, *index as i32) == locale)
            .expect("代表布局的内置语言应存在");
        language(app, index as i32);
        app.set_theme(theme);
        app.set_pure_black(pure_black);
        app.window()
            .set_size(LogicalSize::new(width as f32, height as f32));
        for page in ["api", "file_share", "markdown", "strings"] {
            go(app, page);
            if page == "markdown" {
                super::markdown::populate_markdown_preview(app, jobs, locale == "en-US");
            }
            if page == "file_share" {
                slint::platform::update_timers_and_animations();
                super::file_share::populate_file_share_preview(app, locale == "en-US");
            }
            snapshot(
                app,
                &format!("layout-review-{page}-{locale}-{appearance}-{width}x{height}"),
            );
        }
    }
    language(app, 0);
}
