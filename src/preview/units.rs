use super::helpers::*;
use crate::services::config::{ToolPreferences, Window};
use crate::{AppWindow, ThemeMode, Tools, Units};
use slint::{ComponentHandle, LogicalSize, Model};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn check(app: &AppWindow) {
    let copied = Rc::new(RefCell::new(String::new()));
    {
        let copied = copied.clone();
        app.global::<Tools>()
            .on_copy(move |text| *copied.borrow_mut() = text.to_string());
    }
    go(app, "units");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    let ui = app.global::<Units>();
    let saved = Rc::new(RefCell::new(ToolPreferences::default()));
    app.global::<Tools>().on_settings({
        let weak = app.as_weak();
        let saved = saved.clone();
        move || crate::tools::update_preferences(&weak.unwrap(), &mut saved.borrow_mut())
    });
    snapshot(app, "units-empty-light");
    assert_eq!(ui.get_group(), 0);
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_units().row_count(), 13);
    assert_eq!(ui.get_error(), "");

    ui.set_value("1".into());
    ui.invoke_changed();
    assert!(ui.get_has_result());
    assert_eq!(ui.get_rows().row_count(), 13);
    assert_eq!(ui.get_rows().row_data(0).unwrap().unit, "B");
    assert_eq!(ui.get_rows().row_data(0).unwrap().result, "1");
    assert_eq!(ui.get_rows().row_data(7).unwrap().unit, "KiB");
    assert_eq!(ui.get_rows().row_data(7).unwrap().result, "0.0009765625");
    assert_eq!(ui.get_summary(), "1 B");
    snapshot(app, "units-storage-light");

    click(app, 400.0, 237.0);
    assert_eq!(copied.borrow().as_str(), "1 B");
    move_away(app);

    ui.set_value("1".into());
    ui.set_unit(6);
    ui.invoke_changed();
    assert_eq!(ui.get_rows().row_data(0).unwrap().result, "1e+18");
    assert_eq!(ui.get_rows().row_data(6).unwrap().result, "1");
    assert_eq!(
        ui.get_rows().row_data(0).unwrap().relation,
        "1 EB = 1,000,000,000,000,000,000 B"
    );

    ui.set_value("-1".into());
    ui.invoke_changed();
    assert!(!ui.get_has_result());
    assert_eq!(ui.get_error(), crate::tools::tr(app, "units.negative"));
    snapshot(app, "units-error-light");

    click(app, 1070.0, 22.0);
    move_away(app);
    assert_eq!(ui.get_group(), 1);
    assert_eq!(saved.borrow().units.group, 1);
    assert_eq!(ui.get_units().row_count(), 14);
    ui.set_value("10".into());
    ui.set_unit(3);
    ui.invoke_changed();
    assert_eq!(ui.get_rows().row_data(0).unwrap().result, "10,000,000,000");
    assert_eq!(ui.get_rows().row_data(8).unwrap().unit, "MB/s");
    assert_eq!(ui.get_rows().row_data(8).unwrap().result, "1,250");
    snapshot(app, "units-transfer-light");

    click(app, 1157.0, 22.0);
    move_away(app);
    assert_eq!(ui.get_group(), 2);
    assert_eq!(saved.borrow().units.group, 2);
    assert_eq!(ui.get_units().row_count(), 3);
    ui.set_value("24".into());
    ui.set_unit(0);
    ui.invoke_changed();
    assert_eq!(ui.get_rows().row_data(1).unwrap().result, "1.5");
    assert_eq!(ui.get_rows().row_data(2).unwrap().result, "1.5");
    snapshot(app, "units-css-light");
    ui.set_root_size("12".into());
    ui.set_parent_size("20".into());
    ui.invoke_changed();
    assert_eq!(ui.get_rows().row_data(1).unwrap().result, "2");
    assert_eq!(ui.get_rows().row_data(2).unwrap().result, "1.2");
    ui.set_root_size("0".into());
    ui.invoke_changed();
    assert_eq!(
        ui.get_error(),
        crate::tools::tr(app, "units.baseline_positive")
    );
    ui.set_root_size("12".into());
    ui.set_parent_size("16".into());
    ui.set_value("1".into());
    ui.set_unit(0);
    ui.invoke_changed();
    assert_eq!(
        ui.get_rows().row_data(1).unwrap().relation,
        "1 px ≈ 0.08333333333 rem"
    );
    app.set_theme(ThemeMode::Dark);
    snapshot(app, "units-css-dark");
    app.set_pure_black(true);
    snapshot(app, "units-css-black");
    app.window().set_size(LogicalSize::new(
        Window::MIN_WIDTH as f32,
        Window::MIN_HEIGHT as f32,
    ));
    language(app, 1);
    ui.invoke_changed();
    move_away(app);
    snapshot(app, "units-en-compact");
    language(app, 0);
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    ui.set_group(0);
    ui.set_value("".into());
    ui.set_unit(0);
    ui.invoke_changed();
    ui.invoke_clear();
    assert_eq!(ui.get_value(), "");
    assert_eq!(ui.get_unit(), 0);
    assert_eq!(ui.get_root_size(), "16");
    assert_eq!(ui.get_parent_size(), "16");
    assert!(!ui.get_has_result());
    assert_eq!(saved.borrow().units.unit, 0);
    assert_eq!(saved.borrow().units.root_size, "16");
    assert_eq!(saved.borrow().units.parent_size, "16");
    app.global::<Tools>().on_settings(|| {});
    app.global::<Tools>().on_copy(|_| {});
}
