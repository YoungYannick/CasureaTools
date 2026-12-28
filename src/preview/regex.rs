use super::helpers::*;
use crate::services::config::{ToolPreferences, Window};
use crate::{AppWindow, Regex, ThemeMode, Tools};
use slint::{ComponentHandle, LogicalSize, Model};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let copied = Rc::new(RefCell::new(String::new()));
    {
        let copied = copied.clone();
        app.global::<Tools>()
            .on_copy(move |text| *copied.borrow_mut() = text.to_string());
    }
    go(app, "regex");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<Regex>();
    snapshot(app, "regex-empty-light");
    assert_eq!(ui.get_matches().row_count(), 0);
    assert!(!ui.get_truncated());
    assert_eq!(ui.get_error(), "");
    let saved = Rc::new(RefCell::new(ToolPreferences::default()));
    app.global::<Tools>().on_settings({
        let weak = app.as_weak();
        let saved = saved.clone();
        move || crate::tools::update_preferences(&weak.unwrap(), &mut saved.borrow_mut())
    });
    click(app, 850.0, 119.0);
    assert!(ui.get_case_insensitive());
    assert!(saved.borrow().regex.case_insensitive);
    click(app, 850.0, 119.0);
    assert!(!ui.get_case_insensitive());
    assert!(!saved.borrow().regex.case_insensitive);
    move_away(app);

    ui.set_pattern(r"([A-Za-z0-9._%+-]+)@([A-Za-z0-9.-]+\.[A-Za-z]{2,})".into());
    ui.set_text("联系人: dev@example.com\n第二行: release@casurea.dev".into());
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 2);
    let first = ui.get_matches().row_data(0).unwrap();
    assert_eq!(first.display, "dev@example.com");
    assert_eq!(first.start, "11");
    assert_eq!(first.end, "26");
    assert_eq!(first.position, "1:6");
    assert!(first.groups.contains("1: dev"));
    assert!(first.groups.contains("2: example.com"));
    assert!(!ui.get_truncated());
    snapshot(app, "regex-matches-light");

    click(app, 400.0, 449.0);
    assert_eq!(copied.borrow().as_str(), "dev@example.com");
    move_away(app);

    ui.set_pattern("a*".into());
    ui.set_text("ba".into());
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 2);
    assert_eq!(ui.get_matches().row_data(0).unwrap().display, "(空)");
    assert!(!ui.get_truncated());
    snapshot(app, "regex-empty-matches-light");

    ui.set_pattern("(abc".into());
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 0);
    assert!(
        ui.get_error().contains("分组缺少右括号"),
        "{}",
        ui.get_error()
    );
    snapshot(app, "regex-error-light");

    ui.set_pattern("(?=abc)".into());
    ui.invoke_run();
    settle(jobs);
    assert!(ui.get_error().contains("前后查找"), "{}", ui.get_error());

    ui.set_pattern("hello".into());
    ui.set_text("HELLO\nhello".into());
    ui.set_case_insensitive(true);
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 2);
    ui.set_case_insensitive(false);
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 1);
    assert_eq!(ui.get_matches().row_data(0).unwrap().position, "2:1");

    ui.set_pattern("z+".into());
    ui.set_text("abc".into());
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 0);
    assert!(!ui.get_truncated());

    ui.set_pattern("a".into());
    ui.set_text("a".repeat(10050).into());
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_matches().row_count(), 10000);
    assert!(ui.get_truncated());

    ui.invoke_clear();
    assert_eq!(ui.get_pattern(), "");
    assert_eq!(ui.get_text(), "");
    assert_eq!(ui.get_matches().row_count(), 0);
    assert!(!ui.get_truncated());
    assert!(!saved.borrow().regex.case_insensitive);

    ui.set_pattern("hello".into());
    ui.set_text("HELLO\nhello".into());
    ui.set_case_insensitive(true);
    ui.invoke_run();
    settle(jobs);
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "regex-dark");
    app.set_pure_black(true);
    snapshot(app, "regex-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    ui.invoke_run();
    settle(jobs);
    move_away(app);
    snapshot(app, "regex-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    ui.invoke_clear();
    app.global::<Tools>().on_settings(|| {});
    app.global::<Tools>().on_copy(|_| {});
}
