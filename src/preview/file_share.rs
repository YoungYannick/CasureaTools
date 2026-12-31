use super::helpers::*;
use crate::AppWindow;
use slint::ComponentHandle;
use slint::platform::Key;
pub(super) fn check_log_filter_keyboard(app: &AppWindow, opened: &Snapshot) {
    key(app, Key::Escape);
    let closed = snapshot(app, "file_share-log-method-closed-zh-light");
    assert!(
        changed_pixels(opened, &closed, 274, 534, 406, 700) > 200,
        "日志筛选菜单应响应 Escape 退场"
    );
    key(app, Key::Space);
    let reopened = snapshot(app, "file_share-log-method-reopened-zh-light");
    assert!(
        changed_pixels(&closed, &reopened, 274, 534, 406, 700) > 200,
        "菜单关闭后应回焦按钮并支持空格重开"
    );
}

pub(super) fn check_modal_keyboard(app: &AppWindow) {
    let entry = app.get_page();
    go(app, "file_share");
    slint::platform::update_timers_and_animations();
    let state = app.global::<crate::FileShare>();
    let port = state.get_port_text();
    let upload_enabled = state.get_upload_enabled();

    state.invoke_action("edit-rules".into());
    snapshot(app, "share-rules-keyboard-open");
    key(app, "127.0.0.1/32");
    assert!(
        state.get_rules_text().contains("127.0.0.1/32"),
        "访问规则打开后应直接聚焦文本输入"
    );
    for _ in 0..12 {
        key(app, Key::Tab);
        key(app, "x");
    }
    assert_eq!(state.get_port_text(), port, "模态框内 Tab 不能修改背景端口");
    key(app, Key::Escape);
    assert!(!state.get_rules_open(), "Escape 应取消访问规则");
    let cancelled_rules = state.get_rules_text();
    key(app, "x");
    assert_eq!(
        state.get_rules_text(),
        cancelled_rules,
        "规则退场期间不能继续输入"
    );
    advance(60);
    state.invoke_action("edit-rules".into());
    advance(250);
    assert!(state.get_rules_open(), "退场中重开应保留新对话框");
    assert_eq!(
        app.global::<crate::TipOverlay>().get_modal_depth(),
        1,
        "退场重开不能重复注册模态提示层"
    );
    key(app, Key::Escape);
    advance(250);

    state.set_edit_name("keyboard".into());
    state.set_edit_open(true);
    advance(250);
    key(app, "x");
    assert!(state.get_edit_name().contains('x'), "共享项编辑应聚焦名称");
    key(app, Key::Escape);
    assert!(!state.get_edit_open(), "Escape 应取消共享项编辑");
    let cancelled_name = state.get_edit_name();
    key(app, "x");
    assert_eq!(
        state.get_edit_name(),
        cancelled_name,
        "共享项退场期间不能继续输入"
    );
    advance(250);

    state.invoke_action("edit-upload".into());
    snapshot(app, "share-upload-keyboard-open");
    let before = state.get_upload_enabled();
    key(app, Key::Space);
    assert_ne!(state.get_upload_enabled(), before, "上传设置应聚焦开关");
    key(app, Key::Escape);
    assert!(!state.get_upload_open(), "Escape 应取消上传设置");
    let cancelled_upload = state.get_upload_enabled();
    key(app, Key::Space);
    assert_eq!(
        state.get_upload_enabled(),
        cancelled_upload,
        "上传设置退场期间不能再切换开关"
    );
    advance(250);
    state.set_upload_enabled(upload_enabled);

    state.set_confirm_stop(true);
    advance(250);
    key(app, Key::Return);
    assert!(!state.get_confirm_stop(), "停止确认应默认聚焦取消");
    advance(250);

    state.set_log_detail_text("keyboard detail".into());
    state.set_log_detail_open(true);
    advance(250);
    key(app, Key::Escape);
    assert!(!state.get_log_detail_open(), "Escape 应关闭日志详情");
    advance(250);
    assert!(
        state.get_log_detail_text().is_empty(),
        "退场结束应释放详情文本"
    );
    assert_eq!(
        app.global::<crate::TipOverlay>().get_modal_depth(),
        0,
        "全部模态卸载后应归还主窗口提示层"
    );

    state.invoke_port_edit("".into());
    assert_eq!(state.get_port_text(), "");
    assert_eq!(state.get_message(), "", "端口输入中间态不应立即报错");
    state.invoke_action("refresh".into());
    assert_eq!(state.get_port_text(), "", "刷新应保留端口草稿");
    state.invoke_port_commit("".into());
    assert!(!state.get_message().is_empty());
    assert_eq!(state.get_port_text(), "", "非法端口确认后仍应保留草稿");
    state.invoke_port_edit("9090".into());
    assert!(state.get_message().is_empty(), "继续编辑应清除端口校验错误");
    state.invoke_port_commit("9090".into());
    assert!(state.get_message().is_empty());
    assert_eq!(state.get_port_text(), "9090");
    state.invoke_port_edit("99999".into());
    state.invoke_action("start".into());
    assert_eq!(state.get_status(), 0, "非法端口不应启动服务");
    assert!(!state.get_message().is_empty());
    assert_eq!(state.get_port_text(), "99999");
    state.invoke_port_edit("8080".into());
    state.invoke_port_commit("8080".into());
    assert!(state.get_message().is_empty());
    assert_eq!(state.get_port_text(), "8080");
    app.set_page(entry);
}

pub(super) fn populate_file_share_preview(app: &AppWindow, english: bool) {
    let label =
        |zh: &'static str, en: &'static str| -> &'static str { if english { en } else { zh } };
    let state = app.global::<crate::FileShare>();
    state.set_status(2);
    state.set_port_text("8080".into());
    state.set_allow_external(true);
    state.set_visitors(3);
    state.set_active_downloads(2);
    let endpoint = |family: &str, url: &str| crate::ShareEndpoint {
        family: family.into(),
        url: url.into(),
    };
    state.set_endpoint_rows(crate::tools::model(vec![
        crate::ShareEndpointRow {
            first: endpoint("IPv4", "http://192.168.1.20:8080/"),
            second: endpoint("IPv6", "http://[fd12:3456:789a::20]:8080/"),
            has_second: true,
        },
        crate::ShareEndpointRow {
            first: endpoint("IPv6", "http://[2409:8a04:5f12:39a0::20]:8080/"),
            second: endpoint("", ""),
            has_second: false,
        },
    ]));
    state.set_shares(crate::tools::model(vec![
        crate::ShareRow {
            id: "docs".into(),
            name: "项目资料".into(),
            path: r"D:\Workspace\Shared\项目资料".into(),
            kind: label("文件夹", "Folder").into(),
            kind_code: 0,
            available: true,
            status: label("可用", "Available").into(),
        },
        crate::ShareRow {
            id: "release".into(),
            name: "发布说明".into(),
            path: r"D:\Workspace\Shared\发布说明.md".into(),
            kind: label("文件", "File").into(),
            kind_code: 1,
            available: true,
            status: label("可用", "Available").into(),
        },
    ]));
    state.set_transfers(crate::tools::model(vec![
        crate::ShareTransfer {
            file: "2026年度华东区域渠道合作方案与最终发布版设计规范.pdf".into(),
            source: "192.168.1.42".into(),
            progress: 0.64,
            sent: "64.0 MiB".into(),
            total: "100.0 MiB".into(),
            speed: "18.6 MiB/s".into(),
            state: label("传输中", "Transferring").into(),
            active: true,
            kind: label("下载", "Download").into(),
        },
        crate::ShareTransfer {
            file: "演示视频.mp4".into(),
            source: "192.168.1.31".into(),
            progress: 0.28,
            sent: "8.4 MiB".into(),
            total: "30.0 MiB".into(),
            speed: "2.1 MiB/s".into(),
            state: label("传输中", "Transferring").into(),
            active: true,
            kind: label("预览", "Preview").into(),
        },
        crate::ShareTransfer {
            file: "更新日志.txt".into(),
            source: "192.168.1.18".into(),
            progress: 1.0,
            sent: "12.4 KiB".into(),
            total: "12.4 KiB".into(),
            speed: "—".into(),
            state: label("传输完成", "Sent").into(),
            active: false,
            kind: label("下载", "Download").into(),
        },
    ]));
    state.set_log_methods(crate::tools::model(vec![
        "".into(),
        "GET".into(),
        "POST".into(),
        "PUT".into(),
        "PATCH".into(),
        "DELETE".into(),
        "HEAD".into(),
        "OPTIONS".into(),
    ]));
    state.set_log_method("".into());
    state.set_log_statuses(crate::tools::model(vec![
        "".into(),
        "200".into(),
        "206".into(),
        "400".into(),
        "403".into(),
        "404".into(),
        "405".into(),
        "500".into(),
    ]));
    state.set_log_status("".into());
    state.set_log_limits(crate::tools::model(vec![
        "200".into(),
        "500".into(),
        "1000".into(),
    ]));
    state.set_log_limit_index(0);
    state.set_log_query("".into());
    state.set_log_count("5 / 200".into());
    let log = |id: &str,
               time: &str,
               method: &str,
               status: &str,
               status_code: i32,
               source: &str,
               target: &str,
               duration: &str,
               outcome: &str| {
        crate::ShareRequestLog {
            id: id.into(),
            time: time.into(),
            method: method.into(),
            status: status.into(),
            status_code,
            source: source.into(),
            target: target.into(),
            duration: duration.into(),
            outcome: outcome.into(),
        }
    };
    state.set_request_logs(crate::tools::model(vec![
        log(
            "req-1",
            "14:36:18.421",
            "GET",
            "200",
            200,
            "192.168.1.42",
            "/view/docs/项目资料/年度报告.pdf",
            "18 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-2",
            "14:36:16.097",
            "POST",
            "201",
            201,
            "192.168.1.31",
            "/api/upload/docs/交付文档?name=最终清单.xlsx",
            "42 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-3",
            "14:36:12.540",
            "HEAD",
            "206",
            206,
            "192.168.1.18",
            "/d/docs/演示/产品视频.mp4",
            "4 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-4",
            "14:36:08.113",
            "GET",
            "404",
            404,
            "192.168.1.24",
            "/view/docs/已移除目录/旧文件.txt",
            "6 ms",
            label("已完成", "Completed"),
        ),
        log(
            "req-5",
            "14:36:03.806",
            "GET",
            "403",
            403,
            "203.0.113.8",
            "/",
            "2 ms",
            label("已完成", "Completed"),
        ),
    ]));
    let section = |label: &str| crate::ShareLogDetailRow {
        kind: 0,
        label: label.into(),
        value: "".into(),
        tone: 0,
    };
    let field = |label: &str, value: &str, tone| crate::ShareLogDetailRow {
        kind: 1,
        label: label.into(),
        value: value.into(),
        tone,
    };
    let detail_rows = vec![
        section("请求信息"),
        field("请求 ID", "req-1", 0),
        field("请求时间", "2026-12-24T14:36:18.421+08:00", 0),
        field("请求方式", "GET", 0),
        field("协议", "HTTP/1.1", 0),
        field(
            "请求地址",
            "/view/docs/项目资料/年度报告.pdf?from=web&name=2026年度华东区域渠道合作方案最终发布版.pdf",
            0,
        ),
        field("响应状态", "200", 1),
        field("结果", label("已完成", "Completed"), 0),
        field("耗时", "18 ms", 0),
        field("错误", "—", 0),
        section("客户端信息"),
        field("来源 IP", "192.168.1.42", 0),
        field(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            0,
        ),
        field("Host", "192.168.1.20:8080", 0),
        field("Referer", "http://192.168.1.20:8080/view/docs/项目资料/", 0),
        field("Accept-Language", "zh-CN,zh;q=0.9", 0),
        field("Range", "bytes=0-1048575", 0),
        section("HTTP 信息"),
        field("请求 Content-Type", "—", 0),
        field("请求长度", "—", 0),
        field("响应 Content-Type", "application/pdf", 0),
        field("响应长度", "1048576 B", 0),
        section("共享项"),
        field("共享项 ID", "docs", 0),
        field("共享项名称", "项目资料", 0),
        field("相对路径", "项目资料/年度报告.pdf", 0),
        section("请求头"),
        field("host", "192.168.1.20:8080", 0),
        field("user-agent", "Mozilla/5.0", 0),
        field("range", "bytes=0-1048575", 0),
    ];
    let mut detail_text = String::new();
    for row in &detail_rows {
        if row.kind == 0 {
            if !detail_text.is_empty() {
                detail_text.push('\n');
            }
            detail_text.push_str(&row.label);
            detail_text.push('\n');
        } else {
            detail_text.push_str(&row.label);
            detail_text.push_str(": ");
            detail_text.push_str(&row.value);
            detail_text.push('\n');
        }
    }
    state.set_log_detail_text(detail_text.trim_end().to_owned().into());
    state.set_log_detail_rows(crate::tools::model(detail_rows));
    state.set_log_detail_open(false);
}

pub(super) fn clear_file_share_preview(app: &AppWindow) {
    let state = app.global::<crate::FileShare>();
    state.set_edit_open(false);
    state.set_edit_error("".into());
    state.set_upload_open(false);
    state.set_upload_error("".into());
    state.set_status(0);
    state.set_visitors(0);
    state.set_active_downloads(0);
    state.set_endpoint_rows(crate::tools::model(vec![]));
    state.set_shares(crate::tools::model(vec![]));
    state.set_transfers(crate::tools::model(vec![]));
    state.set_request_logs(crate::tools::model(vec![]));
    state.set_log_method("".into());
    state.set_log_status("".into());
    state.set_log_query("".into());
    state.set_log_detail_open(false);
    state.set_log_detail_text("".into());
    state.set_log_detail_rows(crate::tools::model(vec![]));
}
