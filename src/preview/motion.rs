use super::helpers::*;
use crate::{AppWindow, MarkdownTool, Radix};
use slint::ComponentHandle;
use slint::platform::Key;

fn closing_overlays(app: &AppWindow) {
    go(app, "home");
    control(app, "k");
    key(app, "s");
    key(app, "z");
    key(app, Key::Escape);
    key(app, Key::Return);
    assert_eq!(
        app.get_page().id.as_str(),
        "home",
        "搜索退场期间 Enter 不能提交已经取消的结果"
    );
    control(app, "k");
    key(app, "s");
    key(app, "z");
    key(app, Key::Return);
    assert_eq!(
        app.get_page().id.as_str(),
        "settings",
        "搜索退场期间 Ctrl+K 重开后应恢复输入与结果导航"
    );
    frame(app, "search-cancel-reopened-and-chosen", 180);

    app.set_collapsed(true);
    go(app, "home");
    snapshot(app, "sidebar-popup-before-cancel");
    click(app, 28., 110.);
    key(app, Key::DownArrow);
    key(app, Key::Escape);
    key(app, Key::Return);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(
        app.get_page().id.as_str(),
        "timestamp",
        "侧栏分类退场中用 Enter 重开后应恢复菜单键盘焦点"
    );
    go(app, "home");
    click(app, 28., 110.);
    key(app, Key::Escape);
    click(app, 150., 154.);
    assert_eq!(
        app.get_page().id.as_str(),
        "home",
        "侧栏分类退场期间不能点击旧菜单项导航"
    );
    frame(app, "sidebar-popup-cancelled-click", 180);
    app.set_collapsed(false);
    snapshot(app, "overlay-keyboard-restored");
}

fn sidebar_indicator(app: &AppWindow) {
    go(app, "home");
    assert_eq!(
        pixel(&snapshot(app, "motion-home-light"), 9, 73),
        [0x20, 0x20, 0x20, 0xff],
        "首页选中指示条应完整显示"
    );
    go(app, "structured_data");
    let switching = frame(app, "sidebar-indicator-switching", 60);
    let leaving = pixel(&switching, 9, 73);
    let entering = pixel(&switching, 9, 144);
    assert!(
        leaving[0] > 0x20 && leaving[0] < 0xf8,
        "离开页面的选中指示条应淡出"
    );
    assert!(
        entering[0] > 0x20 && entering[0] < 0xf8,
        "新页面的选中指示条应淡入"
    );
    let switched = snapshot(app, "sidebar-indicator-switched");
    assert_eq!(
        pixel(&switched, 9, 73),
        [0xf8, 0xf8, 0xf8, 0xff],
        "旧选中指示条应消失"
    );
    assert_eq!(
        pixel(&switched, 9, 144),
        [0x20, 0x20, 0x20, 0xff],
        "新选中指示条应完整显示"
    );
}

fn radix_controls(app: &AppWindow, jobs: &crate::tools::Jobs) {
    go(app, "radix");
    let radix = app.global::<Radix>();
    let from_base = radix.get_from_base();
    radix.set_from_base(10);
    snapshot(app, "select-keyboard-before-cancel");
    click(app, 350., 122.);
    key(app, Key::DownArrow);
    key(app, Key::Escape);
    key(app, Key::Return);
    assert_eq!(
        radix.get_from_base(),
        10,
        "Esc 后立即按 Enter 应重开下拉框，不能提交退场中的候选项"
    );
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(
        radix.get_from_base(),
        11,
        "退场中重开的下拉框应重新获得键盘焦点并从当前选项移动"
    );
    radix.set_from_base(from_base);
    settle(jobs);
    radix.set_input("42".into());
    radix.invoke_convert();
    settle(jobs);
    radix.set_upper(true);
    let baseline = snapshot(app, "motion-radix-light");
    click(app, 1155., 24.);
    let unchecking = frame(app, "radix-check-unchecking", 60);
    let unchecking_box = pixel(&unchecking, 1150, 19);
    assert!(
        unchecking_box[0] > 0x20 && unchecking_box[0] < 0xff,
        "取消勾选时复选框背景应平滑过渡"
    );
    assert!(
        changed_pixels(&baseline, &unchecking, 1172, 16, 1218, 34) > 5,
        "悬停时复选文字与背景应平滑过渡"
    );
    let unchecked = snapshot(app, "radix-check-unchecked");
    assert!(
        changed_pixels(&unchecking, &unchecked, 1172, 16, 1218, 34) > 5,
        "悬停颜色应继续过渡到最终状态"
    );
    assert_eq!(
        pixel(&unchecked, 1150, 19),
        [0xff, 0xff, 0xff, 0xff],
        "取消勾选后背景应变为浅色"
    );
    click(app, 1155., 24.);
    let checking_box = pixel(&frame(app, "radix-check-checking", 60), 1150, 19);
    assert!(
        checking_box[0] > 0x20 && checking_box[0] < 0xff,
        "勾选时复选框背景应平滑过渡"
    );
    assert_eq!(
        pixel(&snapshot(app, "radix-check-checked"), 1150, 19),
        [0x20, 0x20, 0x20, 0xff],
        "勾选后背景应恢复深色"
    );
    settle(jobs);
}

fn radix_placeholder(app: &AppWindow) {
    let radix = app.global::<Radix>();
    radix.set_input("".into());
    let visible = snapshot(app, "radix-placeholder-visible");
    radix.set_input("7".into());
    let hiding = frame(app, "radix-placeholder-hiding", 60);
    let hidden = snapshot(app, "radix-placeholder-hidden");
    let (x, y, value, gone) = (108..134)
        .flat_map(|y| (430..520).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let value = pixel(&visible, x, y)[0];
            let gone = pixel(&hidden, x, y)[0];
            (value < 150 && gone > 230).then_some((x, y, value, gone))
        })
        .expect("应找到占位文字像素");
    let fading = pixel(&hiding, x, y)[0];
    assert!(
        fading > value && fading < gone,
        "占位文字隐藏时应在 120ms 内淡出"
    );
    radix.set_input("".into());
    let rising = pixel(&frame(app, "radix-placeholder-showing", 60), x, y)[0];
    assert!(
        rising > value && rising < gone,
        "占位文字显示时应在 120ms 内淡入"
    );
    snapshot(app, "radix-placeholder-shown");
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    light_layout(app);
    move_away(app);
    sidebar_indicator(app);
    closing_overlays(app);
    radix_controls(app, jobs);
    radix_placeholder(app);

    go(app, "markdown");
    let markdown = app.global::<MarkdownTool>();
    markdown.set_view(0);
    markdown.set_forum(false);
    markdown.set_ansi(false);
    markdown.set_text("# 标题\n\n正文\n".into());
    markdown.invoke_invalidate();
    markdown.invoke_render();
    settle(jobs);
    snapshot(app, "motion-markdown-light");
    click(app, 400., 150.);
    let closed = snapshot(app, "editor-find-closed");
    control(app, "f");
    transition(
        app,
        &closed,
        [250, 130, 750, 220],
        50,
        "查找栏展开",
        ["editor-find-opening", "editor-find-open"],
    );
    key(app, "正");
    key(app, "文");
    frame(app, "editor-find-typed", 60);
    let typed = snapshot(app, "editor-find-typed-final");
    key(app, Key::Escape);
    transition(
        app,
        &typed,
        [250, 130, 750, 220],
        50,
        "查找栏收起",
        ["editor-find-closing", "editor-find-closed-final"],
    );
}
