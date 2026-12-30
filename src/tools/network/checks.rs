use super::{api, connections, proxy_check};
use crate::{
    ApiWorkbench, AppWindow, Connections, ProxyCheck,
    services::{config::LogLevel, log::Logger, path_service::fixture},
    tools::Jobs,
};
use slint::ComponentHandle;
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

fn settle(jobs: &Jobs) {
    let start = Instant::now();
    while jobs.busy() {
        assert!(start.elapsed() < Duration::from_secs(3), "网络日志回归超时");
        thread::sleep(Duration::from_millis(2));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
    }
}

fn assert_dialog_released(ui: &ApiWorkbench<'_>) {
    assert!(ui.get_dialog_kind().is_empty());
    assert!(ui.get_dialog_title().is_empty());
    assert!(ui.get_dialog_text().is_empty());
    assert!(ui.get_dialog_input().is_empty());
}

fn frame(app: &AppWindow, ms: u64) {
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
    slint::platform::update_timers_and_animations();
    app.window().request_redraw();
    app.window()
        .take_snapshot()
        .expect("对话框生命周期快照未生成");
}

// 使用独立窗口和 target 内的存储，避免覆盖主预览窗口的回调与持久化设置
pub(crate) fn verify_logging_lifecycle(runtime: &Handle) {
    static READS: AtomicUsize = AtomicUsize::new(0);
    READS.store(0, Relaxed);
    let app = AppWindow::new().unwrap();
    let (_directory, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Info);
    let jobs = Jobs::new(&app, runtime.clone()).with_logger(logger);
    let log_path = paths.logs.join(concat!(env!("CARGO_PKG_NAME"), ".log"));
    let read_log = || fs::read_to_string(&log_path).unwrap();
    connections::install_with(
        &app,
        &jobs,
        || match READS.fetch_add(1, Relaxed) {
            2 => Ok((Vec::new(), false)),
            _ => Err(()),
        },
        |_| Ok(()),
    );
    let mut page = app.get_page();
    page.id = "connections".into();
    app.set_page(page);
    let connections = app.global::<Connections>();
    for _ in 0..2 {
        connections.invoke_refresh();
        settle(&jobs);
    }
    assert_eq!(read_log().matches("connections.snapshot.failed").count(), 1);
    connections.invoke_refresh();
    settle(&jobs);
    assert!(connections.get_message().is_empty());
    connections.invoke_refresh();
    settle(&jobs);
    assert_eq!(read_log().matches("connections.snapshot.failed").count(), 2);
    connections.invoke_clear();
    connections.invoke_refresh();
    assert!(connections.get_busy());
    connections.invoke_leave();
    assert!(!connections.get_busy());
    settle(&jobs);
    assert!(connections.get_message().is_empty());
    assert_eq!(read_log().matches("connections.snapshot.failed").count(), 2);

    proxy_check::install(&app, &jobs);
    let proxy = app.global::<ProxyCheck>();
    proxy.set_concurrency("private-concurrency-must-stay-secret".into());
    proxy.invoke_check(Default::default());
    assert_eq!(proxy.get_message(), "proxy.concurrency_error");
    proxy.set_concurrency("1".into());
    proxy.set_timeout("private-timeout-must-stay-secret".into());
    proxy.invoke_check(Default::default());
    assert_eq!(proxy.get_message(), "proxy.timeout_error");

    let session = api::install(&app, &jobs, &paths);
    let mut page = app.get_page();
    page.id = "api".into();
    app.set_page(page);
    app.show().unwrap();
    frame(&app, 0);
    let api = app.global::<ApiWorkbench>();
    api.invoke_action("new-folder".into());
    api.set_dialog_title("private-title-must-stay-secret".into());
    api.set_dialog_text("private-detail-must-stay-secret".into());
    api.set_dialog_input("private-input-must-stay-secret".repeat(8).into());
    frame(&app, 150);
    api.invoke_action("dialog-cancel".into());
    frame(&app, 60);
    assert!(api.get_dialog_kind().is_empty());
    assert_eq!(api.get_dialog_title(), "private-title-must-stay-secret");
    assert_eq!(api.get_dialog_text(), "private-detail-must-stay-secret");
    assert!(!api.get_dialog_input().is_empty());
    frame(&app, 90);
    assert_dialog_released(&api);
    api.invoke_action("new-folder".into());
    api.set_dialog_input("private-input-must-stay-secret".repeat(8).into());
    frame(&app, 150);
    api.invoke_action("dialog-confirm".into());
    frame(&app, 60);
    assert!(api.get_dialog_kind().is_empty());
    assert!(!api.get_dialog_input().is_empty());
    frame(&app, 90);
    assert_dialog_released(&api);
    api.invoke_action("new-folder".into());
    frame(&app, 150);
    api.invoke_action("dialog-cancel".into());
    frame(&app, 60);
    api.invoke_action("new-folder".into());
    api.set_dialog_input("private-current-dialog-must-stay-secret".into());
    frame(&app, 150);
    api.invoke_action("dialog-unmounted".into());
    assert_eq!(api.get_dialog_kind(), "new-folder");
    assert_eq!(
        api.get_dialog_input(),
        "private-current-dialog-must-stay-secret"
    );
    api.invoke_action("dialog-cancel".into());
    frame(&app, 150);
    assert_dialog_released(&api);

    let text = read_log();
    assert_eq!(
        text.matches("[Warn] connections.snapshot.failed").count(),
        2
    );
    assert!(text.contains("[Warn] proxy.check.rejected reason=\"proxy.concurrency_error\""));
    assert!(text.contains("[Warn] proxy.check.rejected reason=\"proxy.timeout_error\""));
    assert!(text.contains("[Warn] api.workspace.save result=\"failed\" code=\"api.name\""));
    assert!(
        !text.contains("private-"),
        "诊断不得包含输入或隐藏对话框正文"
    );
    assert!(!text.contains("[Debug]"), "常规日志级别应保留模块失败诊断");
    session.shutdown().unwrap();
    jobs.shutdown();
    app.hide().unwrap();
}
