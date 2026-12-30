use super::file_share::{clear_file_share_preview, populate_file_share_preview};
use super::helpers::*;
use super::markdown::populate_markdown_preview;
use super::scroll;
use crate::AppWindow;
use slint::ComponentHandle;
use slint::Model;
use slint::platform::WindowEvent;
use std::time::Duration;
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
    let first_line = || {
        app.window().request_redraw();
        let frame = app.window().take_snapshot().unwrap();
        frame
            .as_slice()
            .chunks(frame.width() as usize)
            .skip(92)
            .take(25)
            .flat_map(|row| &row[x..x + 110])
            .copied()
            .collect::<Vec<_>>()
    };
    let before = first_line();
    send("base64_text", "abcd");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(16));
    assert!(before == first_line(), "输入后的首帧应保留转换结果");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
    assert!(
        jobs.busy() && before == first_line(),
        "转换期间应保持结果位置和内容"
    );
    settle(jobs);
    assert_eq!(result("base64_text").output, "YWJjZA==");
    assert!(before != first_line(), "计算完成后应显示新结果");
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
    snapshot(app, "password-generated");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (630., 108.), (850., 108.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 620, 90, 900, 130),
        0,
        "密码结果不应被拖拽选中"
    );
    go(app, "uuid");
    let uuid = app.global::<crate::UuidTool>();
    uuid.invoke_generate();
    settle(jobs);
    assert!(uuid.get_rows().row_count() > 0);
    snapshot(app, "uuid-generated");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (630., 108.), (850., 108.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 620, 90, 900, 130),
        0,
        "UUID 结果不应被拖拽选中"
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
    assert_eq!(cron.get_expression(), "", "首次打开应保持表达式为空");
    assert_eq!(cron.get_parts().row_count(), 5);
    assert!(
        cron.get_parts().iter().all(|part| part.as_str() == "*"),
        "空表达式应保留可直接编辑的默认规则"
    );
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
    assert_eq!(cron.get_expression(), "", "清空按钮应真正清空表达式");
    assert_eq!(cron.get_parts().row_count(), 5);
    assert!(
        cron.get_parts().iter().all(|part| part.as_str() == "*"),
        "清空后规则区仍应可编辑"
    );
    go(app, "timestamp");
    snapshot(app, "timestamp-drag-before");
    let before = app.window().take_snapshot().unwrap();
    drag(app, (470., 254.), (580., 254.));
    app.window().request_redraw();
    let after = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&before, &after, 460, 240, 600, 270),
        0,
        "时间戳结果不应被拖拽选中"
    );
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
                slint::platform::update_timers_and_animations();
                i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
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
            if file_share {
                frame(app, &name, 250);
                if variant == "zh-light" {
                    let neutral = slint::LogicalPosition::new(760., 300.);
                    click(app, 370., 512.);
                    // 先推进菜单入场，避免在透明首帧统计文字像素
                    snapshot(app, "file_share-log-method-menu-zh-light");
                    app.window().request_redraw();
                    assert!(
                        dark_pixels(app, 274, 538, 370, 568) > 40,
                        "请求方式下拉应显示可见的选项文字"
                    );
                    super::file_share::check_log_filter_keyboard(app);
                    click(app, 300., 512.);
                    assert_eq!(
                        app.global::<crate::FileShare>().get_log_method(),
                        "GET",
                        "点击请求方式选项后应切换筛选值"
                    );
                    // 筛选回调刷新真实配置，先等旧菜单与空态布局结束再安装样例
                    slint::platform::update_timers_and_animations();
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
                    slint::platform::update_timers_and_animations();
                    populate_file_share_preview(app, false);
                    // 等样例布局完成，连同菜单入场仍早于 500ms 的服务刷新
                    slint::platform::update_timers_and_animations();
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
                    slint::platform::update_timers_and_animations();
                    let before_status_menu = app.window().take_snapshot().unwrap();
                    click(app, 490., 512.);
                    snapshot(app, "file_share-log-status-menu-zh-light");
                    app.window().request_redraw();
                    let opened_status_menu = app.window().take_snapshot().unwrap();
                    assert!(
                        changed_pixels(
                            &before_status_menu,
                            &opened_status_menu,
                            406,
                            538,
                            526,
                            700
                        ) > 200,
                        "状态码菜单应覆盖下方日志区域"
                    );
                    assert!(
                        dark_pixels(app, 406, 538, 490, 568) > 40,
                        "状态码下拉应显示可见的选项文字"
                    );
                    click(app, 430., 512.);
                    assert_eq!(
                        app.global::<crate::FileShare>().get_log_status(),
                        "200",
                        "点击状态码选项后应切换筛选值"
                    );
                    populate_file_share_preview(app, false);
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    let before = app.window().take_snapshot().unwrap();
                    drag(app, (347., 544.), (407., 544.));
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    app.window().request_redraw();
                    let after = app.window().take_snapshot().unwrap();
                    capture(app, "file_share-log-resized-zh-light");
                    let changed = |top: usize, bottom: usize| {
                        (top..bottom)
                            .flat_map(|row| {
                                let offset = row * before.width() as usize * 4;
                                (340..430).map(move |column| offset + column * 4)
                            })
                            .filter(|offset| {
                                before.as_bytes()[*offset..*offset + 4]
                                    != after.as_bytes()[*offset..*offset + 4]
                            })
                            .count()
                    };
                    assert!(changed(532, 558) > 20, "拖动列宽后表头应同步变宽");
                    assert!(changed(558, 642) > 20, "拖动列宽后日志行应与表头同步");
                    let state = app.global::<crate::FileShare>();
                    state.set_status(1);
                    state.set_active_downloads(0);
                    hover(app, 800., 607.);
                    app.window().request_redraw();
                    capture(app, "file_share-log-tip-zh-light");
                    let log_tip = app.window().take_snapshot().unwrap();
                    let log_pixel = |x: usize, y: usize| {
                        let offset = (y * log_tip.width() as usize + x) * 4;
                        log_tip.as_bytes()[offset..offset + 4].to_vec()
                    };
                    assert_eq!(
                        log_pixel(800, 640),
                        vec![0x89, 0x89, 0x89, 0xff],
                        "请求日志悬浮片刻后应显示单个白色气泡"
                    );
                    assert_eq!(
                        log_pixel(810, 640),
                        vec![0xfc, 0xfc, 0xfc, 0xff],
                        "请求日志悬浮气泡应保持白色背景"
                    );
                    assert_eq!(
                        log_pixel(795, 632),
                        vec![0xfc, 0xfc, 0xfc, 0xff],
                        "请求日志悬浮提示不应露出内置 ToolTipImpl 的浅灰底板"
                    );
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    hover(app, 300., 395.);
                    app.window().request_redraw();
                    capture(app, "file_share-transfer-tip-zh-light");
                    let transfer_tip = app.window().take_snapshot().unwrap();
                    let transfer_pixel = |x: usize, y: usize| {
                        let offset = (y * transfer_tip.width() as usize + x) * 4;
                        transfer_tip.as_bytes()[offset..offset + 4].to_vec()
                    };
                    assert_eq!(
                        transfer_pixel(300, 435),
                        vec![0x89, 0x89, 0x89, 0xff],
                        "传输列表悬浮片刻后应显示单个白色气泡"
                    );
                    assert_eq!(
                        transfer_pixel(310, 435),
                        vec![0xfc, 0xfc, 0xfc, 0xff],
                        "传输列表悬浮气泡应保持白色背景"
                    );
                    assert_eq!(
                        transfer_pixel(295, 435),
                        vec![0xfc, 0xfc, 0xfc, 0xff],
                        "传输列表悬浮提示不应露出内置 ToolTipImpl 的浅灰底板"
                    );
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    let before_transfer = app.window().take_snapshot().unwrap();
                    drag(app, (462., 356.), (522., 356.));
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    app.window().request_redraw();
                    let after_transfer = app.window().take_snapshot().unwrap();
                    capture(app, "file_share-transfer-resized-zh-light");
                    assert!(
                        changed_pixels(&before_transfer, &after_transfer, 460, 342, 620, 370) > 20,
                        "拖动传输列表列宽后表头应同步变宽"
                    );
                    assert!(
                        changed_pixels(&before_transfer, &after_transfer, 460, 370, 620, 422) > 20,
                        "拖动传输列表列宽后传输行应与表头同步"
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
                    app.window().request_redraw();
                    snapshot(app, "file_share-edit-zh-light");
                    let modal = app.window().take_snapshot().unwrap();
                    let pixel = |x: usize, y: usize| {
                        let offset = (y * modal.width() as usize + x) * 4;
                        modal.as_bytes()[offset..offset + 4].to_vec()
                    };
                    assert_eq!(
                        pixel(100, 4),
                        vec![0xf8, 0xf8, 0xf8, 0xff],
                        "侧栏不应被遮罩覆盖"
                    );
                    assert_eq!(
                        pixel(240, 4),
                        vec![0xed, 0xed, 0xed, 0xff],
                        "遮罩应覆盖右侧边距"
                    );
                    assert_eq!(
                        pixel(1276, 716),
                        vec![0xed, 0xed, 0xed, 0xff],
                        "遮罩应覆盖右下角"
                    );
                    assert!(state.get_allow_external());
                    let before_hover = app.window().take_snapshot().unwrap();
                    app.window().dispatch_event(WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(907., 26.),
                    });
                    slint::platform::update_timers_and_animations();
                    app.window().request_redraw();
                    let after_hover = app.window().take_snapshot().unwrap();
                    assert_eq!(
                        changed_pixels(&before_hover, &after_hover, 890, 12, 1010, 40),
                        0,
                        "模态框出现后不应触发后方控件悬浮"
                    );
                    click(app, 907., 26.);
                    assert!(
                        state.get_allow_external(),
                        "模态框出现后不应触发后方控件点击"
                    );
                    state.set_edit_open(false);
                    frame(app, "file_share-edit-closing-zh-light", 60);
                    let closing_edit = app.window().take_snapshot().unwrap();
                    let closing_edit_offset = 4 * closing_edit.width() as usize * 4 + 240 * 4;
                    let closing_mask = closing_edit.as_bytes()[closing_edit_offset];
                    assert!(
                        closing_mask > 0xed && closing_mask < 0xff,
                        "模态框关闭时应先播放退场动画"
                    );
                    state.set_edit_open(true);
                    frame(app, "file_share-edit-reopened-zh-light", 150);
                    let reopened_edit = app.window().take_snapshot().unwrap();
                    let reopened_offset = 4 * reopened_edit.width() as usize * 4 + 240 * 4;
                    assert_eq!(
                        reopened_edit.as_bytes()[reopened_offset..reopened_offset + 4],
                        [0xed, 0xed, 0xed, 0xff],
                        "模态框退场期间重新打开应取消卸载并恢复遮罩"
                    );
                    state.set_edit_open(false);
                    frame(app, "file_share-edit-unmounted-zh-light", 150);
                    let unmounted_edit = app.window().take_snapshot().unwrap();
                    let unmounted_offset = 4 * unmounted_edit.width() as usize * 4 + 240 * 4;
                    assert_eq!(
                        unmounted_edit.as_bytes()[unmounted_offset..unmounted_offset + 4],
                        [0xff, 0xff, 0xff, 0xff],
                        "模态框卸载后不应残留遮罩"
                    );
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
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
                    app.window().request_redraw();
                    snapshot(app, "file_share-upload-zh-light");
                    state.set_upload_open(false);
                    state.set_log_detail_open(true);
                    app.window().request_redraw();
                    snapshot(app, "file_share-log-detail-zh-light");
                    state.set_status(1);
                    state.set_active_downloads(0);
                    let detail_pointer = slint::LogicalPosition::new(700., 423.);
                    app.window().dispatch_event(WindowEvent::PointerMoved {
                        position: detail_pointer,
                    });
                    slint::platform::update_timers_and_animations();
                    let waiting = app.window().take_snapshot().unwrap();
                    let border_offset = 450 * waiting.width() as usize * 4 + 700 * 4;
                    assert_eq!(
                        waiting.as_bytes()[border_offset..border_offset + 4],
                        [0xfc, 0xfc, 0xfc, 0xff],
                        "详细日志字段悬浮后不应立即显示提示"
                    );
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
                    slint::platform::update_timers_and_animations();
                    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
                    slint::platform::update_timers_and_animations();
                    let tip = app.window().take_snapshot().unwrap();
                    let hover_offset = 440 * tip.width() as usize * 4 + 690 * 4;
                    assert_eq!(
                        tip.as_bytes()[hover_offset..hover_offset + 4],
                        [0xfc, 0xfc, 0xfc, 0xff],
                        "详细日志字段悬浮时不应露出内置 ToolTipImpl 的浅灰底板"
                    );
                    assert_eq!(
                        tip.as_bytes()[border_offset..border_offset + 4],
                        [0x89, 0x89, 0x89, 0xff],
                        "详细日志字段悬浮片刻后应显示单个白色气泡"
                    );
                    app.window().request_redraw();
                    capture(app, "file_share-log-detail-tip-zh-light");
                    app.window()
                        .dispatch_event(WindowEvent::PointerMoved { position: neutral });
                    slint::platform::update_timers_and_animations();
                    state.set_status(2);
                    state.set_active_downloads(2);
                    let copied = Rc::new(RefCell::new(String::new()));
                    app.global::<crate::Tools>().on_copy({
                        let copied = copied.clone();
                        move |value| *copied.borrow_mut() = value.to_string()
                    });
                    click(app, 650., 214.);
                    assert_eq!(*copied.borrow(), "req-1");
                    app.global::<crate::Tools>().on_copy(|_| {});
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
                    state.set_status(0);
                    state.set_endpoint_rows(crate::tools::model(vec![]));
                    state.set_transfers(crate::tools::model(vec![]));
                    state.set_visitors(0);
                    state.set_active_downloads(0);
                    state.set_message("".into());
                    snapshot(app, "file_share-stopped-zh-light");
                }
            } else {
                snapshot(app, &name);
            }
            if file_share {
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
