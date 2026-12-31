use super::helpers::*;
use crate::AppWindow;
use crate::services::config::Window;
use slint::{ComponentHandle, Model};
use std::{cell::RefCell, rc::Rc};

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "radix");
    let copied = Rc::new(RefCell::new(Vec::new()));
    app.global::<crate::Tools>().on_copy({
        let copied = copied.clone();
        move |text| {
            copied.borrow_mut().push(text);
            true
        }
    });
    let radix = app.global::<crate::Radix>();
    let number = format!("123123{}", "1".repeat(110));
    radix.set_input(number.clone().into());
    radix.invoke_convert();
    settle(jobs);
    let values = radix.get_values().iter().collect::<Vec<_>>();
    assert_eq!(values[2], number);

    for (width, height) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        snapshot(app, &format!("radix-long-{width}"));
        for row in 0..5 {
            click(app, width as f32 - 43., 230. + row as f32 * 56.);
        }
        assert_eq!(
            copied.take(),
            values,
            "窗口宽度 {width} 时应可复制五行完整结果"
        );
    }
    radix.set_input("42".into());
    radix.invoke_convert();
    assert_eq!(radix.get_values().row_count(), 5, "计算期间不应闪空");
    click(app, Window::MIN_WIDTH as f32 - 43., 230.);
    assert!(copied.take().is_empty(), "计算期间不应复制旧结果");
    settle(jobs);
    assert_eq!(radix.get_values().row_data(2).unwrap(), "42");
    radix.set_input("42x".into());
    radix.invoke_convert();
    settle(jobs);
    assert!(!radix.get_issue().is_empty());
    assert_eq!(radix.get_values().row_count(), 0);
    radix.set_input("".into());
    radix.invoke_convert();
    assert!(radix.get_issue().is_empty());
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
}
