use super::helpers::*;
use crate::{
    AppWindow, Connections, Results, Tools,
    platform::{LocalPort, ProcessIssue, TcpState},
    tools::{Jobs, network::connections},
};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

const PATH: &str = r"D:\Programs\Example\Network Client\bin\client.exe";
static READS: AtomicU32 = AtomicU32::new(0);
static CONFIRMED: AtomicU32 = AtomicU32::new(0);

// 截图与右键交互均使用独立的虚构快照，不访问系统进程
pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    connections::install_with(
        app,
        jobs,
        || {
            let n = READS.fetch_add(1, Relaxed);
            let first = LocalPort {
                name: "client.exe".into(),
                path: PATH.into(),
                pid: 5311 + 2 * n,
                started: Some(81),
                address: "192.0.2.18:51234".parse().unwrap(),
                remote: Some("198.51.100.4:443".parse().unwrap()),
                tcp: Some(TcpState::Established),
                issue: None,
                service: String::new(),
                description: String::new(),
            };
            let second = LocalPort {
                name: "server.exe".into(),
                path: r"D:\Tools\server.exe".into(),
                pid: 4131,
                address: "[::1]:8080".parse().unwrap(),
                remote: None,
                tcp: Some(TcpState::Listen),
                ..first.clone()
            };
            let udp = LocalPort {
                name: "resolver.exe".into(),
                path: r"D:\Tools\resolver.exe".into(),
                pid: 9157,
                address: "[fe80::123:4567:89ab:cdef%3]:5353".parse().unwrap(),
                tcp: None,
                ..second.clone()
            };
            let denied = LocalPort {
                pid: 7831,
                name: String::new(),
                path: String::new(),
                started: None,
                issue: Some(ProcessIssue::Denied),
                address: "0.0.0.0:5000".parse().unwrap(),
                ..udp.clone()
            };
            Ok((vec![first, second, udp, denied], false))
        },
        |owner| {
            CONFIRMED.store(owner.pid, Relaxed);
            Ok(())
        },
    );
}

pub(super) fn check(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Connections>();
    go(app, "connections");
    settle(jobs);
    assert_eq!(READS.load(Relaxed), 0, "进入页面不自动加载");
    assert!(!ui.get_active());
    assert_eq!(ui.get_rows().row_count(), 0);
    snapshot(app, "connections-idle");
    ui.invoke_refresh();
    settle(jobs);
    assert!(ui.get_active());
    assert_eq!(ui.get_interval_index(), 2);
    assert_eq!(ui.get_rows().row_count(), 4);
    for (index, ms) in [(2, 2000), (1, 1000), (3, 5000), (4, 10000)] {
        ui.set_interval_index(index);
        slint::platform::update_timers_and_animations();
        let reads = READS.load(Relaxed);
        advance(ms);
        settle(jobs);
        assert_eq!(READS.load(Relaxed), reads + 1, "刷新间隔 {ms}");
    }
    ui.set_interval_index(0);
    slint::platform::update_timers_and_animations();
    assert_eq!(ui.get_interval_index(), 0);
    let reads = READS.load(Relaxed);
    advance(12000);
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads);

    let copied = Rc::new(RefCell::new(String::new()));
    app.global::<Tools>().on_copy({
        let copied = copied.clone();
        move |text| {
            *copied.borrow_mut() = text.to_string();
            true
        }
    });
    let window = app.window();
    let search = |text: &str| {
        click(app, 900., 77.);
        control(app, "a");
        if text.is_empty() {
            key(app, Key::Backspace);
        } else {
            for ch in text.chars() {
                key(app, ch.to_string());
            }
        }
        settle(jobs);
    };
    search("CliEnt");
    snapshot(app, "connections-filter");
    click(app, 1160., 77.);
    let filtered = copied.take();
    assert_eq!(filtered.lines().count(), 1);
    assert!(filtered.contains("client.exe"));
    search("missing");
    snapshot(app, "connections-no-match");
    assert!(copied.borrow().is_empty());
    search("");
    snapshot(app, "connections-paused");
    assert_eq!(ui.get_rows().row_count(), 4);

    let modified_click = |modifier: Key, x: f32, y: f32| {
        let text = SharedString::from(modifier);
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        click(app, x, y);
        window.dispatch_event(WindowEvent::KeyReleased { text });
    };
    let menu = || right_click(app, 425., 150.);
    click(app, 425., 150.);
    modified_click(Key::Shift, 425., 218.);
    click(app, 1160., 77.);
    let selected = copied.take();
    assert_eq!(selected.lines().count(), 3, "Shift 连选三行");
    assert!(selected.contains("client.exe") && selected.contains("server.exe"));
    assert!(selected.contains("resolver.exe"));
    modified_click(Key::Control, 425., 184.);
    click(app, 1160., 77.);
    let selected = copied.take();
    assert_eq!(selected.lines().count(), 2, "Ctrl 取消中间行");
    assert!(selected.contains("client.exe") && selected.contains("resolver.exe"));
    assert!(!selected.contains("server.exe"));

    menu();
    snapshot(app, "connections-menu");
    click(app, 480., 170.);
    assert_eq!(copied.take(), PATH);
    menu();
    click(app, 480., 201.);
    assert_eq!(
        copied.take(),
        format!("{PATH}\r\n{}", r"D:\Tools\resolver.exe")
    );
    menu();
    click(app, 480., 232.);
    let selected = copied.take();
    assert_eq!(selected.lines().count(), 2);
    assert!(selected.contains("client.exe") && selected.contains("resolver.exe"));
    menu();
    click(app, 480., 263.);
    let with_header = copied.take();
    let mut lines = with_header.lines();
    let header = lines.next().unwrap();
    assert!(header.contains("进程名称") && header.contains("远程端口"));
    assert_eq!(lines.count(), 2);

    // 刷新后保留仍存在的选中行，移除已变化的连接
    ui.invoke_refresh();
    settle(jobs);
    click(app, 1160., 77.);
    let kept = copied.take();
    assert_eq!(kept.lines().count(), 1);
    assert!(kept.contains("resolver.exe"));

    let pid = || {
        ui.get_rows()
            .row_data(0)
            .unwrap()
            .cells
            .row_data(2)
            .unwrap()
            .parse::<u32>()
            .unwrap()
    };
    menu();
    click(app, 480., 325.);
    frame(app, "connections-confirm-entering", 1);
    snapshot(app, "connections-confirm");
    key(app, Key::Escape);
    snapshot(app, "connections-confirm-closed");
    click(app, 956., 450.);
    settle(jobs);
    assert_eq!(CONFIRMED.load(Relaxed), 0);
    let original = pid();
    menu();
    click(app, 480., 325.);
    advance(16);
    ui.invoke_refresh();
    settle(jobs);
    assert_ne!(pid(), original);
    assert_eq!(CONFIRMED.load(Relaxed), 0);
    click(app, 956., 450.);
    settle(jobs);
    assert_eq!(CONFIRMED.load(Relaxed), original);

    let exports = Rc::new(RefCell::new(Vec::new()));
    app.global::<Results>().on_output({
        let exports = exports.clone();
        move |_, _, ids, _, _, _, format| {
            exports
                .borrow_mut()
                .push((format, ids.iter().collect::<Vec<_>>()))
        }
    });
    let ids = || {
        [
            ui.get_rows().row_data(0).unwrap().id,
            ui.get_rows().row_data(1).unwrap().id,
        ]
    };
    click(app, 425., 150.);
    modified_click(Key::Control, 425., 184.);
    let selected_ids = ids();
    menu();
    click(app, 480., 294.);
    frame(app, "connections-export-entering", 1);
    snapshot(app, "connections-export-selected");
    click(app, 950., 470.);
    assert_eq!(exports.take(), [(2, selected_ids.to_vec())]);
    advance(160);
    click(app, 1230., 77.);
    snapshot(app, "connections-export");
    click(app, 950., 470.);
    assert_eq!(exports.take(), [(2, Vec::new())]);
    advance(160);
    crate::tools::network::install_results(app, jobs);

    // 切页保留列表、搜索、选中和列宽，只暂停自动刷新
    search("server");
    let table = |state: &str| {
        // 分隔线悬停会改变颜色，比较布局前先移开指针
        move_pointer(app, 800., 70.);
        frame(app, &format!("connections-table-{state}"), 0)
    };
    let before = table("before");
    drag(app, (378., 115.), (438., 115.));
    let resized = table("resized");
    assert!(changed_pixels(&before, &resized, 368, 100, 520, 132) > 20);
    assert!(changed_pixels(&before, &resized, 368, 134, 520, 190) > 20);
    ui.invoke_refresh();
    settle(jobs);
    assert_eq!(
        changed_pixels(&resized, &table("refreshed"), 368, 100, 520, 190),
        0
    );
    click(app, 425., 150.);
    click(app, 1160., 77.);
    assert!(copied.take().contains("server.exe"));
    ui.set_interval_index(2);
    slint::platform::update_timers_and_animations();
    let reads = READS.load(Relaxed);
    go(app, "home");
    settle(jobs);
    assert_eq!(ui.get_rows().row_count(), 4, "切页保留列表内容");
    assert!(ui.get_active(), "切页保留自动刷新状态");
    advance(4100);
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads, "离开页面暂停自动刷新");
    go(app, "connections");
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads, "返回页面不立即刷新");
    assert_eq!(ui.get_rows().row_count(), 4);
    assert!(ui.get_active());
    assert_eq!(
        changed_pixels(&resized, &table("restored"), 368, 100, 520, 132),
        0,
        "切页后保留列宽"
    );
    click(app, 1160., 77.);
    let kept = copied.take();
    assert_eq!(kept.lines().count(), 1);
    assert!(kept.contains("server.exe"));
    advance(2100);
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads + 1, "返回页面后恢复自动刷新");
    ui.set_interval_index(0);
    slint::platform::update_timers_and_animations();
    search("");
    let weak = app.as_weak();
    app.global::<Tools>()
        .on_copy(move |text| weak.unwrap().invoke_copy(text));

    let reads = READS.load(Relaxed);
    let zh_state = ui
        .get_rows()
        .row_data(0)
        .unwrap()
        .cells
        .row_data(9)
        .unwrap()
        .to_string();
    let zh_denied = ui
        .get_rows()
        .row_data(3)
        .unwrap()
        .cells
        .row_data(0)
        .unwrap()
        .to_string();
    language(app, 1);
    settle(jobs);
    assert_eq!(
        READS.load(Relaxed),
        reads,
        "暂停时切换语言不应重新读取系统连接"
    );
    assert_eq!(ui.get_rows().row_count(), 4);
    assert_eq!(
        ui.get_rows()
            .row_data(0)
            .unwrap()
            .cells
            .row_data(9)
            .unwrap(),
        "Established"
    );
    assert_eq!(
        ui.get_rows()
            .row_data(3)
            .unwrap()
            .cells
            .row_data(0)
            .unwrap(),
        "Access denied"
    );
    assert_eq!(
        ui.get_rows()
            .row_data(3)
            .unwrap()
            .cells
            .row_data(1)
            .unwrap(),
        "Access denied"
    );
    assert_eq!(
        ui.get_rows()
            .row_data(3)
            .unwrap()
            .cells
            .row_data(9)
            .unwrap(),
        "Stateless"
    );
    language(app, 0);
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads);
    assert_eq!(
        ui.get_rows()
            .row_data(0)
            .unwrap()
            .cells
            .row_data(9)
            .unwrap(),
        zh_state
    );
    assert_eq!(
        ui.get_rows()
            .row_data(3)
            .unwrap()
            .cells
            .row_data(0)
            .unwrap(),
        zh_denied
    );

    ui.invoke_clear();
    slint::platform::update_timers_and_animations();
    assert!(!ui.get_active());
    assert_eq!(ui.get_rows().row_count(), 0);
    assert_eq!(ui.get_message(), "");
    advance(2500);
    settle(jobs);
    assert_eq!(READS.load(Relaxed), reads);
    go(app, "home");
    settle(jobs);
}
