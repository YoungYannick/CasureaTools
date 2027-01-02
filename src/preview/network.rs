use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, AsnCidr, ProxyCheck, Results, Tools};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use std::{cell::RefCell, rc::Rc};

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let proxy = app.global::<ProxyCheck>();
    let routes = app.global::<AsnCidr>();
    go(app, "proxy_check");
    snapshot(app, "proxy-empty");
    // 这里只解析样例，实际检测使用下方的本机回环代理
    let text = "http://sample:demo@proxy.test:8080\nhttps://%40proxy.ok:%40proxy.failed@proxy.test\nSOCKS4://192.0.2.1:1080\nsocks5://[::1]:1080\nlocalhost:70000";
    proxy.set_text(text.into());
    proxy.invoke_parse();
    proxy.invoke_stop();
    assert_eq!(proxy.get_message(), "tool.cancelled");
    proxy.invoke_parse();
    go(app, "asn_cidr");
    routes.set_input("192.0.2.0/25\n192.0.2.128/25\n2001:db8::1\ninvalid".into());
    routes.invoke_run();
    settle(jobs);
    assert_eq!(routes.get_ipv4(), "192.0.2.0/24");
    assert_eq!(routes.get_count_v6(), 1);
    assert_eq!(routes.get_first_invalid(), 4);
    assert_eq!(routes.get_ipv6(), "2001:db8::1/128");
    snapshot(app, "asn-manual");
    routes.set_asn("AS64500".into());
    routes.set_input(
        "AS64500 192.0.2.0/24 Example\nAS64501 198.51.100.0/24\nAS64500 2001:db8::/48".into(),
    );
    routes.invoke_run();
    go(app, "proxy_check");
    settle(jobs);
    assert_eq!(proxy.get_text(), text);
    assert_eq!(proxy.get_rows().row_count(), 4);
    assert_eq!(proxy.get_invalid(), 1);
    assert!(
        proxy.get_rows().iter().all(|row| {
            row.cells.row_data(6).unwrap() == crate::tools::tr(app, "proxy.pending")
        })
    );
    snapshot(app, "proxy-configs");
    let copied = Rc::new(RefCell::new(String::new()));
    app.global::<Tools>().on_copy({
        let copied = copied.clone();
        move |value| {
            *copied.borrow_mut() = value.to_string();
            true
        }
    });
    click(app, 1150., 322.);
    let contents = copied.take();
    assert_eq!(contents.lines().count(), 4);
    assert!(contents.contains("@proxy.ok\t@proxy.failed"));
    assert!(contents.contains("proxy.test\t8080"));
    assert!(contents.contains("sample\tdemo"));
    click(app, 446., 399.);
    click(app, 1150., 322.);
    let contents = copied.take();
    assert_eq!(contents.lines().count(), 1);
    assert!(contents.contains("proxy.test\t8080"));
    assert!(contents.contains("sample\tdemo"));
    let weak = app.as_weak();
    app.global::<Tools>()
        .on_copy(move |text| weak.unwrap().invoke_copy(text));

    go(app, "asn_cidr");
    assert_eq!(routes.get_source(), "AS64500");
    assert_eq!(routes.get_ipv4(), "192.0.2.0/24");
    assert_eq!(routes.get_ipv6(), "2001:db8::/48");
    snapshot(app, "asn-routes");
    language(app, 1);
    app.window().set_size(slint::LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    snapshot(app, "asn-en-min");
    go(app, "proxy_check");
    snapshot(app, "proxy-en-min");
    language(app, 0);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    proxy_batch(app, jobs);
    app.set_page(entry);
}

// 只把虚构进程放入截图，结束操作由测试回调接收
pub(super) fn ports(app: &AppWindow, jobs: &crate::tools::Jobs) {
    use crate::{NetworkRow, OpenPort, Results, tools::model};
    use std::cell::Cell;
    go(app, "open_port");
    let ui = app.global::<OpenPort>();
    ui.set_filter("127.0.0.1".into());
    ui.invoke_run();
    assert_eq!(ui.get_message(), "port.invalid");
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port().to_string();
    ui.set_filter(port.clone().into());
    ui.invoke_run();
    ui.invoke_clear();
    assert_eq!(ui.get_message(), "tool.cancelled");
    assert!(!ui.get_busy());
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!((ui.get_tcp(), ui.get_udp()), (0, 0));
    ui.invoke_run();
    settle(jobs);
    assert!(ui.get_rows().iter().any(|r| {
        r.cells.row_data(0).unwrap() == port
            && r.cells.row_data(4).unwrap() == std::process::id().to_string()
            && !r.can_close
    }));
    let confirmed = Rc::new(Cell::new(-1));
    ui.on_confirm({
        let confirmed = confirmed.clone();
        move |id| confirmed.set(id)
    });
    let listening = crate::tools::tr(app, "port.listening");
    let bound = crate::tools::tr(app, "port.bound");
    let row = |id, cells: [&str; 9]| NetworkRow {
        id,
        cells: model(cells.map(SharedString::from).to_vec()),
        can_close: true,
        ..Default::default()
    };
    ui.set_filter("80,443,8080-8100".into());
    ui.set_tcp(2);
    ui.set_udp(1);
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
    // 拖宽首列，核对第二列的表头和首行内容是否一起右移
    let window = app.window();
    // 从当前工作区推导位置，避免侧栏宽度变化后拖到错误的列
    let content_left =
        2. * app.get_split_x() - window.size().to_logical(window.scale_factor()).width + 16.;
    let sample_x = (content_left + 84.) as usize;
    let status = |image: &Snapshot, x: usize| {
        image
            .as_slice()
            .chunks(image.width() as usize)
            .skip(130)
            .take(62)
            .flat_map(|row| &row[x..x + 64])
            .copied()
            .collect::<Vec<_>>()
    };
    let before = status(&snapshot(app, "ports-list"), sample_x);
    drag(app, (content_left + 78., 160.), (content_left + 158., 160.));
    let resized = snapshot(app, "ports-resized");
    assert!(
        before != status(&resized, sample_x),
        "分隔线拖动后首列应变宽"
    );
    assert!(
        before == status(&resized, sample_x + 80),
        "列标题和数据应同步右移 80 像素"
    );
    click(app, content_left + 27., 160.);
    click(app, content_left + 27., 160.);
    snapshot(app, "ports-sorted");
    let open_menu = || right_click(app, 658., 194.);
    open_menu();
    snapshot(app, "ports-menu");
    click(app, 709., 369.);
    frame(app, "ports-confirm-entering", 1);
    snapshot(app, "ports-confirm");
    assert_eq!(confirmed.get(), -1, "选择菜单项不能直接结束进程");
    click(app, 956., 450.);
    assert_eq!(
        confirmed.replace(-1),
        2,
        "倒序后右键结束进程应传递选中行的原始标识"
    );
    frame(app, "ports-confirm-confirmed", 160);
    let bottom_action_y = window.size().to_logical(window.scale_factor()).height - 39.;
    click(app, 1218., bottom_action_y);
    snapshot(app, "ports-confirm-button");
    key(app, Key::Escape);
    key(app, Key::Tab);
    key(app, Key::Return);
    click(app, 956., 450.);
    assert_eq!(confirmed.get(), -1, "取消确认框后退场期间不能提交结束进程");
    snapshot(app, "ports-confirm-closed");
    click(app, 956., 450.);
    assert_eq!(confirmed.get(), -1, "Esc 应关闭确认框");
    click(app, 1218., bottom_action_y);
    click(app, 875., 450.);
    frame(app, "ports-confirm-cancelled", 160);
    click(app, 956., 450.);
    assert_eq!(confirmed.get(), -1, "取消后不能再确认");
    click(app, 1218., bottom_action_y);
    click(app, 956., 450.);
    assert_eq!(confirmed.replace(-1), 2, "底部按钮应提交同一行");
    frame(app, "ports-confirm-submitted", 160);

    // 拦截文件选择前的导出请求，核对右键菜单与工具栏的导出范围
    let exports = Rc::new(RefCell::new(Vec::new()));
    app.global::<Results>().on_output({
        let exports = exports.clone();
        move |_, _, ids, _, _, _, format| {
            exports
                .borrow_mut()
                .push((format, ids.iter().collect::<Vec<_>>()))
        }
    });
    let export_action_y = window.size().to_logical(window.scale_factor()).height - 254.;
    open_menu();
    advance(250);
    key(app, Key::Escape);
    advance(60);
    click(app, 709., 307.);
    assert!(
        exports.borrow().is_empty(),
        "菜单退场期间不能再次复制旧结果"
    );
    advance(160);
    click(app, 1225., 121.);
    advance(250);
    key(app, Key::Escape);
    advance(60);
    click(app, 950., export_action_y);
    assert!(
        exports.borrow().is_empty(),
        "导出框退场期间不能再次提交导出"
    );
    key(app, Key::Space);
    advance(250);
    key(app, Key::Escape);
    advance(160);
    open_menu();
    click(app, 709., 338.);
    frame(app, "ports-export-entering", 1);
    snapshot(app, "ports-export-selected");
    click(app, 950., export_action_y);
    assert_eq!(exports.take(), [(1, vec![2])]);
    frame(app, "ports-export-closed", 160);
    click(app, 1225., 121.);
    snapshot(app, "ports-export");
    click(app, 950., export_action_y);
    assert_eq!(exports.take(), [(1, vec![])]);
    crate::tools::network::install_results(app, jobs);
    language(app, 1);
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    snapshot(app, "ports-en-min");
    ui.invoke_clear();
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");
    assert_eq!((ui.get_tcp(), ui.get_udp()), (0, 0));
    remote_ports(app, jobs);
}

fn remote_ports(app: &AppWindow, jobs: &crate::tools::Jobs) {
    use crate::{OpenPort, Results};
    use std::io::{ErrorKind, Read, Write};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    language(app, 0);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    go(app, "open_port");
    let ui = app.global::<OpenPort>();
    ui.set_mode(1);
    ui.invoke_mode_changed(1);
    assert!(ui.get_service_type());
    assert!(ui.get_port_description());
    assert!(ui.get_service_version());
    assert!(ui.get_http_status());
    assert!(ui.get_server_header());
    assert!(ui.get_tls_protocol());
    assert!(ui.get_http_features());
    assert!(ui.get_response_summary());
    assert_eq!(ui.get_headers().row_count(), 12);
    assert_eq!(ui.get_widths().row_count(), 12);
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");

    let check_error = |target: &str, ports: &str, concurrency: &str, timeout: &str, key: &str| {
        ui.set_target(target.into());
        ui.set_ports(ports.into());
        ui.set_concurrency(concurrency.into());
        ui.set_timeout(timeout.into());
        ui.invoke_run();
        assert!(!ui.get_busy(), "{key}");
        assert_eq!(ui.get_message(), key, "{target}");
        assert_eq!(ui.get_rows().row_count(), 0, "{key}");
    };
    check_error("", "80", "200", "350", "port.target_required");
    check_error("192.168.1.0/33", "80", "200", "350", "port.target_invalid");
    check_error("127.0.0.1, ::1", "80", "200", "350", "port.ipv4_only");
    check_error("192.168.1.0/13", "80", "200", "350", "port.too_many");
    check_error("127.0.0.1", "0", "200", "350", "port.invalid");
    check_error("127.0.0.1", "80", "0", "350", "port.concurrency_error");
    check_error("127.0.0.1", "80", "200", "99", "port.timeout_error");
    check_error("127.0.0.0/14", "1", "1", "350", "port.budget");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let http_port = listener.local_addr().unwrap().port().to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = stop.clone();
    let server = std::thread::spawn(move || {
        let response = b"HTTP/1.1 200 OK\r\nServer: Preview/1.0\r\nX-Powered-By: Preview\r\nContent-Type: text/plain\r\n\r\n";
        while !server_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    let mut request = [0u8; 512];
                    if let Ok(count) = stream.read(&mut request)
                        && request[..count].starts_with(b"HEAD ")
                    {
                        let _ = stream.write_all(response);
                    }
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    ui.set_target("127.0.0.0/30, 127.0.0.1".into());
    ui.set_ports(http_port.clone().into());
    ui.set_concurrency("8".into());
    ui.set_timeout("500".into());
    ui.set_service_type(true);
    ui.set_port_description(true);
    ui.set_service_version(true);
    ui.set_http_status(true);
    ui.set_server_header(true);
    ui.set_tls_protocol(true);
    ui.set_http_features(true);
    ui.set_response_summary(true);
    ui.invoke_options_changed();
    assert_eq!(ui.get_headers().row_count(), 12);
    assert_eq!(ui.get_widths().row_count(), 12);
    ui.invoke_run();
    assert!(ui.get_busy());
    ui.set_mode(0);
    ui.invoke_mode_changed(0);
    assert!(!ui.get_busy());
    assert_eq!(ui.get_headers().row_count(), 9);
    ui.set_mode(1);
    ui.invoke_mode_changed(1);
    assert!(ui.get_busy());
    assert_eq!(ui.get_headers().row_count(), 12);
    settle(jobs);
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(ui.get_message(), "net.done");
    assert_eq!((ui.get_tcp(), ui.get_udp()), (1, 0));
    assert_eq!((ui.get_completed(), ui.get_total()), (4, 4));
    let rows = ui.get_rows();
    assert_eq!(rows.row_count(), 1);
    let row = rows.row_data(0).unwrap();
    assert_eq!(row.cells.row_count(), 12);
    let open = crate::tools::tr(app, "port.open");
    for (index, expected) in [
        http_port.as_str(),
        open.as_str(),
        "TCP",
        "127.0.0.1",
        "HTTP",
        "HTTP/1.1 200 OK · Preview 1.0",
        "Preview 1.0",
        "200",
        "Preview/1.0",
        "",
        "HTTP/1.1; X-Powered-By: Preview; Content-Type: text/plain",
        "HTTP/1.1 200 OK",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            row.cells.row_data(index).unwrap(),
            expected,
            "非本机结果列 {index}"
        );
    }
    let headers = ui.get_headers();
    assert_eq!(
        headers.row_data(4).unwrap(),
        crate::tools::tr(app, "port.service_type")
    );
    assert_eq!(
        headers.row_data(5).unwrap(),
        crate::tools::tr(app, "port.port_description")
    );
    assert_eq!(
        headers.row_data(11).unwrap(),
        crate::tools::tr(app, "port.response_summary")
    );
    snapshot(app, "ports-remote");

    ui.set_service_type(false);
    ui.invoke_options_changed();
    assert_eq!(ui.get_headers().row_count(), 11);
    assert_eq!(ui.get_rows().row_data(0).unwrap().cells.row_count(), 11);
    assert_eq!(
        ui.get_headers().row_data(4).unwrap(),
        crate::tools::tr(app, "port.port_description")
    );
    assert_eq!(
        ui.get_rows()
            .row_data(0)
            .unwrap()
            .cells
            .row_data(4)
            .unwrap(),
        "HTTP/1.1 200 OK · Preview 1.0"
    );
    ui.set_service_type(true);
    ui.set_port_description(false);
    ui.invoke_options_changed();
    assert_eq!(ui.get_headers().row_count(), 11);
    assert_eq!(
        ui.get_rows()
            .row_data(0)
            .unwrap()
            .cells
            .row_data(4)
            .unwrap(),
        "HTTP"
    );
    ui.set_port_description(true);
    ui.invoke_options_changed();
    assert_eq!(ui.get_headers().row_count(), 12);
    assert_eq!(ui.get_rows().row_data(0).unwrap().cells.row_count(), 12);

    move_away(app);
    let before_select = snapshot(app, "ports-remote-before-select");
    click(app, 400., 279.);
    let selected = snapshot(app, "ports-remote-selected");
    assert_eq!(
        changed_pixels(&before_select, &selected, 252, 600, 1264, 712),
        0,
        "非本机选中行不应显示底部操作栏"
    );

    let exports = Rc::new(RefCell::new(Vec::new()));
    app.global::<Results>().on_output({
        let exports = exports.clone();
        move |_, _, ids, _, _, _, format| {
            exports
                .borrow_mut()
                .push((format, ids.iter().collect::<Vec<_>>()))
        }
    });
    right_click(app, 658., 279.);
    let menu = snapshot(app, "ports-remote-menu");
    assert_eq!(
        changed_pixels(&selected, &menu, 658, 446, 880, 471),
        0,
        "非本机右键菜单不应显示结束进程项"
    );
    click(app, 709., 361.);
    assert_eq!(exports.take(), [(0, vec![0])]);
    frame(app, "ports-remote-menu-closed", 160);
    right_click(app, 658., 279.);
    click(app, 709., 423.);
    frame(app, "ports-remote-export-entering", 1);
    snapshot(app, "ports-remote-export");
    let export_action_y = app
        .window()
        .size()
        .to_logical(app.window().scale_factor())
        .height
        - 254.;
    click(app, 950., export_action_y);
    assert_eq!(exports.take(), [(1, vec![0])]);
    frame(app, "ports-remote-export-closed", 160);

    language(app, 1);
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    snapshot(app, "ports-remote-en-min");
    assert_eq!(
        ui.get_headers().row_data(4).unwrap(),
        crate::tools::tr(app, "port.service_type")
    );
    ui.set_mode(0);
    ui.invoke_mode_changed(0);
    assert_eq!(ui.get_headers().row_count(), 9);
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");
    assert_eq!((ui.get_tcp(), ui.get_udp()), (0, 0));
    ui.set_mode(1);
    ui.invoke_mode_changed(1);
    assert_eq!(ui.get_rows().row_count(), 1);
    assert_eq!(ui.get_message(), "net.done");
    assert_eq!((ui.get_tcp(), ui.get_udp()), (1, 0));
    ui.invoke_clear();
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");
    assert_eq!((ui.get_tcp(), ui.get_udp()), (0, 0));
    assert_eq!((ui.get_completed(), ui.get_total()), (0, 0));
    ui.set_mode(0);
    ui.invoke_mode_changed(0);
    assert_eq!(ui.get_headers().row_count(), 9);
    assert_eq!(ui.get_rows().row_count(), 0);
    crate::tools::network::install_results(app, jobs);
}

fn proxy_batch(app: &AppWindow, jobs: &crate::tools::Jobs) {
    use std::{
        io::{BufRead, BufReader, ErrorKind, Write},
        net::{TcpListener, TcpStream},
        time::Instant,
    };

    go(app, "proxy_check");
    let ui = app.global::<ProxyCheck>();
    let original = ui.get_concurrency();
    assert_eq!(original, "16");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let rows = format!("http://demo:sample@{addr}\n").repeat(4);
    ui.set_text(format!("{rows}invalid").into());
    ui.invoke_parse();
    settle(jobs);
    assert_eq!(ui.get_invalid(), 1);
    let first = ui.get_rows().row_data(0).unwrap();
    assert_eq!(first.cells.row_count(), 10);
    assert_eq!(first.cells.row_data(2).unwrap(), "127.0.0.1");
    assert_eq!(first.cells.row_data(3).unwrap(), addr.port().to_string());
    assert_eq!(first.cells.row_data(4).unwrap(), "demo");
    assert_eq!(first.cells.row_data(5).unwrap(), "sample");
    snapshot(app, "proxy-batch");
    for invalid in ["0", "257", "abc"] {
        ui.set_concurrency(invalid.into());
        click(app, 1220., 26.);
        assert!(!ui.get_busy());
        assert_eq!(ui.get_message(), "proxy.concurrency_error");
    }
    ui.set_concurrency("2".into());
    click(app, 446., 399.);
    for (modifier, y) in [(Key::Shift, 467.), (Key::Control, 433.)] {
        let text = SharedString::from(modifier);
        app.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        click(app, 446., y);
        app.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    click(app, 1125., 26.);
    assert_eq!(ui.get_total(), 2);

    // 回环代理读完请求后等测试主动回复，确保两条连接确实同时在途
    let limit = Duration::from_secs(4);
    let accept = || {
        let start = Instant::now();
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(limit)).unwrap();
                    let mut prefix = [0];
                    match stream.peek(&mut prefix) {
                        Ok(0) => continue,
                        Ok(_) => break stream,
                        Err(error) => panic!("回环代理读取请求失败：{error}"),
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock && start.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("回环代理未收到请求：{e}"),
            }
        };
        stream.set_read_timeout(Some(limit)).unwrap();
        let mut authenticated = false;
        for line in BufReader::new(&stream).lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            authenticated |= line
                .to_ascii_lowercase()
                .starts_with("proxy-authorization: basic ");
        }
        assert!(authenticated, "本机代理未收到认证信息");
        stream
    };
    let reject = |mut stream: TcpStream| {
        stream
            .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
            .unwrap();
    };
    let pair = [accept(), accept()];
    pair.into_iter().for_each(reject);
    settle(jobs);
    for id in [0, 2] {
        let row = ui.get_rows().iter().find(|row| row.id == id).unwrap();
        assert!(row.cells.row_data(7).unwrap().parse::<f64>().is_ok());
        assert!(row.cells.row_data(8).unwrap().parse::<f64>().is_ok());
    }
    let auth = crate::tools::tr(app, "proxy.auth");
    let rejected = || {
        ui.get_rows()
            .iter()
            .filter(|r| r.cells.row_data(9).unwrap() == auth)
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(rejected(), [0, 2]);

    // 检测全部跳过无效行，每完成一项只补入一个新请求
    click(app, 1220., 26.);
    assert_eq!(ui.get_total(), 4);
    let first = accept();
    let _second = accept();
    reject(first);
    let _third = accept();
    let start = Instant::now();
    while ui.get_completed() == 0 {
        assert!(start.elapsed() < limit, "界面未刷新检测进度");
        std::thread::sleep(Duration::from_millis(2));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    let completed = rejected();
    assert_eq!(completed.len(), 1);
    click(app, 1220., 26.);
    assert_eq!(ui.get_message(), "tool.cancelled");
    assert!(!ui.get_busy());
    assert_eq!(ui.get_completed(), 1);
    assert_eq!(rejected(), completed);
    snapshot(app, "proxy-stopped");
    ui.set_concurrency(original);

    // 账号密码已经是普通可见列，复制和导出不得再经过特殊开关
    let exported = Rc::new(RefCell::new(Vec::new()));
    app.global::<Results>().on_output({
        let exported = exported.clone();
        move |headers, rows, _, _, header, col, format| {
            assert!(header);
            assert_eq!(col, -1);
            assert_eq!(headers.row_data(4).unwrap(), "用户名");
            assert_eq!(headers.row_data(5).unwrap(), "密码");
            let first = rows.row_data(0).unwrap();
            exported.borrow_mut().push((
                format,
                first.cells.row_data(4).unwrap().to_string(),
                first.cells.row_data(5).unwrap().to_string(),
            ));
        }
    });
    let results = app.global::<Results>();
    let headers = ModelRc::<SharedString>::new(VecModel::from(vec![
        "行号".into(),
        "协议".into(),
        "IP".into(),
        "端口".into(),
        "用户名".into(),
        "密码".into(),
        "状态".into(),
        "Ping 延迟 (ms)".into(),
        "TCP 延迟 (ms)".into(),
        "失败原因".into(),
    ]));
    results.invoke_output(
        headers.clone(),
        ui.get_rows(),
        Default::default(),
        Default::default(),
        true,
        -1,
        0,
    );
    results.invoke_output(
        headers,
        ui.get_rows(),
        Default::default(),
        Default::default(),
        true,
        -1,
        2,
    );
    assert_eq!(
        exported.take(),
        [
            (0, "demo".into(), "sample".into()),
            (2, "demo".into(), "sample".into())
        ]
    );
    crate::tools::network::install_results(app, jobs);
}
