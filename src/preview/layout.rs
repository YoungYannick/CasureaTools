use super::file_share::{clear_file_share_preview, populate_file_share_preview};
use super::helpers::*;
use crate::services::config::Window;
use crate::{
    ApiWorkbench, AppWindow, Cron, EditorBus, ExifRow, Gzip, HashTool, ImageBatch, ImageCodec,
    ImageExif, ImageOptions, ImageSession, Jwt, Lorem, MarkdownTool, NetworkRow, OpenPort, QrCode,
    Radix, Regex, RegexMatch, SshKey, Strings, Subnet, ThemeMode, Timestamp, Transform,
    TransformResult, Units, UuidTool, tools::model,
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
    let split = snapshot(app, "layout-markdown-split-light");

    click(app, 979., 24.);
    assert_eq!(md.get_view(), 2);
    let preview = transition(
        app,
        &split,
        [252, 92, 1264, 708],
        500,
        "Markdown 切换到仅预览",
        [
            "layout-markdown-preview-entering",
            "layout-markdown-preview-light",
        ],
    );

    click(app, 803., 24.);
    assert_eq!(md.get_view(), 1);
    transition(
        app,
        &preview,
        [252, 92, 1264, 708],
        500,
        "Markdown 切换到仅编辑",
        [
            "layout-markdown-edit-entering",
            "layout-markdown-edit-light",
        ],
    );

    click(app, 891., 24.);
    assert_eq!(md.get_view(), 0);
    let restored = snapshot(app, "layout-markdown-split-restored-light");

    click(app, 260., 68.);
    let open = transition(
        app,
        &restored,
        [252, 90, 1264, 132],
        100,
        "Markdown 格式栏展开",
        [
            "layout-markdown-toolbar-opening",
            "layout-markdown-toolbar-open-light",
        ],
    );
    click(app, 260., 68.);
    transition(
        app,
        &open,
        [252, 90, 1264, 132],
        100,
        "Markdown 格式栏收起",
        [
            "layout-markdown-toolbar-closing",
            "layout-markdown-toolbar-closed-light",
        ],
    );
}

fn diff(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "diff");
    app.global::<EditorBus>()
        .invoke_deliver("diff-left".into(), "alpha\nbeta\ngamma\n".into());
    app.global::<EditorBus>()
        .invoke_deliver("diff-right".into(), "alpha\nBeta\ngamma\ndelta\n".into());
    settle(jobs);
    let ready = snapshot(app, "layout-diff-ready-light");

    click(app, 1230., 22.);
    let expanded = transition(
        app,
        &ready,
        [252, 52, 1264, 360],
        500,
        "文本对比展开",
        ["layout-diff-expanding", "layout-diff-expanded-light"],
    );

    click(app, 1230., 22.);
    transition(
        app,
        &expanded,
        [252, 52, 1264, 360],
        500,
        "文本对比收起",
        ["layout-diff-collapsing", "layout-diff-restored-light"],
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
    let closed = snapshot(app, "layout-strings-closed-light");

    click(app, 1237., 25.);
    let open = transition(
        app,
        &closed,
        [252, 400, 1264, 708],
        500,
        "字符串统计区展开",
        [
            "layout-strings-statistics-opening",
            "layout-strings-statistics-open-light",
        ],
    );

    click(app, 1237., 25.);
    transition(
        app,
        &open,
        [252, 400, 1264, 708],
        500,
        "字符串统计区收起",
        [
            "layout-strings-statistics-closing",
            "layout-strings-statistics-closed-light",
        ],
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
    let empty = snapshot(app, "layout-units-empty-light");

    ui.set_value("1".into());
    ui.invoke_changed();
    let result = transition(
        app,
        &empty,
        [252, 52, 1264, 708],
        500,
        "单位换算结果显示",
        ["layout-units-result-entering", "layout-units-result-light"],
    );

    ui.set_value("-1".into());
    ui.invoke_changed();
    let error = transition(
        app,
        &result,
        [252, 52, 1264, 190],
        20,
        "单位换算错误行出现",
        ["layout-units-error-entering", "layout-units-error-light"],
    );

    ui.set_group(2);
    ui.set_value("16".into());
    ui.set_unit(0);
    ui.invoke_changed();
    transition(
        app,
        &error,
        [252, 52, 1264, 708],
        500,
        "单位换算切换 CSS 分组",
        ["layout-units-css-entering", "layout-units-css-light"],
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
    let closed = snapshot(app, "layout-transform-status-closed-light");

    item.status = "已转换 4 字节".into();
    items.set_row_data(index, item.clone());
    transition(
        app,
        &closed,
        [252, 640, 1264, 712],
        5,
        "转换状态行出现",
        [
            "layout-transform-status-opening",
            "layout-transform-status-open-light",
        ],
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
    let decoded = snapshot(app, "layout-jwt-decoded-light");

    ui.invoke_clear();
    let cleared = transition(
        app,
        &decoded,
        [1080, 4, 1264, 40],
        20,
        "JWT 解码与重新编码按钮互换",
        ["layout-jwt-button-switching", "layout-jwt-cleared-light"],
    );

    ui.set_error(crate::tools::tr(app, "jwt.empty_token"));
    transition(
        app,
        &cleared,
        [252, 660, 1264, 712],
        5,
        "JWT 错误行出现",
        ["layout-jwt-error-entering", "layout-jwt-error-light"],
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
    let empty = snapshot(app, "layout-regex-empty-light");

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
    let filled = transition(
        app,
        &empty,
        [252, 360, 1264, 676],
        100,
        "正则匹配列表出现",
        [
            "layout-regex-matches-entering",
            "layout-regex-matches-light",
        ],
    );

    ui.set_error("正则表达式缺少右括号".into());
    transition(
        app,
        &filled,
        [252, 660, 1264, 712],
        5,
        "正则错误行出现",
        ["layout-regex-error-entering", "layout-regex-error-light"],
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
    let baseline = snapshot(app, "layout-cron-mode-light");

    ui.invoke_select_mode(1);
    transition(
        app,
        &baseline,
        [380, 240, 1010, 460],
        50,
        "Cron 模式输入行出现",
        [
            "layout-cron-mode-entering",
            "layout-cron-mode-expanded-light",
        ],
    );
    settle(jobs);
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
    let generate = snapshot(app, "layout-qr-generate-empty-light");

    ui.set_mode(1);
    ui.invoke_mode_changed();
    transition(
        app,
        &generate,
        [252, 90, 1264, 680],
        500,
        "二维码切换识别模式",
        [
            "layout-qr-mode-switching",
            "layout-qr-recognize-empty-light",
        ],
    );

    ui.set_mode(0);
    ui.invoke_mode_changed();
    let restored = snapshot(app, "layout-qr-generate-restored-light");
    ui.set_text("https://example.com/qr".into());
    ui.invoke_changed();
    transition(
        app,
        &restored,
        [252, 100, 830, 680],
        500,
        "二维码预览出现",
        ["layout-qr-preview-entering", "layout-qr-preview-light"],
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
    let empty = snapshot(app, "layout-exif-empty-light");

    ui.set_preview(checker(16));
    ui.set_has_image(true);
    ui.set_file_name("fixture.png".into());
    ui.set_file_info("PNG · 16 × 16".into());
    ui.set_file_path(r"D:\Workspace\fixture.png".into());
    let image = transition(
        app,
        &empty,
        [252, 52, 840, 708],
        500,
        "EXIF 图片预览出现",
        ["layout-exif-image-entering", "layout-exif-image-light"],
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
    transition(
        app,
        &image,
        [252, 52, 840, 708],
        200,
        "EXIF 结果区出现",
        ["layout-exif-result-entering", "layout-exif-result-light"],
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
    let baseline = snapshot(app, "layout-image-convert-light");

    let options = batch.get_options();
    options.set_row_data(
        1,
        ImageOptions {
            format: 4,
            ..Default::default()
        },
    );
    let format = transition(
        app,
        &baseline,
        [960, 52, 1264, 708],
        100,
        "图片转换格式选项切换",
        ["layout-image-format-entering", "layout-image-format-light"],
    );

    let sessions = batch.get_sessions();
    sessions.set_row_data(
        1,
        ImageSession {
            busy: true,
            ..Default::default()
        },
    );
    transition(
        app,
        &format,
        [960, 52, 1264, 708],
        50,
        "图片转换锁定参数区",
        ["layout-image-locked-entering", "layout-image-locked-light"],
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
    let empty = snapshot(app, "layout-base64_image-empty-light");

    ui.set_preview(checker(16));
    ui.set_board(checker(16));
    ui.set_name("preview.png".into());
    ui.set_details("16 × 16".into());
    ui.set_message("已载入示例图片".into());
    transition(
        app,
        &empty,
        [252, 52, 752, 708],
        500,
        "Base64 图片预览出现",
        [
            "layout-base64_image-preview-entering",
            "layout-base64_image-preview-light",
        ],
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
    let text = snapshot(app, "layout-hash-text-light");

    ui.set_hmac(true);
    transition(
        app,
        &text,
        [252, 50, 1264, 360],
        50,
        "哈希 HMAC 密钥字段出现",
        ["layout-hash-hmac-entering", "layout-hash-hmac-light"],
    );
    ui.set_hmac(false);
    let closed = snapshot(app, "layout-hash-hmac-closed-light");

    ui.set_file_mode(true);
    transition(
        app,
        &closed,
        [252, 52, 1264, 360],
        500,
        "哈希文本与文件模式切换",
        ["layout-hash-files-entering", "layout-hash-files-light"],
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
    let ed = snapshot(app, "layout-ssh-ed25519-light");

    ui.set_algorithm(1);
    transition(
        app,
        &ed,
        [252, 90, 570, 520],
        100,
        "SSH 算法条件字段展开",
        ["layout-ssh-ecdsa-entering", "layout-ssh-ecdsa-light"],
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
    let v4 = snapshot(app, "layout-uuid-v4-light");

    ui.set_version(1);
    transition(
        app,
        &v4,
        [252, 90, 570, 500],
        100,
        "UUID v5 条件字段展开",
        ["layout-uuid-v5-entering", "layout-uuid-v5-light"],
    );
    ui.set_version(0);
    snapshot(app, "layout-uuid-restored-light");
}

fn api(app: &AppWindow) {
    go(app, "api");
    let ui = app.global::<ApiWorkbench>();
    api_edit(app, "request-view", "1");
    let headers = snapshot(app, "layout-api-headers-light");

    api_edit(app, "request-view", "2");
    transition(
        app,
        &headers,
        [470, 200, 1264, 390],
        100,
        "API 请求视图切换",
        ["layout-api-request-switching", "layout-api-body-light"],
    );

    api_edit(app, "body-mode", "1");
    api_edit(app, "raw-text", r#"{"draft":"layout"}"#);
    let raw = snapshot(app, "layout-api-body-raw-light");
    api_edit(app, "body-mode", "4");
    transition(
        app,
        &raw,
        [470, 236, 1264, 390],
        30,
        "API 正文类型切换",
        ["layout-api-body-switching", "layout-api-body-binary-light"],
    );

    api_edit(app, "response-view", "0");
    let response_text = snapshot(app, "layout-api-response-text-light");
    api_edit(app, "response-view", "3");
    transition(
        app,
        &response_text,
        [470, 400, 1264, 708],
        100,
        "API 响应视图切换",
        [
            "layout-api-response-switching",
            "layout-api-response-image-light",
        ],
    );
    api_edit(app, "response-view", "0");
    api_edit(app, "request-view", "0");
    api_edit(app, "body-mode", "0");
    api_edit(app, "raw-text", "");
    let shown = snapshot(app, "layout-api-tree-shown-light");

    click(app, 484., 67.);
    let hidden = transition(
        app,
        &shown,
        [252, 52, 470, 708],
        500,
        "API 树面板隐藏",
        ["layout-api-tree-hiding", "layout-api-tree-hidden-light"],
    );
    click(app, 266., 67.);
    let restored = snapshot(app, "layout-api-tree-restored-light");
    assert!(
        changed_pixels(&hidden, &restored, 252, 52, 470, 708) > 500,
        "API 树面板恢复显示后应回到完整宽度"
    );
    assert!(!ui.get_busy());
}

fn file_share(app: &AppWindow) {
    go(app, "file_share");
    advance(250);
    clear_file_share_preview(app);
    let empty = snapshot(app, "layout-file_share-empty-light");

    populate_file_share_preview(app, false);
    let filled = transition(
        app,
        &empty,
        [252, 60, 1264, 708],
        500,
        "文件共享空状态切换到列表",
        [
            "layout-file_share-filling",
            "layout-file_share-filled-light",
        ],
    );

    clear_file_share_preview(app);
    transition(
        app,
        &filled,
        [252, 60, 1264, 708],
        500,
        "文件共享列表切换回空状态",
        [
            "layout-file_share-clearing",
            "layout-file_share-cleared-light",
        ],
    );
}

fn open_port(app: &AppWindow) {
    go(app, "open_port");
    let ui = app.global::<OpenPort>();
    ui.set_mode(0);
    ui.invoke_mode_changed(0);
    ui.set_filter("".into());
    ui.set_message("".into());
    ui.set_busy(false);
    ui.set_closing(false);
    ui.set_tcp(3);
    ui.set_udp(0);
    let listening = crate::tools::tr(app, "port.listening");
    let bound = crate::tools::tr(app, "port.bound");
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
                listening.as_str(),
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
                bound.as_str(),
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
                listening.as_str(),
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
    let list = snapshot(app, "layout-open_port-list-light");

    click(app, 400., 226.);
    move_away(app);
    transition(
        app,
        &list,
        [252, 600, 1264, 712],
        50,
        "端口选中操作区出现",
        [
            "layout-open_port-selection-entering",
            "layout-open_port-selected-light",
        ],
    );
}

fn bottom_hints(app: &AppWindow) {
    go(app, "gzip");
    let gzip = app.global::<Gzip>();
    gzip.invoke_reset();
    let gzip_closed = snapshot(app, "layout-gzip-hint-closed-light");
    gzip.set_plain_bytes("12".into());
    gzip.set_gzip_bytes("34".into());
    gzip.set_base64_chars("48".into());
    gzip.set_ratio("25.0%".into());
    gzip.set_has_result(true);
    let gzip_stats = transition(
        app,
        &gzip_closed,
        [252, 80, 1264, 712],
        200,
        "GZip 统计行出现",
        ["layout-gzip-stats-entering", "layout-gzip-stats-light"],
    );
    gzip.set_error("解压失败".into());
    let gzip_error = transition(
        app,
        &gzip_stats,
        [252, 80, 1264, 712],
        200,
        "GZip 错误行出现",
        ["layout-gzip-error-entering", "layout-gzip-error-light"],
    );
    gzip.set_error("".into());
    gzip.set_has_result(false);
    transition(
        app,
        &gzip_error,
        [252, 80, 1264, 712],
        200,
        "GZip 底部提示收起",
        ["layout-gzip-hint-closing", "layout-gzip-hint-closed-light"],
    );

    go(app, "lorem");
    let lorem = app.global::<Lorem>();
    lorem.invoke_clear();
    let lorem_closed = snapshot(app, "layout-lorem-hint-closed-light");
    lorem.set_error("生成失败".into());
    let lorem_error = transition(
        app,
        &lorem_closed,
        [252, 80, 1264, 712],
        200,
        "乱数假文错误提示出现",
        ["layout-lorem-error-entering", "layout-lorem-error-light"],
    );
    lorem.set_error("".into());
    let lorem_restored = transition(
        app,
        &lorem_error,
        [252, 80, 1264, 712],
        200,
        "乱数假文错误提示收起",
        [
            "layout-lorem-hint-closing",
            "layout-lorem-hint-restored-light",
        ],
    );
    lorem.set_stale(true);
    let lorem_stale = transition(
        app,
        &lorem_restored,
        [252, 80, 1264, 712],
        200,
        "乱数假文过期提示出现",
        ["layout-lorem-stale-entering", "layout-lorem-stale-light"],
    );
    lorem.invoke_clear();
    transition(
        app,
        &lorem_stale,
        [252, 80, 1264, 712],
        200,
        "乱数假文过期提示收起",
        [
            "layout-lorem-stale-closing",
            "layout-lorem-hint-restored-light",
        ],
    );

    go(app, "radix");
    let radix = app.global::<Radix>();
    radix.set_input("".into());
    radix.invoke_convert();
    let radix_closed = snapshot(app, "layout-radix-hint-closed-light");
    radix.set_issue("仅支持当前进制的有效数字".into());
    let radix_error = transition(
        app,
        &radix_closed,
        [252, 50, 1264, 260],
        100,
        "进制转换错误提示出现",
        ["layout-radix-error-entering", "layout-radix-error-light"],
    );
    radix.set_issue("".into());
    transition(
        app,
        &radix_error,
        [252, 50, 1264, 260],
        100,
        "进制转换错误提示收起",
        [
            "layout-radix-error-closing",
            "layout-radix-hint-closed-light",
        ],
    );

    go(app, "timestamp");
    let timestamp = app.global::<Timestamp>();
    timestamp.set_issue("".into());
    let timestamp_closed = snapshot(app, "layout-timestamp-hint-closed-light");
    timestamp.set_issue("timestamp.invalid_offset".into());
    let timestamp_error = transition(
        app,
        &timestamp_closed,
        [252, 50, 1264, 260],
        100,
        "时间戳错误提示出现",
        [
            "layout-timestamp-error-entering",
            "layout-timestamp-error-light",
        ],
    );
    timestamp.set_issue("".into());
    transition(
        app,
        &timestamp_error,
        [252, 50, 1264, 260],
        100,
        "时间戳错误提示收起",
        [
            "layout-timestamp-error-closing",
            "layout-timestamp-hint-closed-light",
        ],
    );

    go(app, "subnet");
    let subnet = app.global::<Subnet>();
    subnet.set_error("".into());
    let subnet_closed = snapshot(app, "layout-subnet-hint-closed-light");
    subnet.set_error("子网前缀超出范围".into());
    let subnet_error = transition(
        app,
        &subnet_closed,
        [252, 50, 1264, 240],
        100,
        "子网错误提示出现",
        ["layout-subnet-error-entering", "layout-subnet-error-light"],
    );
    subnet.set_error("".into());
    transition(
        app,
        &subnet_error,
        [252, 50, 1264, 240],
        100,
        "子网错误提示收起",
        [
            "layout-subnet-error-closing",
            "layout-subnet-hint-closed-light",
        ],
    );

    go(app, "file_share");
    advance(250);
    clear_file_share_preview(app);
    let state = app.global::<crate::FileShare>();
    state.set_message("".into());
    let share_closed = snapshot(app, "layout-file_share-message-closed-light");
    state.set_message("端口无效".into());
    let share_message = transition(
        app,
        &share_closed,
        [252, 60, 1264, 708],
        200,
        "文件共享底部提示出现",
        [
            "layout-file_share-message-entering",
            "layout-file_share-message-light",
        ],
    );
    state.set_message("".into());
    transition(
        app,
        &share_message,
        [252, 60, 1264, 708],
        200,
        "文件共享底部提示收起",
        [
            "layout-file_share-message-closing",
            "layout-file_share-message-closed-light",
        ],
    );
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    light_layout(app);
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
    bottom_hints(app);

    // 用复杂页面交叉检查三种语言、主题和两种窗口尺寸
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
        (0..app.get_languages().row_count())
            .find(|index| language(app, *index as i32) == locale)
            .expect("代表布局的内置语言应存在");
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
