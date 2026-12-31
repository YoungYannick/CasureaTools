use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, EditorBus, Strings, Tools};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};
use std::{cell::RefCell, rc::Rc};

fn modifiers(app: &AppWindow, value: impl Into<SharedString>, shift: bool) {
    let window = app.window();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    if shift {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: Key::Shift.into(),
        });
    }
    key(app, value);
    if shift {
        window.dispatch_event(WindowEvent::KeyReleased {
            text: Key::Shift.into(),
        });
    }
    window.dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn select_right(app: &AppWindow, count: usize) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    for _ in 0..count {
        key(app, Key::RightArrow);
    }
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
}

fn send(app: &AppWindow, text: &str, jobs: &crate::tools::Jobs) {
    app.global::<EditorBus>()
        .invoke_deliver("strings.source".into(), text.into());
    slint::platform::update_timers_and_animations();
    settle(jobs);
}

fn focus_original(app: &AppWindow) {
    click(app, editor_panes(app)[0].start + 85., 150.);
}

fn transaction(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let ui = app.global::<Strings>();
    ui.set_category(0);
    ui.set_operation(2);
    ui.set_scope(1);
    send(app, "aßǰz", jobs);
    focus_original(app);
    modifiers(app, Key::End, false);
    key(app, "!");
    settle(jobs);
    assert_eq!(ui.get_source(), "aßǰz!");
    modifiers(app, Key::Home, false);
    key(app, Key::RightArrow);
    select_right(app, 2);
    settle(jobs);
    assert_eq!((ui.get_anchor(), ui.get_cursor()), (1, 5));
    assert!(ui.get_ready());
    assert_eq!(ui.get_output(), "aSSJ\u{30c}z!");
    assert_eq!(ui.get_source(), "aßǰz!", "预览不得提前改写原文");
    snapshot(app, "strings-unicode-preview");
}

fn ranges_and_stale(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let ui = app.global::<Strings>();
    ui.set_category(1);
    ui.set_operation(0);
    ui.set_scope(1);
    send(app, "z\nb\nKEEP", jobs);
    focus_original(app);
    modifiers(app, Key::Home, false);
    key(app, Key::RightArrow);
    select_right(app, 3);
    settle(jobs);
    assert_eq!((ui.get_anchor(), ui.get_cursor()), (1, 4));
    assert!(ui.get_ready());
    assert_eq!(
        ui.get_output(),
        "b\nz\nKEEP",
        "末端位于下一行首时不得排序该行"
    );
    settle(jobs);
    assert_eq!(ui.get_source(), "z\nb\nKEEP");
    assert_eq!((ui.get_anchor(), ui.get_cursor()), (1, 4));

    ui.set_category(0);
    ui.set_operation(2);
    ui.set_scope(0);
    send(app, "old", jobs);
    assert_eq!(ui.get_output(), "OLD");
    app.global::<EditorBus>()
        .invoke_deliver("strings.source".into(), "new".into());
    slint::platform::update_timers_and_animations();
    assert!(!ui.get_ready(), "输入变化立即使旧预览失效");
    assert_eq!(ui.get_output(), "OLD", "等待期间保留上次预览");
    assert_eq!(ui.get_source(), "new", "过期预览不得改写原文");
    settle(jobs);
    assert_eq!(ui.get_output(), "NEW");
    ui.set_scope(1);
    ui.invoke_invalidate();
    ui.invoke_run();
    settle(jobs);
    assert!(
        !ui.get_ready() && !ui.get_issue().is_empty(),
        "无选区不得退回全文预览"
    );
    assert_eq!(ui.get_source(), "new");
    ui.set_scope(0);
    ui.invoke_run();
    settle(jobs);
}

fn statistics_and_distribution(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let ui = app.global::<Strings>();
    ui.set_scope(0);
    ui.set_distribution_kind(1);
    ui.set_distribution_scope(0);
    ui.set_distribution_case(false);
    ui.set_filter("".into());
    send(app, "A\r\n😀", jobs);
    let stats = ui.get_full_stats();
    assert_eq!(stats.row_data(0).unwrap(), "3");
    assert_eq!(stats.row_data(3).unwrap(), "2");
    assert_eq!(stats.row_data(6).unwrap(), "7");
    focus_original(app);
    modifiers(app, "a", false);
    settle(jobs);
    assert_eq!(ui.get_selection_stats().row_data(0).unwrap(), "3");
    assert_eq!(ui.get_selection_stats().row_data(6).unwrap(), "7");
    assert!(
        ui.get_rows()
            .iter()
            .any(|row| row.content == "\r\n" && !row.label.contains(['\r', '\n']))
    );

    ui.set_distribution_kind(0);
    ui.set_sort_column(1);
    ui.set_descending(true);
    send(app, "A a b b b\n😀", jobs);
    assert_eq!(ui.get_rows().row_count(), 3);
    assert_eq!(ui.get_rows().row_data(0).unwrap().content, "b");
    assert_eq!(ui.get_rows().row_data(0).unwrap().share, "60.00%");
    let source = ui.get_source();
    ui.set_filter("a".into());
    ui.invoke_render_distribution();
    settle(jobs);
    assert_eq!(ui.get_rows().row_count(), 2);
    assert!(
        ui.get_rows()
            .iter()
            .all(|row| row.count == "1" && row.share == "20.00%")
    );
    let copied = Rc::new(RefCell::new(Vec::<SharedString>::new()));
    app.global::<Tools>().on_copy({
        let copied = copied.clone();
        move |text| {
            copied.borrow_mut().push(text);
            true
        }
    });
    ui.invoke_copy_distribution(false);
    settle(jobs);
    ui.set_selected_row(1);
    ui.invoke_copy_distribution(true);
    settle(jobs);
    assert_eq!(copied.borrow()[0], "A\t1\t20.00%\na\t1\t20.00%");
    assert_eq!(copied.borrow()[1], "a\t1\t20.00%");
    ui.invoke_copy_distribution(false);
    ui.invoke_invalidate();
    settle(jobs);
    assert_eq!(copied.borrow().len(), 2);
    assert!(!ui.get_analysis_ready() && !ui.get_busy() && !ui.get_ready());
    ui.set_distribution_case(true);
    ui.invoke_run();
    settle(jobs);
    assert_eq!(ui.get_rows().row_count(), 1);
    assert_eq!(ui.get_rows().row_data(0).unwrap().content, "a");
    assert_eq!(ui.get_rows().row_data(0).unwrap().count, "2");
    assert_eq!(ui.get_rows().row_data(0).unwrap().share, "40.00%");
    ui.set_filter("".into());
    ui.set_descending(false);
    ui.invoke_render_distribution();
    settle(jobs);
    assert_eq!(ui.get_rows().row_data(0).unwrap().content, "a");
    assert_eq!(ui.get_rows().row_data(1).unwrap().content, "b");
    assert_eq!(
        ui.get_source(),
        source,
        "分布合并、查找、排序和复制不能改写原文"
    );
    let expected_rows = ui.get_rows().row_count();
    for index in 0..16 {
        jobs.run(
            &format!("strings.hold-{index}"),
            move |token| {
                while token.check().is_ok() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Ok(())
            },
            |_, _| {},
        );
    }
    ui.invoke_render_distribution();
    let start = std::time::Instant::now();
    while ui.get_issue().is_empty() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "词频队列拒绝应显示失败提示"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(ui.get_issue(), crate::tools::tr(app, "tool.queue"));
    assert!(ui.get_analysis_ready(), "词频重绘失败后应恢复可操作状态");
    assert_eq!(
        ui.get_rows().row_count(),
        expected_rows,
        "失败时保留上次分布结果"
    );
    for index in 0..16 {
        jobs.cancel(&format!("strings.hold-{index}"));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let (probe_tx, probe_rx) = std::sync::mpsc::channel();
        jobs.run(
            "strings.queue-probe",
            |_| Ok::<(), crate::tools::Issue>(()),
            move |_, result| {
                let _ = probe_tx.send(result.is_ok());
            },
        );
        let accepted = loop {
            slint::quit_event_loop().unwrap();
            slint::run_event_loop_until_quit().unwrap();
            slint::platform::update_timers_and_animations();
            if let Ok(accepted) = probe_rx.try_recv() {
                break accepted;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "持有队列许可的任务未释放"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        if accepted {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "词频队列未能恢复可用");
    }
    ui.invoke_render_distribution();
    settle(jobs);
    assert_eq!(ui.get_issue(), "", "重试成功后应清除分布失败提示");
    assert!(ui.get_analysis_ready());
    assert_eq!(ui.get_rows().row_count(), expected_rows);
    let rows = ui
        .get_rows()
        .iter()
        .map(|row| row.content)
        .collect::<Vec<_>>();
    go(app, "lorem");
    go(app, "strings");
    settle(jobs);
    assert_eq!(ui.get_source(), source);
    assert_eq!(
        ui.get_rows()
            .iter()
            .map(|row| row.content)
            .collect::<Vec<_>>(),
        rows
    );
    let weak = app.as_weak();
    app.global::<Tools>()
        .on_copy(move |text| weak.unwrap().invoke_copy(text));
    let width = app
        .window()
        .size()
        .to_logical(app.window().scale_factor())
        .width;
    click(app, width - 43., 25.);
    snapshot(app, "strings-distribution");
    click(app, width - 43., 25.);
}

fn large_editor_guards(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let ui = app.global::<Strings>();
    ui.set_category(0);
    ui.set_operation(2);
    ui.set_scope(0);
    let source = format!("prefix target suffix\r\n{}", "line\n".repeat(4200));
    send(app, &source, jobs);
    focus_original(app);
    modifiers(app, Key::Home, false);
    for _ in 0..7 {
        key(app, Key::RightArrow);
    }
    select_right(app, 6);
    key(app, Key::Backspace);
    assert_eq!(
        (ui.get_anchor(), ui.get_cursor()),
        (7, 7),
        "删除大文本选区后光标应留在选区起点"
    );
    key(app, "Z");
    settle(jobs);
    assert_eq!(ui.get_source().as_str(), source.replacen("target", "Z", 1));
    assert_eq!((ui.get_anchor(), ui.get_cursor()), (8, 8));
    modifiers(app, "z", false);
    assert_eq!(ui.get_source().as_str(), source.replacen("target", "", 1));
    modifiers(app, "y", false);
    assert_eq!(ui.get_source().as_str(), source.replacen("target", "Z", 1));
    modifiers(app, Key::End, false);
    key(app, "tail");
    assert_eq!(
        ui.get_source().as_str(),
        format!("{}tail", source.replacen("target", "Z", 1)),
        "片段末尾输入不能被光标回调重装的旧文本覆盖"
    );
    modifiers(app, "z", false);
    settle(jobs);
    assert_eq!(ui.get_source().as_str(), source.replacen("target", "Z", 1));
    snapshot(app, "editor-large-selection-deleted");

    let expected = ui.get_output();
    let copied = Rc::new(RefCell::new(SharedString::default()));
    app.global::<Tools>().on_copy({
        let copied = copied.clone();
        move |text| {
            *copied.borrow_mut() = text;
            true
        }
    });
    click(app, editor_panes(app)[1].start + 85., 150.);
    modifiers(app, "a", false);
    for key_value in [Key::Backspace, Key::Delete] {
        key(app, key_value);
    }
    for letter in ["x", "z", "y"] {
        modifiers(app, letter, false);
    }
    modifiers(app, "a", false);
    modifiers(app, "c", false);
    assert_eq!(
        *copied.borrow(),
        expected,
        "大文本只读结果不能被删除、剪切或撤销改写"
    );
    *copied.borrow_mut() = SharedString::default();
    ui.set_ready(false);
    slint::platform::update_timers_and_animations();
    modifiers(app, "c", false);
    modifiers(app, "x", false);
    assert!(
        copied.borrow().is_empty(),
        "大文本待更新结果不能绕过处理中复制限制"
    );
    ui.set_ready(true);
    let oversized_grapheme = format!("a{}", "\u{301}".repeat(40_000));
    send(app, &oversized_grapheme, jobs);
    focus_original(app);
    key(app, "blocked");
    assert_eq!(
        ui.get_source().as_str(),
        oversized_grapheme,
        "超长字素保留全文并禁止局部编辑"
    );
    snapshot(app, "editor-oversized-grapheme-blocked");
    modifiers(app, "a", false);
    modifiers(app, "c", false);
    assert_eq!(
        copied.borrow().as_str(),
        oversized_grapheme,
        "超长字素仍可复制全文"
    );
    key(app, Key::Backspace);
    key(app, "recovered");
    settle(jobs);
    assert_eq!(
        ui.get_source(),
        "recovered",
        "超长字素全选清空后应恢复普通编辑"
    );

    let cut_source = format!("{}tail", "line\n".repeat(4200));
    send(app, &cut_source, jobs);
    focus_original(app);
    modifiers(app, "a", false);
    let failed_copy = Rc::new(RefCell::new(0));
    {
        let failed_copy = failed_copy.clone();
        app.global::<Tools>().on_copy(move |_| {
            *failed_copy.borrow_mut() += 1;
            false
        });
    }
    modifiers(app, "x", false);
    assert_eq!(*failed_copy.borrow(), 1);
    assert_eq!(ui.get_source(), cut_source, "剪贴板写入失败时不能删除选区");
    assert_eq!(
        (ui.get_anchor(), ui.get_cursor()),
        (0, cut_source.len() as i32),
        "剪切失败后应保留原选区"
    );

    let weak = app.as_weak();
    app.global::<Tools>()
        .on_copy(move |text| weak.unwrap().invoke_copy(text));
    send(app, "last", jobs);
}

fn import_cancellation(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "IMPORTED CONTENT").unwrap();
    let ui = app.global::<Strings>();
    ui.set_source("before".into());
    crate::tools::drop_file(app, jobs, "strings.source", file.path().to_path_buf());
    ui.set_source("typed while reading".into());
    slint::platform::update_timers_and_animations();
    settle(jobs);
    assert_eq!(
        ui.get_source(),
        "typed while reading",
        "导入完成不能覆盖期间输入"
    );
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let size = app.window().size();
    let collapsed = app.get_collapsed();
    let theme = app.get_theme();
    let black = app.get_pure_black();
    let ui = app.global::<Strings>();
    let options = (
        ui.get_category(),
        ui.get_operation(),
        ui.get_scope(),
        ui.get_ignore_case(),
        ui.get_encoding(),
        ui.get_distribution_case(),
    );
    app.set_collapsed(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    language(app, 0);
    go(app, "strings");
    snapshot(app, "strings-initial");
    transaction(app, jobs);
    ranges_and_stale(app, jobs);
    large_editor_guards(app, jobs);
    import_cancellation(app, jobs);
    statistics_and_distribution(app, jobs);
    ui.set_scope(0);
    ui.set_category(0);
    ui.set_operation(2);
    for_each_layout(app, |variant| {
        send(app, "last", jobs);
        assert_eq!(ui.get_output(), "LAST", "{variant} 下预览应自动更新");
        assert_eq!(ui.get_source(), "last");
        snapshot(app, &format!("strings-{variant}"));
    });
    ui.set_category(options.0);
    ui.set_operation(options.1);
    ui.set_scope(options.2);
    ui.set_ignore_case(options.3);
    ui.set_encoding(options.4);
    ui.set_distribution_case(options.5);
    app.window().set_size(size);
    app.set_collapsed(collapsed);
    app.set_theme(theme);
    app.set_pure_black(black);
    language(app, 0);
    app.set_page(entry);
}
