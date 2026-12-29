use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, Jwt, ThemeMode, Tools};
use slint::{ComponentHandle, LogicalSize};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let copied = Rc::new(RefCell::new(String::new()));
    {
        let copied = copied.clone();
        app.global::<Tools>()
            .on_copy(move |text| *copied.borrow_mut() = text.to_string());
    }
    go(app, "jwt");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<Jwt>();
    snapshot(app, "jwt-empty-light");
    assert!(!ui.get_decoded());
    assert_eq!(ui.get_iat(), "");
    assert_eq!(ui.get_error(), "");

    let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJkZXZlbG9wZXIiLCJleHAiOjE3OTk5OTk5OTl9.4f8vQ1x7_c9e2";
    ui.set_token(token.into());
    ui.invoke_decode();
    settle(jobs);
    assert!(ui.get_decoded());
    assert!(ui.get_header().contains("\"alg\": \"HS256\""));
    assert!(ui.get_payload().contains("\"sub\": \"developer\""));
    assert_eq!(ui.get_raw_signature(), "4f8vQ1x7_c9e2");
    assert!(ui.get_exp().contains("UTC"));
    assert_eq!(ui.get_iat(), "");
    assert_eq!(ui.get_error(), "");
    snapshot(app, "jwt-decoded-light");

    click(app, 1240.0, 686.0);
    assert_eq!(copied.borrow().as_str(), "4f8vQ1x7_c9e2");
    move_away(app);

    ui.set_payload(
        ui.get_payload()
            .replace("\"developer\"", "\"reviewer\"")
            .into(),
    );
    ui.invoke_edited();
    assert_eq!(ui.get_error(), "");
    ui.invoke_reencode();
    settle(jobs);
    let reencoded = ui.get_token();
    assert!(reencoded.ends_with(".4f8vQ1x7_c9e2"));
    assert_eq!(reencoded.split('.').count(), 3);
    assert_eq!(ui.get_error(), "");
    snapshot(app, "jwt-reencoded-light");
    ui.set_token(reencoded);
    ui.invoke_decode();
    settle(jobs);
    assert!(ui.get_payload().contains("\"reviewer\""));

    ui.set_token("a.b".into());
    ui.invoke_decode();
    settle(jobs);
    assert!(!ui.get_decoded());
    assert!(ui.get_error().contains("3"), "{}", ui.get_error());
    snapshot(app, "jwt-error-light");
    ui.set_token("a.b.c".into());
    ui.invoke_decode();
    settle(jobs);
    assert!(ui.get_error().contains("Base64URL"), "{}", ui.get_error());
    ui.set_token("a".repeat(70 * 1024).into());
    ui.invoke_decode();
    settle(jobs);
    assert!(!ui.get_decoded());
    assert!(ui.get_error().contains("64 KiB"), "{}", ui.get_error());
    ui.invoke_clear();
    assert_eq!(ui.get_token(), "");
    assert!(!ui.get_decoded());
    assert_eq!(ui.get_error(), "");

    ui.set_token(token.into());
    ui.invoke_decode();
    settle(jobs);
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "jwt-dark");
    app.set_pure_black(true);
    snapshot(app, "jwt-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    ui.invoke_decode();
    settle(jobs);
    move_away(app);
    snapshot(app, "jwt-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    ui.invoke_clear();
    app.global::<Tools>().on_copy(|_| {});
}
