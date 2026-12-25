use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, EditorBus, Gzip, Lorem, ThemeMode, Tools};
use base64::{Engine, engine::general_purpose::STANDARD};
use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};
use std::{cell::RefCell, io::Read, rc::Rc};

fn send(app: &AppWindow, slot: &str, value: &str) {
    app.global::<EditorBus>()
        .invoke_deliver(slot.into(), value.into());
    slint::platform::update_timers_and_animations();
}

fn gunzip(value: &str) -> String {
    let bytes = STANDARD.decode(value).unwrap();
    let mut result = String::new();
    flate2::read::MultiGzDecoder::new(bytes.as_slice())
        .read_to_string(&mut result)
        .unwrap();
    result
}

fn control(app: &AppWindow, value: &str) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, value);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn type_in_pane(app: &AppWindow, right: bool, value: &str) {
    let pane = &editor_panes(app)[usize::from(right)];
    click(app, pane.start + 80., 153.);
    control(app, "a");
    if value.is_empty() {
        key(app, Key::Backspace);
    } else {
        key(app, value);
    }
}

fn gzip(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "gzip");
    snapshot(app, "gzip-empty");
    let width = app
        .window()
        .size()
        .to_logical(app.window().scale_factor())
        .width;
    let gzip = app.global::<Gzip>();
    gzip.set_encoding(0);
    gzip.set_level(6);
    let text = "Casurea Tools\r\n中文 + 🦀\nGZip + Base64";
    send(app, "gzip", text);
    settle(jobs);
    assert!(gzip.get_error().is_empty() && gzip.get_has_result());
    assert!(!gzip.get_stale());
    let encoded = gzip.get_output();
    assert_eq!(gunzip(&encoded), text);
    assert_eq!(gzip.get_plain_bytes(), text.len().to_string());

    // 真正的按键编辑经过防抖和后台任务，不只调用算法或直接设置结果
    type_in_pane(app, false, "UI 中文");
    assert!(!gzip.get_reverse(), "编辑原文栏应自动压缩");
    settle(jobs);
    assert_eq!(gunzip(&gzip.get_output()), "UI 中文");
    let previous = gzip.get_output();
    type_in_pane(app, true, &encoded);
    assert!(gzip.get_reverse(), "编辑 Base64 栏应自动解压");
    assert!(gzip.get_stale());
    assert_eq!(gzip.get_output(), previous, "等待解压时保留旧结果");
    settle(jobs);
    assert_eq!(gzip.get_output(), text);
    assert!(!gzip.get_stale() && gzip.get_error().is_empty());
    type_in_pane(app, true, "AA=A");
    assert!(gzip.get_reverse() && gzip.get_stale());
    assert_eq!(gzip.get_output(), text);
    settle(jobs);
    assert!(!gzip.get_error().is_empty());
    assert_eq!(gzip.get_output(), text, "解压失败不能清空上次有效结果");
    type_in_pane(app, true, &encoded);
    go(app, "lorem");
    settle(jobs);
    assert_eq!(gzip.get_output(), text);
    go(app, "gzip");
    assert!(!gzip.get_stale());

    // 取消后再提交新任务，旧任务晚到不能覆盖当前结果
    let revision = gzip.get_revision();
    gzip.invoke_run("a".repeat(4 * 1024 * 1024).into(), false, false);
    gzip.invoke_cancel();
    assert!(!gzip.get_busy() && gzip.get_stale());
    assert!(!gzip.get_error().is_empty());
    assert_eq!(gzip.get_output(), text);
    type_in_pane(app, false, "latest");
    assert!(!gzip.get_reverse(), "解压后编辑原文栏应自动恢复压缩");
    settle(jobs);
    assert_eq!(gunzip(&gzip.get_output()), "latest");
    assert_eq!(gzip.get_revision(), revision.wrapping_add(1));
    gzip.invoke_run("pending".into(), false, true);
    assert!(gzip.get_busy() && gzip.get_stale());
    assert_eq!(gunzip(&gzip.get_output()), "latest");
    snapshot(app, "gzip-stopping");
    click(app, width - 44., 25.);
    assert!(!gzip.get_busy() && gzip.get_stale());
    assert_eq!(gunzip(&gzip.get_output()), "latest");

    // 解压后清空应恢复压缩方向，继续编辑可自动压缩空文本
    type_in_pane(app, true, &encoded);
    settle(jobs);
    assert!(gzip.get_reverse() && gzip.get_has_result());
    assert_eq!(gzip.get_output(), text);
    click(app, width - 44., 25.);
    assert!(!gzip.get_reverse());
    assert!(!gzip.get_has_result());
    assert!(gzip.get_error().is_empty() && gzip.get_output().is_empty());
    assert!(!gzip.get_busy() && !gzip.get_stale());
    type_in_pane(app, false, "empty text check");
    settle(jobs);
    type_in_pane(app, false, "");
    settle(jobs);
    assert!(gzip.get_has_result() && gzip.get_error().is_empty());
    assert_eq!(gunzip(&gzip.get_output()), "");
    assert_eq!(gzip.get_ratio(), "—");
    send(app, "gzip", text);
    settle(jobs);
    snapshot(app, "gzip-live");
}

fn lorem(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "lorem");
    let lorem = app.global::<Lorem>();
    lorem.set_kind(0);
    lorem.set_count("3".into());
    lorem.set_prefix(true);
    lorem.invoke_changed();
    snapshot(app, "lorem-empty");
    let width = app
        .window()
        .size()
        .to_logical(app.window().scale_factor())
        .width;
    click(app, width - 68., 25.);
    settle(jobs);
    assert!(lorem.get_error().is_empty());
    assert!(lorem.get_result().starts_with("Lorem ipsum dolor sit amet"));
    assert_eq!(lorem.get_result().split("\n\n").count(), 3);
    let valid = lorem.get_result();

    let copied = Rc::new(RefCell::new(String::new()));
    app.global::<Tools>().on_copy({
        let copied = copied.clone();
        move |value| *copied.borrow_mut() = value.to_string()
    });
    click(app, width - 61., 72.);
    assert_eq!(*copied.borrow(), valid.as_str());
    let weak = app.as_weak();
    app.global::<Tools>()
        .on_copy(move |text| weak.unwrap().invoke_copy(text));

    lorem.set_kind(1);
    lorem.set_count("4".into());
    lorem.invoke_changed();
    lorem.invoke_generate();
    assert!(!lorem.get_error().is_empty());
    assert!(lorem.get_stale());
    assert_eq!(lorem.get_result(), valid, "非法数量保留旧结果");
    lorem.set_count("5".into());
    lorem.invoke_generate();
    go(app, "gzip");
    settle(jobs);
    assert_eq!(lorem.get_result(), "Lorem ipsum dolor sit amet");
    go(app, "lorem");
    lorem.set_count("100000".into());
    lorem.invoke_generate();
    lorem.invoke_cancel();
    assert_eq!(lorem.get_result(), "Lorem ipsum dolor sit amet");
    assert!(lorem.get_stale() && !lorem.get_busy());
    lorem.set_kind(2);
    lorem.set_count("2".into());
    lorem.invoke_generate();
    settle(jobs);
    assert_eq!(lorem.get_result().matches('.').count(), 2);
    lorem.invoke_clear();
    assert!(lorem.get_result().is_empty() && lorem.get_error().is_empty());
    lorem.set_kind(0);
    lorem.set_count("3".into());
    lorem.invoke_generate();
    settle(jobs);
    snapshot(app, "lorem-live");
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let size = app.window().size();
    let theme = app.get_theme();
    let pure_black = app.get_pure_black();
    let collapsed = app.get_collapsed();
    let gzip_ui = app.global::<Gzip>();
    let gzip_options = (
        gzip_ui.get_reverse(),
        gzip_ui.get_encoding(),
        gzip_ui.get_level(),
    );
    let lorem_ui = app.global::<Lorem>();
    let lorem_options = (
        lorem_ui.get_kind(),
        lorem_ui.get_count(),
        lorem_ui.get_prefix(),
    );
    language(app, 0);
    app.set_collapsed(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    gzip(app, jobs);
    lorem(app, jobs);
    for (width, height, dimensions) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT, "default"),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT, "min"),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for (index, locale) in [(0, "zh"), (1, "en")] {
            language(app, index);
            for (theme, black, appearance) in [
                (ThemeMode::Light, false, "light"),
                (ThemeMode::Dark, false, "dark"),
                (ThemeMode::Dark, true, "black"),
            ] {
                app.set_theme(theme);
                app.set_pure_black(black);
                for page in ["gzip", "lorem"] {
                    go(app, page);
                    snapshot(app, &format!("{page}-{locale}-{dimensions}-{appearance}"));
                    if page == "gzip" {
                        gzip_ui.set_reverse(true);
                        snapshot(
                            app,
                            &format!("gzip-decompress-{locale}-{dimensions}-{appearance}"),
                        );
                        gzip_ui.set_reverse(false);
                    }
                }
            }
        }
    }
    gzip_ui.set_reverse(gzip_options.0);
    gzip_ui.set_encoding(gzip_options.1);
    gzip_ui.set_level(gzip_options.2);
    lorem_ui.set_kind(lorem_options.0);
    lorem_ui.set_count(lorem_options.1);
    lorem_ui.set_prefix(lorem_options.2);
    app.window().set_size(size);
    app.set_theme(theme);
    app.set_pure_black(pure_black);
    app.set_collapsed(collapsed);
    language(app, 0);
    app.set_page(entry);
}
