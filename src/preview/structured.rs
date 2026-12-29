use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, EditorBus, ThemeMode, Tools, Transform, TransformAction, TransformOptions};
use slint::{ComponentHandle, LogicalSize, Model};

fn deliver(app: &AppWindow, slot: &str, value: &str, jobs: &crate::tools::Jobs) {
    app.global::<EditorBus>()
        .invoke_deliver(slot.into(), value.into());
    settle(jobs);
}

fn result(app: &AppWindow) -> crate::TransformResult {
    app.global::<Transform>().get_items().row_data(0).unwrap()
}

fn options(action: TransformAction, output_format: i32) -> TransformOptions {
    TransformOptions {
        action,
        reverse: false,
        mode: 0,
        encoding: 0,
        indent: 2,
        compact: false,
        padding: true,
        columns: 0,
        output_format,
    }
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "structured_data");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let transform = app.global::<Transform>();
    transform.set_document_output(1);
    deliver(app, "structured_data", "", jobs);
    deliver(app, "structured_data-result", "", jobs);
    click(app, 1106.0, 22.0);
    snapshot(app, "structured-empty-light");

    deliver(
        app,
        "structured_data",
        r#"{"name":"Casurea","count":2}"#,
        jobs,
    );
    let converted = result(app);
    assert!(converted.converted);
    assert_eq!(converted.error, "");
    assert_eq!(converted.status, "");
    assert_eq!(converted.detected_format, 0);
    assert!(converted.output.contains("name: Casurea"));
    snapshot(app, "structured-json-yaml-light");

    transform.set_document_output(2);
    deliver(
        app,
        "structured_data",
        r#"{"nested":{"a":1},"name":"Casurea"}"#,
        jobs,
    );
    let converted = result(app);
    assert!(converted.converted);
    assert_eq!(converted.error, "");
    assert_eq!(converted.detected_format, 0);
    assert!(converted.output.contains("name = \"Casurea\""));
    assert!(converted.output.contains("[nested]"));
    snapshot(app, "structured-json-toml-light");

    deliver(
        app,
        "structured_data",
        "nested:\n  a: 1\nname: Casurea\n",
        jobs,
    );
    let converted = result(app);
    assert!(converted.converted);
    assert_eq!(converted.error, "");
    assert_eq!(converted.detected_format, 1);
    assert!(converted.output.contains("[nested]"));

    transform.set_document_output(0);
    deliver(
        app,
        "structured_data",
        "name = \"Casurea\"\ncount = 2\n[server]\nport = 8080\n",
        jobs,
    );
    let converted = result(app);
    assert!(converted.converted);
    assert_eq!(converted.error, "");
    assert_eq!(converted.detected_format, 2);
    assert!(converted.output.contains("\"name\": \"Casurea\""));
    assert!(converted.output.contains("\"port\": 8080"));
    snapshot(app, "structured-toml-json-light");

    transform.set_document_output(1);
    deliver(app, "structured_data", "{\n  \"a\": \n}", jobs);
    let failed = result(app);
    assert!(!failed.error.is_empty());
    assert_eq!(failed.error_line, 3);
    snapshot(app, "structured-error-light");
    let highlighted = app.window().take_snapshot().unwrap();
    let items = transform.get_items();
    let mut item = items.row_data(0).unwrap();
    item.error_line = 0;
    items.set_row_data(0, item);
    frame(app, "structured-error-leaving", 60);
    let leaving = app.window().take_snapshot().unwrap();
    snapshot(app, "structured-error-cleared");
    let cleared = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&highlighted, &leaving, 250, 130, 750, 350) > 20
            && changed_pixels(&leaving, &cleared, 250, 130, 750, 350) > 20,
        "错误行高亮应在 120ms 内淡出"
    );
    let mut item = items.row_data(0).unwrap();
    item.error_line = 3;
    items.set_row_data(0, item);
    frame(app, "structured-error-entering", 60);
    let entering = app.window().take_snapshot().unwrap();
    snapshot(app, "structured-error-light");
    let restored = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&cleared, &entering, 250, 130, 750, 350) > 20
            && changed_pixels(&entering, &restored, 250, 130, 750, 350) > 20,
        "错误行高亮应在 120ms 内淡入"
    );

    transform.set_document_output(0);
    deliver(app, "structured_data", "when = 2026-01-02T03:04:05Z", jobs);
    let failed = result(app);
    assert!(failed.error.contains("日期时间"), "{}", failed.error);

    transform.set_document_output(1);
    transform.invoke_run(
        0,
        r#"{"a":1}"#.into(),
        options(TransformAction::Validate, 1),
    );
    settle(jobs);
    let validated = result(app);
    assert!(validated.valid);
    assert_eq!(validated.error, "");
    assert_eq!(validated.status, crate::tools::tr(app, "codec.valid"));
    assert_eq!(validated.detected_format, 0);

    transform.invoke_run(0, r#"{"a":1}"#.into(), options(TransformAction::Format, 1));
    settle(jobs);
    let formatted = result(app);
    assert_eq!(formatted.error, "");
    assert!(formatted.output.contains("a: 1"));

    transform.invoke_run(0, "a = 1".into(), options(TransformAction::Format, 0));
    settle(jobs);
    let unsupported = result(app);
    assert!(unsupported.error.contains("TOML"), "{}", unsupported.error);

    transform.set_document_output(1);
    deliver(app, "structured_data", "a: 1\n", jobs);
    let switched = result(app);
    assert_eq!(transform.get_document_output(), 0);
    assert_eq!(switched.detected_format, 1);
    assert!(switched.output.contains("\"a\": 1"));

    transform.set_document_output(1);
    deliver(
        app,
        "structured_data",
        r#"{"name":"Casurea","count":2}"#,
        jobs,
    );
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "structured-dark");
    app.set_pure_black(true);
    snapshot(app, "structured-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    deliver(
        app,
        "structured_data",
        r#"{"name":"Casurea","count":2}"#,
        jobs,
    );
    move_away(app);
    snapshot(app, "structured-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    deliver(app, "structured_data", "", jobs);
    deliver(app, "structured_data-result", "", jobs);
    app.global::<Tools>().on_copy(|_| {});
}
