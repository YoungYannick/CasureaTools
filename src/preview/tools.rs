use super::file_share::{clear_file_share_preview, populate_file_share_preview};
use super::helpers::*;
use super::markdown::populate_markdown_preview;
use super::scroll;
use crate::AppWindow;
use slint::ComponentHandle;
use slint::Model;
use std::{cell::RefCell, rc::Rc};

pub(super) fn realtime_tools(app: &AppWindow, jobs: &crate::tools::Jobs) {
    use crate::{Cron, Diff, EditorBus, HashTool, ImageCodec, Transform};
    let send = |slot: &str, value: &str| {
        app.global::<EditorBus>()
            .invoke_deliver(slot.into(), value.into());
        slint::platform::update_timers_and_animations();
    };
    let edit = |slot: &str, value: &str| {
        send(slot, value);
        settle(jobs);
    };
    let result = |id: &str| {
        app.global::<Transform>()
            .get_items()
            .iter()
            .find(|row| row.id == id)
            .unwrap()
    };
    go(app, "structured_data");
    edit("structured_data", r#"{"ready":true}"#);
    assert!(result("structured_data").output.contains("ready: true"));
    let yaml = (0..100).map(|i| format!("entry{i}:\n  title: 第 {i} 项\n  address: https://example.org/long/path/that/wraps/across/the/editor/viewport/{i}\n")).collect::<String>();
    edit("structured_data-result", &yaml);
    assert!(result("structured_data").output.contains("\"entry99\""));
    snapshot(app, "json-yaml-live");
    scroll::check(app, jobs);
    go(app, "base64_text");
    edit("base64_text", "abc");
    assert_eq!(result("base64_text").output, "YWJj");
    // 比较结果栏首行的实际像素，检查等待输入和后台处理时是否闪空或移位
    let x = editor_panes(app)[1].start as usize + 45;
    let before = frame(app, "base64-result-before", 0);
    let changed = |stage: &str, ms| {
        let after = frame(app, &format!("base64-result-{stage}"), ms);
        changed_pixels(&before, &after, x, 92, x + 110, 117)
    };
    send("base64_text", "abcd");
    assert_eq!(changed("input", 16), 0, "输入后的首帧应保留转换结果");
    assert!(
        changed("busy", 150) == 0 && jobs.busy(),
        "转换期间应保持结果位置和内容"
    );
    settle(jobs);
    assert_eq!(result("base64_text").output, "YWJjZA==");
    assert!(changed("ready", 0) > 0, "计算完成后应显示新结果");
    edit("base64_text-result", "!?");
    assert!(!result("base64_text").error.is_empty());
    assert!(result("base64_text").output.is_empty());
    edit("base64_text-result", "YWJjZA==");
    assert_eq!(result("base64_text").output, "abcd");
    go(app, "hash");
    let hash = app.global::<HashTool>();
    edit("hash-text", "abc");
    let md5 = || hash.get_rows().row_data(0).unwrap().hex;
    assert_eq!(md5(), "900150983cd24fb0d6963f7d28e17f72");
    send("hash-text", "abcd");
    assert!(hash.get_pending() && hash.get_rows().row_count() == 4);
    settle(jobs);
    assert_eq!(md5(), "e2fc714c4727ee9395f324cd2e7f331f");
    go(app, "password");
    let password = app.global::<crate::Password>();
    password.set_shown(true);
    password.invoke_generate();
    settle(jobs);
    assert!(password.get_shown(), "生成密码后不应自动重新遮挡结果");
    assert!(password.get_rows().row_count() > 0);
    let check_drag = |name: &str, from, to, (left, top, right, bottom)| {
        let before = snapshot(app, name);
        drag(app, from, to);
        let after = frame(app, &format!("{name}-dragged"), 0);
        assert_eq!(
            changed_pixels(&before, &after, left, top, right, bottom),
            0,
            "{name} 结果不应被拖拽选中"
        );
    };
    check_drag(
        "password-generated",
        (630., 108.),
        (850., 108.),
        (620, 90, 900, 130),
    );
    go(app, "uuid");
    let uuid = app.global::<crate::UuidTool>();
    uuid.invoke_generate();
    settle(jobs);
    assert!(uuid.get_rows().row_count() > 0);
    check_drag(
        "uuid-generated",
        (630., 108.),
        (850., 108.),
        (620, 90, 900, 130),
    );
    go(app, "base64_image");
    let image = app.global::<ImageCodec>();
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    edit("base64_image-text", png);
    assert_eq!(image.get_preview().size().width, 1);
    image.set_uri(false);
    image.invoke_encode();
    assert_eq!(image.get_text(), png);
    settle(jobs);
    assert_eq!(image.get_text(), png.split_once(',').unwrap().1);
    send("base64_image-text", "!?");
    assert_eq!(image.get_preview().size().width, 1);
    settle(jobs);
    assert_eq!(image.get_preview().size().width, 0);
    assert_eq!(image.get_text(), "!?");
    go(app, "diff");
    edit("diff-left", "alpha\nbeta\ngamma\n");
    edit("diff-right", "alpha\nBeta\ngamma\ndelta\n");
    let diff = app.global::<Diff>();
    assert_eq!((diff.get_modified(), diff.get_added()), (1, 1));
    snapshot(app, "diff-live");
    send("diff-right", "alpha\nbeta\ngamma\n");
    assert!(diff.get_ready());
    assert_eq!((diff.get_modified(), diff.get_added()), (1, 1));
    settle(jobs);
    assert!(diff.get_ready() && diff.get_marks().row_count() == 0);
    go(app, "cron");
    let cron = app.global::<Cron>();
    let check_empty = |stage: &str| {
        assert_eq!(cron.get_expression(), "", "{stage}应保持表达式为空");
        assert_eq!(cron.get_parts().row_count(), 5);
        assert!(
            cron.get_parts().iter().all(|part| part.as_str() == "*"),
            "{stage}应保留可直接编辑的默认规则"
        );
    };
    check_empty("首次打开");
    assert_eq!(cron.get_times().row_count(), 0);
    settle(jobs);
    cron.set_expression("30 1 * * *".into());
    cron.invoke_update(true);
    settle(jobs);
    assert_eq!(cron.get_times().row_count(), 5);
    assert_eq!(cron.get_times().row_data(0).unwrap().time, "01:30:00");
    cron.set_expression("30 1".into());
    cron.invoke_update(true);
    settle(jobs);
    assert_eq!(cron.get_times().row_count(), 0);
    assert!(!cron.get_issue().is_empty());
    cron.invoke_clear();
    settle(jobs);
    check_empty("清空后");
    go(app, "timestamp");
    check_drag(
        "timestamp-drag-before",
        (470., 254.),
        (580., 254.),
        (460, 240, 600, 270),
    );
    let timestamp = app.global::<crate::Timestamp>();
    let zone = timestamp.get_zone();
    let offset = timestamp.get_offset();
    let millis = timestamp.get_millis();
    for invalid in ["", "+24:00"] {
        timestamp.set_zone(2);
        timestamp.set_offset(invalid.into());
        timestamp.invoke_update(crate::TimestampAction::Options);
        assert_eq!(timestamp.get_issue(), "timestamp.invalid_offset");
        timestamp.invoke_update(crate::TimestampAction::Clear);
        assert_eq!(timestamp.get_issue(), "", "清空后应复位时差校验错误");
        assert_eq!(timestamp.get_stamp(), "");
        assert_eq!(timestamp.get_date(), "");
        assert_eq!(timestamp.get_seconds(), "");
        assert_eq!(timestamp.get_milliseconds(), "");
        assert_eq!(timestamp.get_local_date(), "");
        assert_eq!(timestamp.get_utc_date(), "");
        assert_eq!(timestamp.get_custom_date(), "");
    }
    timestamp.set_zone(zone);
    timestamp.set_offset(offset);
    timestamp.set_millis(millis);
    timestamp.invoke_update(crate::TimestampAction::Now);
    assert_eq!(timestamp.get_issue(), "");
}

pub(super) fn render_tools(app: &AppWindow, variant: &str, jobs: &crate::tools::Jobs) {
    for group in app.get_groups().iter() {
        for page in group.pages.iter() {
            assert_eq!(page.group_key, group.title_key);
            let name = format!("{}-{variant}", page.id);
            let window_info = page.id == "window_info";
            let file_share = page.id == "file_share";
            let connections = page.id == "connections";
            let markdown = page.id == "markdown";
            app.set_page(page);
            if connections {
                settle(jobs);
            }
            if file_share {
                // 先让切换页面触发的刷新跑完，避免示例状态被真实空配置覆盖
                advance(250);
                populate_file_share_preview(app, variant.starts_with("en"));
            }
            if markdown {
                populate_markdown_preview(app, jobs, variant.starts_with("en"));
            }
            if window_info {
                let row = |key: &str, value: &str| crate::WindowInfoRow {
                    key: key.into(),
                    value: value.into(),
                };
                let inspector = app.global::<crate::WindowInspector>();
                inspector.set_window_rows(crate::tools::model(vec![
                    row("window_info.handle", "0x000305F6"),
                    row("window_info.title", "Example Editor"),
                    row("window_info.class", "EditorWindow"),
                    row("window_info.class_atom", "0xC094"),
                    row(
                        "window_info.style",
                        "WS_CLIPCHILDREN|WS_CLIPSIBLINGS|WS_VISIBLE|WS_CAPTION (0x16CF0000)",
                    ),
                    row("window_info.ex_style", "WS_EX_CONTROLPARENT (0x00010000)"),
                    row("window_info.window_id", ""),
                    row("window_info.thread_id", "7124"),
                ]));
                inspector.set_parent_rows(crate::tools::model(vec![
                    row("window_info.parent_handle", "[3082744][65548]"),
                    row("window_info.parent_title", "[ChatGPT][Desktop]"),
                    row("window_info.parent_class", "[Chrome_WidgetWin_1][#32769]"),
                ]));
                inspector.set_process_rows(crate::tools::model(vec![
                    row("window_info.process_id", "3408"),
                    row("window_info.process_name", "ExampleEditor.exe"),
                    row(
                        "window_info.process_path",
                        r"D:\Apps\ExampleEditor\ExampleEditor.exe",
                    ),
                ]));
                inspector.set_module_rows(crate::tools::model(vec![
                    row("window_info.instance_handle", "0x00007FF6A2C00000"),
                    row("window_info.module_name", "EditorUI.dll"),
                    row(
                        "window_info.module_path",
                        r"D:\Apps\ExampleEditor\EditorUI.dll",
                    ),
                ]));
                inspector.set_has_selection(true);
            }
            snapshot(app, &name);
            if file_share {
                if variant == "zh-light" {
                    check_file_share(app);
                }
                clear_file_share_preview(app);
            }
            if markdown && variant == "zh-light" {
                let state = app.global::<crate::MarkdownTool>();
                state.set_view(2);
                frame(app, "markdown-preview-zh-light", 160);
                state.set_view(0);
            }
            if window_info {
                let inspector = app.global::<crate::WindowInspector>();
                inspector.invoke_cancel_or_clear();
                assert!(!inspector.get_has_selection());
                assert_eq!(inspector.get_message(), "");
                assert!(
                    inspector
                        .get_window_rows()
                        .iter()
                        .all(|row| row.value.is_empty())
                );
            }
        }
    }
}

fn check_file_share(app: &AppWindow) {
    let state = app.global::<crate::FileShare>();
    let neutral = || move_pointer(app, 760., 300.);
    click(app, 370., 530.);
    // 先推进菜单入场，避免在透明首帧统计文字像素
    let opened = snapshot(app, "file_share-log-method-menu-zh-light");
    assert!(
        dark_pixels(&opened, 274, 538, 370, 568) > 40,
        "请求方式下拉应显示可见的选项文字"
    );
    super::file_share::check_log_filter_keyboard(app, &opened);
    click(app, 300., 512.);
    assert_eq!(
        state.get_log_method(),
        "GET",
        "点击请求方式选项后应切换筛选值"
    );
    // 筛选回调刷新真实配置，先等旧菜单与空态布局结束再安装样例
    advance(250);
    populate_file_share_preview(app, false);
    // 等样例布局完成，连同菜单入场仍早于 500ms 的服务刷新
    let before_status_menu = frame(app, "file_share-log-before-status-zh-light", 150);
    click(app, 490., 530.);
    let opened_status_menu = snapshot(app, "file_share-log-status-menu-zh-light");
    assert!(
        changed_pixels(&before_status_menu, &opened_status_menu, 406, 538, 526, 700) > 200,
        "状态码菜单应覆盖下方日志区域"
    );
    assert!(
        dark_pixels(&opened_status_menu, 406, 538, 490, 568) > 40,
        "状态码下拉应显示可见的选项文字"
    );
    click(app, 430., 512.);
    assert_eq!(
        state.get_log_status(),
        "200",
        "点击状态码选项后应切换筛选值"
    );
    populate_file_share_preview(app, false);
    let check_resize = |part: &str, label: &str, from, to, (left, top, right, split, bottom)| {
        neutral();
        let before = frame(app, &format!("file_share-{part}-before-resize-zh-light"), 0);
        drag(app, from, to);
        neutral();
        let after = frame(app, &format!("file_share-{part}-resized-zh-light"), 0);
        assert!(
            changed_pixels(&before, &after, left, top, right, split) > 20,
            "拖动{label}列宽后表头应同步变宽"
        );
        assert!(
            changed_pixels(&before, &after, left, split, right, bottom) > 20,
            "拖动{label}列宽后数据行应与表头同步"
        );
    };
    check_resize(
        "share",
        "共享项目",
        (569., 106.),
        (629., 106.),
        (540, 90, 700, 121, 173),
    );
    check_resize(
        "log",
        "日志",
        (347., 562.),
        (407., 562.),
        (340, 550, 430, 576, 660),
    );
    state.set_status(1);
    state.set_active_downloads(0);
    let border = [0x89, 0x89, 0x89, 0xff];
    let white = [0xfc, 0xfc, 0xfc, 0xff];
    for (part, label, x, y, edge, background) in [
        ("log", "请求日志", 800, 625, 658, 650),
        ("transfer", "传输列表", 300, 405, 445, 445),
    ] {
        hover(app, x as f32, y as f32);
        let tip = frame(app, &format!("file_share-{part}-tip-zh-light"), 0);
        assert_eq!(
            pixel(&tip, x, edge),
            border,
            "{label}悬浮片刻后应显示单个白色气泡"
        );
        assert_eq!(
            pixel(&tip, x + 10, edge),
            white,
            "{label}悬浮气泡应保持白色背景"
        );
        assert_eq!(
            pixel(&tip, x - 5, background),
            white,
            "{label}悬浮提示不应露出内置 ToolTipImpl 的浅灰底板"
        );
        neutral();
    }
    check_resize(
        "transfer",
        "传输列表",
        (724., 366.),
        (784., 366.),
        (700, 350, 900, 380, 432),
    );
    state.set_status(2);
    state.set_active_downloads(2);

    state.set_edit_name("项目资料".into());
    state.set_edit_path(r"D:\Workspace\Shared\项目资料".into());
    state.set_edit_kind("文件夹".into());
    state.set_edit_error("".into());
    state.set_edit_can_upload(true);
    state.set_edit_upload_enabled(true);
    state.set_edit_enabled(true);
    state.set_edit_open(true);
    let modal = snapshot(app, "file_share-edit-zh-light");
    assert_eq!(
        pixel(&modal, 100, 4),
        [0xf8, 0xf8, 0xf8, 0xff],
        "侧栏不应被遮罩覆盖"
    );
    assert_eq!(
        pixel(&modal, 240, 4),
        [0xed, 0xed, 0xed, 0xff],
        "遮罩应覆盖右侧边距"
    );
    assert_eq!(
        pixel(&modal, 1276, 716),
        [0xed, 0xed, 0xed, 0xff],
        "遮罩应覆盖右下角"
    );
    assert!(state.get_allow_external());
    move_pointer(app, 907., 26.);
    let after_hover = frame(app, "file_share-edit-hover-zh-light", 0);
    assert_eq!(
        changed_pixels(&modal, &after_hover, 890, 12, 1010, 40),
        0,
        "模态框出现后不应触发后方控件悬浮"
    );
    click(app, 907., 26.);
    assert!(
        state.get_allow_external(),
        "模态框出现后不应触发后方控件点击"
    );
    state.set_edit_open(false);
    let mask = |stage: &str, ms| {
        pixel(
            &frame(app, &format!("file_share-edit-{stage}-zh-light"), ms),
            240,
            4,
        )
    };
    let closing_mask = mask("closing", 60)[0];
    assert!(
        closing_mask > 0xed && closing_mask < 0xff,
        "模态框关闭时应先播放退场动画"
    );
    state.set_edit_open(true);
    assert_eq!(
        mask("reopened", 150),
        [0xed, 0xed, 0xed, 0xff],
        "模态框退场期间重新打开应取消卸载并恢复遮罩"
    );
    state.set_edit_open(false);
    assert_eq!(
        mask("unmounted", 150),
        [0xff, 0xff, 0xff, 0xff],
        "模态框卸载后不应残留遮罩"
    );
    neutral();
    state.set_status(0);
    state.set_active_downloads(0);
    state.set_edit_open(false);
    state.set_edit_can_upload(false);
    state.set_edit_upload_enabled(false);
    state.set_edit_enabled(false);
    state.set_upload_enabled(true);
    state.set_upload_allowed_text("192.168.1.0/24\nfd12::/64".into());
    state.set_upload_max_mib_text("1024".into());
    state.set_upload_concurrency_text("3".into());
    state.set_upload_error("".into());
    state.set_upload_open(true);
    snapshot(app, "file_share-upload-zh-light");
    state.set_upload_open(false);
    state.set_log_detail_open(true);
    snapshot(app, "file_share-log-detail-zh-light");
    state.set_status(1);
    state.set_active_downloads(0);
    move_pointer(app, 700., 423.);
    assert_eq!(
        pixel(
            &frame(app, "file_share-log-detail-waiting-zh-light", 0),
            700,
            450
        ),
        white,
        "详细日志字段悬浮后不应立即显示提示"
    );
    advance(500);
    let tip = frame(app, "file_share-log-detail-tip-zh-light", 150);
    assert_eq!(
        pixel(&tip, 690, 440),
        white,
        "详细日志字段悬浮时不应露出内置 ToolTipImpl 的浅灰底板"
    );
    assert_eq!(
        pixel(&tip, 700, 450),
        border,
        "详细日志字段悬浮片刻后应显示单个白色气泡"
    );
    neutral();
    state.set_status(2);
    state.set_active_downloads(2);
    let copied = Rc::new(RefCell::new(String::new()));
    app.global::<crate::Tools>().on_copy({
        let copied = copied.clone();
        move |value| {
            *copied.borrow_mut() = value.to_string();
            true
        }
    });
    click(app, 650., 214.);
    assert_eq!(*copied.borrow(), "req-1");
    app.global::<crate::Tools>().on_copy(|_| true);
    let detail_model = Rc::new(slint::VecModel::from(
        state.get_log_detail_rows().iter().collect::<Vec<_>>(),
    ));
    let detail_observer = Rc::downgrade(&detail_model);
    state.set_log_detail_rows(detail_model.clone().into());
    drop(detail_model);
    let detail_text = state.get_log_detail_text();
    assert!(!detail_text.is_empty());
    let log_count = state.get_request_logs().row_count();
    state.set_status(0);
    state.set_active_downloads(0);
    state.invoke_action("log-detail-close".into());
    frame(app, "file_share-log-detail-closing-zh-light", 60);
    assert_eq!(state.get_log_detail_text(), detail_text);
    assert!(detail_observer.upgrade().is_some());
    state.set_log_detail_open(true);
    frame(app, "file_share-log-detail-reopened-zh-light", 150);
    assert_eq!(state.get_log_detail_text(), detail_text);
    assert!(detail_observer.upgrade().is_some());
    state.invoke_action("log-detail-close".into());
    frame(app, "file_share-log-detail-unmounted-zh-light", 150);
    assert!(state.get_log_detail_text().is_empty());
    assert_eq!(state.get_log_detail_rows().row_count(), 0);
    assert!(
        detail_observer.upgrade().is_none(),
        "退场卸载后应释放全局详情模型与视图对旧模型的引用"
    );
    assert_eq!(state.get_request_logs().row_count(), log_count);
    state.set_endpoint_rows(crate::tools::model(vec![]));
    state.set_transfers(crate::tools::model(vec![]));
    state.set_visitors(0);
    state.set_message("".into());
    snapshot(app, "file_share-stopped-zh-light");
}
