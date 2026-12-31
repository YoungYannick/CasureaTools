use super::helpers::*;
use crate::{AppWindow, EditorBus, Tools, Transform, TransformAction, TransformOptions};
use slint::{ComponentHandle, Model};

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
    light_layout(app);
    let transform = app.global::<Transform>();
    transform.set_document_output(1);
    deliver(app, "structured_data", "", jobs);
    deliver(app, "structured_data-result", "", jobs);
    click(app, 1106.0, 22.0);
    snapshot(app, "structured-empty-light");

    let example = r#"{"name":"Casurea","count":2}"#;
    deliver(app, "structured_data", example, jobs);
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
    let highlighted = snapshot(app, "structured-error-initial-light");
    let items = transform.get_items();
    let mut item = items.row_data(0).unwrap();
    item.error_line = 0;
    items.set_row_data(0, item);
    let area = [250, 130, 750, 350];
    let cleared = transition(
        app,
        &highlighted,
        area,
        20,
        "错误行高亮淡出",
        ["structured-error-leaving", "structured-error-cleared"],
    );
    let mut item = items.row_data(0).unwrap();
    item.error_line = 3;
    items.set_row_data(0, item);
    transition(
        app,
        &cleared,
        area,
        20,
        "错误行高亮淡入",
        ["structured-error-entering", "structured-error-light"],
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
    deliver(app, "structured_data", example, jobs);
    dark_and_compact(app, "structured");
    deliver(app, "structured_data", example, jobs);
    move_away(app);
    snapshot(app, "structured-en-compact");
    light_layout(app);
    deliver(app, "structured_data", "", jobs);
    deliver(app, "structured_data-result", "", jobs);
    app.global::<Tools>().on_copy(|_| true);
}
