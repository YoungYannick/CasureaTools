use super::helpers::*;
use crate::services::config::Window;
use crate::{ApiWorkbench, AppWindow};
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use std::io::{Read, Write};
use std::time::Duration;

fn edit(app: &AppWindow, field: &str, value: &str) {
    app.global::<ApiWorkbench>()
        .invoke_edit(field.into(), value.into());
    slint::platform::update_timers_and_animations();
}

fn action(app: &AppWindow, name: &str) {
    app.global::<ApiWorkbench>().invoke_action(name.into());
    slint::platform::update_timers_and_animations();
}

fn complete(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let start = std::time::Instant::now();
    loop {
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
        slint::platform::update_timers_and_animations();
        if !app.global::<ApiWorkbench>().get_busy() && !jobs.busy() {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn fixture() -> (String, std::thread::JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}/echo", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(start.elapsed() < Duration::from_secs(10));
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("API 测试服务错误: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut received = Vec::new();
        let mut buffer = [0u8; 2048];
        while !received.windows(4).any(|part| part == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            received.extend_from_slice(&buffer[..count]);
        }
        let body = serde_json::json!({
            "message": "API preview 中文",
            "items": (1..=80).collect::<Vec<_>>()
        })
        .to_string();
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nSet-Cookie: first=one; Path=/\r\nSet-Cookie: second=two; Path=/\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .unwrap();
        String::from_utf8(received).unwrap()
    });
    (address, handle)
}

fn slow_fixture() -> (
    String,
    std::sync::mpsc::Receiver<()>,
    std::thread::JoinHandle<()>,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}/cancel", listener.local_addr().unwrap());
    let (ready, received) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(start.elapsed() < Duration::from_secs(10));
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("API 慢请求测试服务错误: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 2048];
        while !request.windows(4).any(|part| part == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\nstale-response")
            .unwrap();
        ready.send(()).unwrap();
        match stream.read(&mut buffer) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            result => panic!("取消未终止旧连接: {result:?}"),
        }
    });
    (address, received, handle)
}

fn image_fixture() -> (String, std::thread::JoinHandle<()>) {
    let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([28, 176, 112, 255]),
    ));
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/image", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 2048];
        while !request.windows(4).any(|part| part == b"\r\n\r\n") {
            let count = stream.read(&mut buffer).unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
        }
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    png.len()
                )
                .as_bytes(),
            )
            .unwrap();
        stream.write_all(&png).unwrap();
    });
    (address, handle)
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let size = app.window().size();
    let theme = app.get_theme();
    let pure_black = app.get_pure_black();
    let collapsed = app.get_collapsed();
    language(app, 0);
    app.set_collapsed(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    go(app, "api");
    let ui = app.global::<ApiWorkbench>();
    assert!(!ui.get_read_only());
    assert_eq!(ui.get_tabs().row_count(), 1);
    assert_eq!(ui.get_method(), "GET");
    assert!(!ui.get_busy());

    edit(app, "request-view", "1");
    assert_eq!(ui.get_rows().row_count(), 3, "默认 Header 应直接可见");
    assert_eq!(ui.get_rows().row_data(0).unwrap().name, "User-Agent");
    assert_eq!(ui.get_rows().row_data(1).unwrap().name, "Accept");
    assert_eq!(ui.get_rows().row_data(2).unwrap().name, "Accept-Encoding");
    ui.invoke_row_toggle(2, false);
    edit(app, "settings.auto_codec", "false");
    assert!(!ui.get_rows().row_data(2).unwrap().enabled);
    edit(app, "settings.auto_codec", "true");
    ui.invoke_row_toggle(2, true);
    snapshot(app, "api-empty");
    click(app, 556., 106.);
    let method_menu = snapshot(app, "api-method-keyboard-open");
    key(app, Key::Escape);
    let method_closed = snapshot(app, "api-method-keyboard-closed");
    assert!(
        changed_pixels(&method_menu, &method_closed, 470, 126, 600, 360) > 500,
        "Escape 应关闭方法菜单"
    );
    key(app, Key::Space);
    slint::platform::update_timers_and_animations();
    key(app, Key::Tab);
    key(app, Key::Tab);
    key(app, Key::Escape);
    advance(60);
    click(app, 510., 176.);
    assert_eq!(ui.get_method(), "GET", "退场中的旧方法选项不能再提交");
    key(app, Key::Space);
    slint::platform::update_timers_and_animations();
    key(app, Key::Tab);
    key(app, Key::Tab);
    key(app, Key::Return);
    assert_eq!(
        ui.get_method(),
        "POST",
        "退场中重开应恢复菜单焦点并能重新选择"
    );
    edit(app, "method", "GET");

    action(app, "new-folder");
    snapshot(app, "api-dialog-keyboard-open");
    let unchanged = (ui.get_method(), ui.get_url(), ui.get_request_name());
    for _ in 0..12 {
        key(app, Key::Tab);
        key(app, "x");
    }
    assert_eq!(
        (ui.get_method(), ui.get_url(), ui.get_request_name()),
        unchanged,
        "模态框内 Tab 不应将文字输入到背景请求字段"
    );
    key(app, Key::Escape);
    assert!(ui.get_dialog_kind().is_empty(), "Escape 应取消 API 对话框");
    let cancelled_input = ui.get_dialog_input();
    let cancelled_tree = ui.get_tree().row_count();
    key(app, "x");
    key(app, Key::Tab);
    key(app, Key::Return);
    assert_eq!(
        ui.get_dialog_input(),
        cancelled_input,
        "退场中的对话框不能继续编辑"
    );
    assert_eq!(
        ui.get_tree().row_count(),
        cancelled_tree,
        "退场中的对话框不能再确认"
    );
    frame(app, "api-dialog-keyboard-closing", 60);
    action(app, "new-folder");
    snapshot(app, "api-dialog-keyboard-reopened");
    assert!(
        !ui.get_dialog_kind().is_empty(),
        "退场期间重开不能被旧卸载关闭"
    );
    key(app, Key::Escape);
    snapshot(app, "api-dialog-keyboard-closed");
    assert!(ui.get_dialog_kind().is_empty());

    edit(app, "request-view", "0");
    ui.invoke_row_add();
    ui.invoke_row_edit(0, 0, "q".into());
    ui.invoke_row_edit(0, 1, "a/b 中文".into());
    assert!(ui.get_url().contains("q=a%2Fb%20%E4%B8%AD%E6%96%87"));
    ui.invoke_row_toggle(0, false);
    assert!(!ui.get_rows().row_data(0).unwrap().enabled);
    ui.invoke_row_remove(0);

    edit(app, "request-view", "2");
    edit(app, "body-mode", "1");
    edit(app, "raw-text", r#"{"draft":"kept"}"#);
    action(app, "new-tab");
    assert_eq!(ui.get_tabs().row_count(), 2);
    assert!(ui.get_raw_text().is_empty());
    ui.invoke_select_tab(0);
    assert_eq!(ui.get_raw_text(), r#"{"draft":"kept"}"#);
    edit(app, "raw-text", "");
    edit(app, "body-mode", "0");

    let (address, server) = fixture();
    edit(app, "url", &address);
    action(app, "send");
    complete(app, jobs);
    let received = server.join().unwrap().to_ascii_lowercase();
    assert!(received.starts_with("get /echo http/1.1"));
    assert!(received.contains("user-agent: casureatools/"));
    assert!(received.contains("accept: */*"));
    assert!(ui.get_status().contains("200"));
    assert!(ui.get_response_text().contains("API preview 中文"));

    edit(app, "response-view", "2");
    assert!(ui.get_response_text().contains("content-type"));
    assert_eq!(
        ui.get_response_text()
            .to_ascii_lowercase()
            .matches("set-cookie")
            .count(),
        2
    );
    assert!(!ui.get_response_text().contains("first=one"));
    edit(app, "reveal-secrets", "true");
    assert!(ui.get_response_text().contains("first=one"));
    edit(app, "reveal-secrets", "false");
    edit(app, "response-view", "4");
    assert!(ui.get_response_text().starts_with("00000000"));
    edit(app, "response-view", "3");
    assert!(!ui.get_image_available());
    edit(app, "response-view", "0");
    snapshot(app, "api-response");

    let (image_address, image_server) = image_fixture();
    edit(app, "url", &image_address);
    action(app, "send");
    complete(app, jobs);
    edit(app, "response-view", "3");
    assert!(ui.get_image_available(), "PNG 响应应能直接预览");
    image_server.join().unwrap();
    edit(app, "response-view", "0");

    let previous = ui.get_response_text();
    let (slow_address, ready, slow_server) = slow_fixture();
    edit(app, "url", &slow_address);
    action(app, "send");
    let start = std::time::Instant::now();
    loop {
        if ready.try_recv().is_ok() {
            break;
        }
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
    action(app, "cancel");
    assert!(!ui.get_busy());
    assert_eq!(ui.get_response_text(), previous);
    assert!(!ui.get_error().is_empty());
    ui.invoke_select_tab(1);
    assert!(ui.get_error().is_empty());
    ui.invoke_select_tab(0);
    assert!(!ui.get_error().is_empty());
    let (new_address, new_server) = fixture();
    edit(app, "url", &new_address);
    action(app, "send");
    complete(app, jobs);
    slow_server.join().unwrap();
    assert!(new_server.join().unwrap().starts_with("GET /echo HTTP/1.1"));
    assert!(ui.get_status().contains("200"));
    assert!(!ui.get_response_text().contains("stale-response"));
    let latest = ui.get_response_text();
    edit(app, "url", "not-a-url");
    action(app, "send");
    complete(app, jobs);
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_response_text(), latest);
    let (timeout_address, ready, timeout_server) = slow_fixture();
    edit(app, "url", &timeout_address);
    edit(app, "settings.timeout_ms", "1000");
    action(app, "send");
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    complete(app, jobs);
    timeout_server.join().unwrap();
    edit(app, "settings.timeout_ms", "60000");
    assert!(!ui.get_error().is_empty());
    assert_eq!(ui.get_response_text(), latest);
    ui.invoke_select_tab(1);
    let (closing_address, ready, closing_server) = slow_fixture();
    edit(app, "url", &closing_address);
    action(app, "send");
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    edit(app, "body-mode", "1");
    edit(app, "raw-text", "discard-on-close");
    ui.invoke_close_tab(1);
    complete(app, jobs);
    closing_server.join().unwrap();
    assert_eq!(ui.get_tabs().row_count(), 1);
    assert_eq!(ui.get_response_text(), latest);
    assert!(ui.get_raw_text().is_empty());
    assert!(!ui.get_error().is_empty());
    let (retry_address, retry_server) = fixture();
    edit(app, "url", &retry_address);
    action(app, "send");
    complete(app, jobs);
    retry_server.join().unwrap();
    assert!(ui.get_error().is_empty());

    edit(app, "request-name", "API preview 中文");
    action(app, "new-folder");
    edit(app, "dialog-input", "Core");
    action(app, "dialog-confirm");
    edit(app, "folder-index", "1");
    action(app, "save-request");
    assert_eq!(ui.get_tree().row_count(), 1, "文件夹作为一个分组显示");
    assert_eq!(ui.get_tree().row_data(0).unwrap().kind, 0);
    assert!(
        !ui.get_tree().row_data(0).unwrap().expanded,
        "新文件夹默认收起"
    );
    assert_eq!(ui.get_tree().row_data(0).unwrap().children.row_count(), 1);
    let folder_id = ui.get_tree().row_data(0).unwrap().id;
    let request_id = ui
        .get_tree()
        .row_data(0)
        .unwrap()
        .children
        .row_data(0)
        .unwrap()
        .id;
    ui.invoke_action(format!("toggle:{folder_id}").into());
    assert_eq!(ui.get_tree().row_count(), 1);
    assert!(ui.get_tree().row_data(0).unwrap().expanded);
    assert_eq!(
        ui.get_tree().row_data(0).unwrap().children.row_count(),
        1,
        "收起后保留子请求数据供高度动画使用"
    );
    ui.invoke_action(format!("toggle:{folder_id}").into());
    assert!(!ui.get_tree().row_data(0).unwrap().expanded);

    action(app, "new-folder");
    edit(app, "dialog-input", "Other");
    action(app, "dialog-confirm");
    let other_id = ui.get_tree().row_data(1).expect("第二个文件夹存在").id;
    ui.invoke_context_node(request_id.clone());
    action(app, "prepare-move");
    assert_eq!(
        ui.get_move_options().row_count(),
        2,
        "可移动到其他文件夹或未归类"
    );
    ui.invoke_action(format!("move-to:{other_id}").into());
    let moved = ui.get_tree();
    assert_eq!(moved.row_data(0).unwrap().children.row_count(), 0);
    assert_eq!(
        moved.row_data(1).unwrap().children.row_data(0).unwrap().id,
        request_id
    );

    ui.invoke_context_node(request_id.clone());
    action(app, "prepare-move");
    ui.invoke_action("move-to:@unfiled".into());
    assert_eq!(ui.get_tree().row_count(), 3, "未归类应作为可展开分组显示");
    assert_eq!(ui.get_tree().row_data(2).unwrap().kind, 2);
    assert_eq!(ui.get_tree().row_data(2).unwrap().children.row_count(), 1);
    ui.invoke_action("toggle:@unfiled".into());
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(!ui.get_tree().row_data(2).unwrap().expanded);
    assert_eq!(ui.get_tree().row_data(2).unwrap().children.row_count(), 1);
    ui.invoke_action("toggle:@unfiled".into());
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(ui.get_tree().row_data(2).unwrap().expanded);
    assert_eq!(ui.get_save_state(), "已保存");
    snapshot(app, "api-saved");
    ui.invoke_select_node(request_id.clone());
    // 选中底色随分组一起裁剪；只比较子请求所在区域。
    let diff = |a: &Snapshot, b: &Snapshot| changed_pixels(a, b, 300, 188, 500, 220);
    let toggle = |before: &Snapshot, action_name: &str, name: &str| {
        action(app, "toggle:@unfiled");
        let step = |stage: &str, ms| frame(app, &format!("api-folder-{action_name}-{stage}"), ms);
        assert_eq!(diff(&step("000ms", 0), before), 0, "{name}应从当前状态开始");
        step("016ms", 16);
        let early = step("045ms", 45);
        let late = step("105ms", 60);
        assert!(
            diff(&early, before) > 0 && diff(&late, before) > 0 && diff(&early, &late) > 0,
            "{name}时子请求显示高度应连续变化"
        );
        (early, late, step("end", 120))
    };
    let expanded = snapshot(app, "api-folder-open");
    let (early, late, collapsed_tree) = toggle(&expanded, "collapse", "收起");
    assert!(
        diff(&collapsed_tree, &early) > 0 && diff(&collapsed_tree, &late) > 0,
        "收起动画应落到隐去子请求的终态"
    );
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(!ui.get_tree().row_data(2).unwrap().expanded);
    assert_eq!(ui.get_tree().row_data(2).unwrap().children.row_count(), 1);
    let (_, _, reopened) = toggle(&collapsed_tree, "expand", "展开");
    assert_eq!(
        diff(&reopened, &expanded),
        0,
        "展开结束后应恢复完整子请求行高"
    );
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(ui.get_tree().row_data(2).unwrap().expanded);

    // 文件夹的箭头和标题在同一个整行点击区域内；点标题也应直接展开/收起
    click(app, 315., 173.);
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(!ui.get_tree().row_data(2).unwrap().expanded);
    assert_eq!(ui.get_selected_node(), "@unfiled");
    snapshot(app, "api-folder-collapsed");
    click(app, 268., 173.);
    assert!(ui.get_tree().row_data(2).unwrap().expanded);
    snapshot(app, "api-folder-expanded");
    right_click(app, 300., 204.);
    snapshot(app, "api-context-menu");
    key(app, Key::Escape);
    advance(60);
    click(app, 350., 227.);
    assert!(
        ui.get_dialog_kind().is_empty(),
        "退场中的对象菜单不能再重命名"
    );
    key(app, Key::Space);
    key(app, Key::Escape);
    advance(250);
    right_click(app, 300., 204.);
    advance(250);
    click(app, 350., 259.);
    snapshot(app, "api-move-menu");
    key(app, Key::Escape);
    advance(60);
    click(app, 370., 225.);
    assert_eq!(
        ui.get_tree()
            .row_data(2)
            .unwrap()
            .children
            .row_data(0)
            .unwrap()
            .id,
        request_id,
        "退场中的移动菜单不能再移动请求"
    );
    advance(250);
    right_click(app, 300., 204.);
    advance(250);
    click(app, 350., 259.);
    advance(250);
    click(app, 370., 225.);
    assert_eq!(
        ui.get_tree()
            .row_data(0)
            .unwrap()
            .children
            .row_data(0)
            .unwrap()
            .id,
        request_id,
        "右键移动到文件夹后应显示在目标分组下"
    );

    action(app, "new-tab");
    edit(app, "url", "http://127.0.0.1:1/session-only-draft");
    ui.invoke_select_tab(0);

    edit(app, "request-view", "0");
    for_each_layout(app, |variant| {
        snapshot(app, &format!("api-request-{variant}"));
    });
    for (view, name) in ["params", "headers", "body", "auth", "settings"]
        .iter()
        .enumerate()
    {
        edit(app, "request-view", &view.to_string());
        snapshot(app, &format!("api-{name}-en-min-black"));
    }
    edit(app, "request-view", "2");
    edit(app, "body-mode", "3");
    ui.invoke_row_add();
    ui.invoke_row_edit(0, 0, "field".into());
    ui.invoke_row_edit(0, 1, "value".into());
    snapshot(app, "api-multipart-en-min-black");
    edit(app, "body-mode", "0");
    for view in [3, 4] {
        edit(app, "response-view", &view.to_string());
        snapshot(app, &format!("api-response-{view}-en-min-black"));
    }
    edit(app, "response-view", "0");
    edit(app, "request-view", "0");
    app.set_collapsed(true);
    snapshot(app, "api-collapsed-en-min-black");

    language(app, 0);
    action(app, "new-tab");
    assert_eq!(ui.get_save_state(), "未持久化", "新建请求不应显示已保存");
    edit(app, "request-name", "Regression");
    edit(app, "request-view", "0");
    ui.invoke_row_add();
    ui.invoke_row_edit(0, 0, "old".into());
    ui.invoke_row_edit(0, 1, "1".into());
    ui.invoke_row_add();
    ui.invoke_row_edit(1, 0, "off".into());
    ui.invoke_row_edit(1, 1, "keep".into());
    ui.invoke_row_toggle(1, false);
    edit(app, "url", "http://example.invalid/path?");
    assert_eq!(
        ui.get_url(),
        "http://example.invalid/path?",
        "输入中的问号不能立即被规范化去掉"
    );
    edit(app, "url", "http://example.invalid/path?x=1&y=2");
    assert_eq!(ui.get_url(), "http://example.invalid/path?x=1&y=2");
    assert_eq!(ui.get_rows().row_count(), 2, "提交前不应重建 Query 行");
    edit(app, "url-commit", "http://example.invalid/path?x=1&y=2");
    let rows = ui.get_rows();
    assert_eq!(rows.row_count(), 3);
    assert_eq!(rows.row_data(0).unwrap().name, "x");
    assert_eq!(rows.row_data(1).unwrap().name, "off");
    assert!(!rows.row_data(1).unwrap().enabled);
    assert_eq!(rows.row_data(2).unwrap().name, "y");
    assert_eq!(ui.get_url(), "http://example.invalid/path?x=1&y=2");
    edit(app, "url", "http://example.invalid/path?bad=%FF");
    edit(app, "url-commit", "http://example.invalid/path?bad=%FF");
    assert_eq!(
        ui.get_url(),
        "http://example.invalid/path?bad=%FF",
        "无法解析的 URL 原文应保留"
    );
    assert!(!ui.get_error().is_empty());
    edit(app, "url", "http://example.invalid/path?x=1&y=2");
    edit(app, "url-commit", "http://example.invalid/path?x=1&y=2");
    assert!(ui.get_error().is_empty());

    action(app, "save-request");
    assert_eq!(ui.get_save_state(), "已保存");
    edit(app, "request-name", "Regression edited");
    assert_eq!(
        ui.get_save_state(),
        "未持久化",
        "修改已保存请求后应显示未持久化"
    );
    edit(app, "request-name", "Regression");
    assert_eq!(ui.get_save_state(), "已保存");

    edit(app, "request-view", "2");
    edit(app, "body-mode", "3");
    ui.invoke_row_add();
    ui.invoke_row_edit(0, 0, "upload".into());
    ui.invoke_row_edit(0, 1, "".into());
    ui.invoke_row_edit(0, 4, "C:\\temp\\upload.txt".into());
    assert_eq!(
        ui.get_rows().row_data(0).unwrap().file,
        "C:\\temp\\upload.txt"
    );
    edit(app, "body-mode", "2");
    let row = ui.get_rows().row_data(0).unwrap();
    assert_eq!(row.file, "", "切到表单模式应清除文件引用");
    assert_eq!(row.value, "");
    ui.invoke_row_edit(0, 1, "converted".into());
    let row = ui.get_rows().row_data(0).unwrap();
    assert_eq!(row.value, "converted");
    assert_eq!(row.file, "");
    ui.invoke_row_edit(0, 4, "C:\\temp\\upload.txt".into());
    assert_eq!(
        ui.get_rows().row_data(0).unwrap().file,
        "",
        "表单模式不能重新写入文件引用"
    );
    edit(app, "request-view", "0");

    let tree_labels = || {
        (0..ui.get_tree().row_count())
            .map(|index| ui.get_tree().row_data(index).unwrap().label.to_string())
            .collect::<Vec<_>>()
    };
    let core_id = ui.get_tree().row_data(0).unwrap().id;
    ui.invoke_context_node(core_id.clone());
    action(app, "duplicate-node");
    ui.invoke_context_node(core_id.clone());
    action(app, "duplicate-node");
    let labels = tree_labels();
    assert!(labels.contains(&"Core (2)".to_string()));
    assert!(labels.contains(&"Core (3)".to_string()));
    let long = "a".repeat(200);
    action(app, "new-folder");
    edit(app, "dialog-input", &long);
    action(app, "dialog-confirm");
    assert!(ui.get_error().is_empty());
    action(app, "duplicate-node");
    assert!(
        ui.get_error().is_empty(),
        "200 字文件夹复制后仍应通过保存校验"
    );
    assert!(
        tree_labels().contains(&format!("{} (2)", "a".repeat(196))),
        "复制后的 200 字名称应保留后缀"
    );
    ui.invoke_close_tab(1);

    app.window().set_size(size);
    app.set_theme(theme);
    app.set_pure_black(pure_black);
    app.set_collapsed(collapsed);
    language(app, 0);
    app.set_page(entry);
}
