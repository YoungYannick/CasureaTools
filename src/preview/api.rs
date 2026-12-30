use super::helpers::*;
use crate::services::config::Window;
use crate::{ApiWorkbench, AppWindow, ThemeMode};
use slint::platform::{Key, PointerEventButton, WindowEvent};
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

fn advance(ms: u64) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    slint::platform::update_timers_and_animations();
}

fn tree_child_area(app: &AppWindow) -> Vec<u8> {
    slint::platform::update_timers_and_animations();
    app.window().request_redraw();
    let image = app.window().take_snapshot().unwrap();
    let stride = image.width() as usize * 4;
    (188..220)
        .flat_map(|row| {
            let image = &image;
            (300..500).flat_map(move |column| {
                let offset = row * stride + column * 4;
                image.as_bytes()[offset..offset + 4].to_vec()
            })
        })
        .collect()
}

fn different_pixels(left: &[u8], right: &[u8]) -> usize {
    left.as_chunks::<4>()
        .0
        .iter()
        .zip(right.as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count()
}

fn right_click(app: &AppWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Right;
    let window = app.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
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
    snapshot(app, "api-method-keyboard-open");
    let method_menu = app.window().take_snapshot().unwrap();
    key(app, Key::Escape);
    frame(app, "api-method-keyboard-closed", 250);
    let method_closed = app.window().take_snapshot().unwrap();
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
    frame(app, "api-dialog-keyboard-reopened", 250);
    assert!(
        !ui.get_dialog_kind().is_empty(),
        "退场期间重开不能被旧卸载关闭"
    );
    key(app, Key::Escape);
    frame(app, "api-dialog-keyboard-closed", 250);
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
    snapshot(app, "api-folder-open");

    let expanded = tree_child_area(app);
    // 保持请求选中，让选中底色随分组裁剪高度一起连续变化
    action(app, "toggle:@unfiled");
    frame(app, "api-folder-collapse-000ms", 0);
    let collapse_start = tree_child_area(app);
    assert_eq!(collapse_start, expanded, "收起动画应从完整展开状态开始");
    frame(app, "api-folder-collapse-016ms", 16);
    frame(app, "api-folder-collapse-045ms", 45);
    let collapse_early = tree_child_area(app);
    frame(app, "api-folder-collapse-105ms", 60);
    let collapse_late = tree_child_area(app);
    assert!(
        collapse_early != expanded && collapse_early != collapse_late && collapse_late != expanded,
        "收起动画中间帧应连续改变子请求显示高度：45ms 差异 {}，105ms 差异 {}",
        different_pixels(&collapse_early, &expanded),
        different_pixels(&collapse_late, &expanded),
    );
    frame(app, "api-folder-collapse-end", 120);
    let collapsed_tree = tree_child_area(app);
    assert!(
        collapsed_tree != collapse_early && collapsed_tree != collapse_late,
        "收起动画应落到隐去子请求的终态：与 45ms 差异 {}，与 105ms 差异 {}",
        different_pixels(&collapsed_tree, &collapse_early),
        different_pixels(&collapsed_tree, &collapse_late),
    );
    assert_eq!(ui.get_tree().row_count(), 3);
    assert!(!ui.get_tree().row_data(2).unwrap().expanded);
    assert_eq!(ui.get_tree().row_data(2).unwrap().children.row_count(), 1);

    action(app, "toggle:@unfiled");
    frame(app, "api-folder-expand-000ms", 0);
    let expand_start = tree_child_area(app);
    assert_eq!(expand_start, collapsed_tree, "展开动画应从完整收起状态开始");
    frame(app, "api-folder-expand-016ms", 16);
    frame(app, "api-folder-expand-045ms", 45);
    let expand_early = tree_child_area(app);
    frame(app, "api-folder-expand-105ms", 60);
    let expand_late = tree_child_area(app);
    assert!(
        expand_early != collapsed_tree
            && expand_early != expand_late
            && expand_late != collapsed_tree,
        "展开动画的 45ms 和 105ms 中间帧应连续改变子请求显示高度"
    );
    frame(app, "api-folder-expand-end", 120);
    let reopened = tree_child_area(app);
    assert_eq!(reopened, expanded, "展开结束后应恢复完整子请求行高");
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

    for (width, height, dimensions) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT, "default"),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT, "min"),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for (index, locale) in [(0, "zh"), (1, "en")] {
            language(app, index);
            for (mode, black, appearance) in [
                (ThemeMode::Light, false, "light"),
                (ThemeMode::Dark, false, "dark"),
                (ThemeMode::Dark, true, "black"),
            ] {
                app.set_theme(mode);
                app.set_pure_black(black);
                edit(app, "request-view", "0");
                snapshot(
                    app,
                    &format!("api-request-{locale}-{dimensions}-{appearance}"),
                );
            }
        }
    }
    language(app, 1);
    app.set_theme(ThemeMode::Dark);
    app.set_pure_black(true);
    app.window().set_size(slint::LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    for (view, name) in [
        (0, "params"),
        (1, "headers"),
        (2, "body"),
        (3, "auth"),
        (4, "settings"),
    ] {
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

    app.window().set_size(size);
    app.set_theme(theme);
    app.set_pure_black(pure_black);
    app.set_collapsed(collapsed);
    language(app, 0);
    app.set_page(entry);
}
