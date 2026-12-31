use super::helpers::*;
use crate::AppWindow;
use slint::{ComponentHandle, Model};

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let [left, right] = editor_panes(app);
    let drag_scrollbar = |pane: &std::ops::Range<f32>, side: &str| {
        let x = pane.end - 9.;
        let gutter = pane.start as usize + 6;
        // 只比较行号区域，避免将焦点、光标或滚动条的动画误认为内容移动
        let before = snapshot(app, &format!("editor-scroll-{side}-before"));
        drag(app, (x, 170.), (x, 440.));
        let after = snapshot(app, &format!("editor-scroll-{side}-after"));
        assert!(
            changed_pixels(&before, &after, gutter, 150, gutter + 30, 270) > 0,
            "高亮结果的滚动条应可拖动，x={x}"
        );
    };
    click(app, right.start + 120., 185.);
    drag_scrollbar(&left, "left");

    // 点击 JSON 结果后全选、复制、替换，再粘贴原文触发反向转换
    click(app, left.start + 120., 180.);
    control(app, "a");
    control(app, "c");
    key(app, "x");
    control(app, "a");
    control(app, "v");
    settle(jobs);
    let rows = app.global::<crate::Transform>().get_items();
    let result = rows.iter().find(|row| row.id == "structured_data").unwrap();
    assert!(result.output.contains("entry99:"));
    drag_scrollbar(&right, "right");
}
