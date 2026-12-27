use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, Subnet, ThemeMode, Tools};
use slint::{ComponentHandle, LogicalSize, Model};
use std::cell::RefCell;
use std::rc::Rc;

fn type_into(app: &AppWindow, x: f32, y: f32, value: &str) {
    click(app, x, y);
    select_all(app);
    key(app, value);
}

pub(super) fn check(app: &AppWindow) {
    let copied = Rc::new(RefCell::new(String::new()));
    {
        let copied = copied.clone();
        app.global::<Tools>()
            .on_copy(move |text| *copied.borrow_mut() = text.to_string());
    }
    go(app, "subnet");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<Subnet>();
    snapshot(app, "subnet-empty-light");
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_error(), "");
    assert_eq!(ui.get_fields().row_count(), 0);
    assert_eq!(ui.get_family(), 0);

    type_into(app, 600.0, 122.0, "192.168.1.42/24");
    assert_eq!(ui.get_input(), "192.168.1.42/24");
    assert_eq!(ui.get_error(), "");
    assert!(ui.get_has_result());
    assert_eq!(ui.get_family(), 0);
    let fields = ui.get_fields();
    assert_eq!(fields.row_count(), 9);
    let values = (0..fields.row_count())
        .map(|index| fields.row_data(index).unwrap().value)
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            "192.168.1.0",
            "192.168.1.255",
            "255.255.255.0",
            "0.0.0.255",
            "192.168.1.1 – 192.168.1.254",
            "254",
            "256",
            "/24",
            "IPv4 · 私有地址",
        ]
    );
    snapshot(app, "subnet-ipv4-light");

    click(app, 1238.0, 217.0);
    assert_eq!(copied.borrow().as_str(), "192.168.1.0");

    type_into(app, 600.0, 122.0, "10.0.0.1/31");
    assert_eq!(ui.get_fields().row_data(5).unwrap().value, "2");
    assert_eq!(
        ui.get_fields().row_data(4).unwrap().value,
        "10.0.0.0 – 10.0.0.1"
    );

    type_into(app, 600.0, 122.0, "192.168.1.1/33");
    assert!(!ui.get_has_result());
    assert!(ui.get_error().contains("0–32"), "{}", ui.get_error());
    snapshot(app, "subnet-error-light");
    type_into(app, 600.0, 122.0, "999.1.1.1");
    assert_eq!(
        ui.get_error(),
        crate::tools::tr(app, "subnet.invalid_address")
    );
    type_into(app, 600.0, 122.0, &"a".repeat(140));
    assert!(ui.get_error().contains("过长"), "{}", ui.get_error());

    type_into(app, 600.0, 122.0, "2001:db8::1/64");
    assert_eq!(ui.get_error(), "");
    assert!(ui.get_has_result());
    assert_eq!(ui.get_family(), 1);
    let fields = ui.get_fields();
    assert_eq!(fields.row_count(), 7);
    let values = (0..fields.row_count())
        .map(|index| fields.row_data(index).unwrap().value)
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            "2001:db8::",
            "2001:db8::",
            "2001:db8::ffff:ffff:ffff:ffff",
            "/64",
            "18446744073709551616",
            "18446744073709551616",
            "IPv6 · 文档示例",
        ]
    );
    assert_eq!(fields.row_data(4).unwrap().note, "≈ 1.8447 × 10^19");
    snapshot(app, "subnet-ipv6-light");

    click(app, 1218.0, 24.0);
    assert!(ui.get_full_groups());
    let fields = ui.get_fields();
    assert_eq!(
        fields.row_data(0).unwrap().value,
        "2001:0db8:0000:0000:0000:0000:0000:0000"
    );
    assert_eq!(
        fields.row_data(2).unwrap().value,
        "2001:0db8:0000:0000:ffff:ffff:ffff:ffff"
    );
    snapshot(app, "subnet-ipv6-full-light");

    type_into(app, 600.0, 122.0, "::/0");
    let fields = ui.get_fields();
    assert_eq!(
        fields.row_data(4).unwrap().value,
        "340282366920938463463374607431768211456"
    );
    assert_eq!(fields.row_data(4).unwrap().note, "≈ 3.4028 × 10^38");
    assert_eq!(
        fields.row_data(2).unwrap().value,
        "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"
    );

    type_into(app, 600.0, 122.0, "192.168.1.1");
    assert_eq!(ui.get_error(), "");
    assert!(ui.get_has_result());
    assert_eq!(ui.get_family(), 0);
    assert_eq!(ui.get_fields().row_data(0).unwrap().value, "192.168.1.1");
    type_into(app, 600.0, 122.0, "::1/129");
    assert!(ui.get_error().contains("0–128"), "{}", ui.get_error());

    type_into(app, 600.0, 122.0, "2001:db8::1/64");
    assert_eq!(ui.get_error(), "");
    click(app, 1217.0, 122.0);
    assert_eq!(ui.get_input(), "");
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_fields().row_count(), 0);
    assert_eq!(ui.get_family(), 0);

    type_into(app, 600.0, 122.0, "2001:db8::1/64");
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "subnet-dark");
    app.set_pure_black(true);
    snapshot(app, "subnet-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    ui.invoke_changed();
    snapshot(app, "subnet-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    app.global::<Tools>().on_copy(|_| {});
}
