use super::helpers::*;
use crate::AppWindow;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Model};
use std::time::Duration;

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let window = app.window();
    let [left, right] = editor_panes(app);
    let drag = |pane: &std::ops::Range<f32>| {
        let x = pane.end - 9.;
        let gutter = pane.start as usize + 6;
        // 只比较行号区域，避免将焦点、光标或滚动条的动画误认为内容移动
        let numbers = || {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
            window.request_redraw();
            let frame = window.take_snapshot().unwrap();
            frame
                .as_slice()
                .chunks(frame.width() as usize)
                .skip(150)
                .take(120)
                .flat_map(|row| &row[gutter..gutter + 30])
                .copied()
                .collect::<Vec<_>>()
        };
        let before = numbers();
        let button = PointerEventButton::Left;
        let position = slint::LogicalPosition::new(x, 170.);
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        let position = slint::LogicalPosition::new(x, 440.);
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(before != numbers(), "高亮结果的滚动条应可拖动，x={x}");
    };
    click(app, right.start + 120., 185.);
    drag(&left);

    // 点击 JSON 结果后全选、复制、替换，再粘贴原文触发反向转换
    click(app, left.start + 120., 180.);
    let ctrl = |letter| {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        key(app, letter);
        window.dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    };
    ctrl("a");
    ctrl("c");
    key(app, "x");
    ctrl("a");
    ctrl("v");
    settle(jobs);
    let rows = app.global::<crate::Transform>().get_items();
    let result = rows.iter().find(|row| row.id == "structured_data").unwrap();
    assert!(result.output.contains("entry99:"));
    drag(&right);
}
