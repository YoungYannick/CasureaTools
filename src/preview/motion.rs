use super::helpers::*;
use crate::services::config::Window;
use crate::{AppWindow, MarkdownTool, Radix, ThemeMode};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalSize};

fn ctrl_key(app: &AppWindow, text: &str) {
    app.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    key(app, text);
    app.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
}

fn closing_overlays(app: &AppWindow) {
    go(app, "home");
    open_search(app);
    key(app, "s");
    key(app, "z");
    key(app, Key::Escape);
    key(app, Key::Return);
    assert_eq!(
        app.get_page().id.as_str(),
        "home",
        "搜索退场期间 Enter 不能提交已经取消的结果"
    );
    open_search(app);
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

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    app.set_theme(ThemeMode::Light);
    app.set_pure_black(false);
    app.set_collapsed(false);
    language(app, 0);
    app.window().set_size(LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    move_away(app);

    go(app, "home");
    snapshot(app, "motion-home-light");
    assert_eq!(
        snapshot_pixel(app, 9, 73),
        [0x20, 0x20, 0x20, 0xff],
        "首页选中指示条应完整显示"
    );
    go(app, "structured_data");
    frame(app, "sidebar-indicator-switching", 60);
    let leaving = snapshot_pixel(app, 9, 73);
    let entering = snapshot_pixel(app, 9, 144);
    assert!(
        leaving[0] > 0x20 && leaving[0] < 0xf8,
        "离开页面的选中指示条应淡出"
    );
    assert!(
        entering[0] > 0x20 && entering[0] < 0xf8,
        "新页面的选中指示条应淡入"
    );
    snapshot(app, "sidebar-indicator-switched");
    assert_eq!(
        snapshot_pixel(app, 9, 73),
        [0xf8, 0xf8, 0xf8, 0xff],
        "旧选中指示条应消失"
    );
    assert_eq!(
        snapshot_pixel(app, 9, 144),
        [0x20, 0x20, 0x20, 0xff],
        "新选中指示条应完整显示"
    );
    closing_overlays(app);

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
    snapshot(app, "motion-radix-light");
    let baseline = app.window().take_snapshot().unwrap();
    click(app, 1155., 24.);
    frame(app, "radix-check-unchecking", 60);
    let unchecking = app.window().take_snapshot().unwrap();
    let unchecking_box = snapshot_pixel(app, 1150, 19);
    assert!(
        unchecking_box[0] > 0x20 && unchecking_box[0] < 0xff,
        "取消勾选时复选框背景应平滑过渡"
    );
    assert!(
        changed_pixels(&baseline, &unchecking, 1172, 16, 1218, 34) > 5,
        "悬停时复选文字与背景应平滑过渡"
    );
    snapshot(app, "radix-check-unchecked");
    let unchecked = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&unchecking, &unchecked, 1172, 16, 1218, 34) > 5,
        "悬停颜色应继续过渡到最终状态"
    );
    assert_eq!(
        snapshot_pixel(app, 1150, 19),
        [0xff, 0xff, 0xff, 0xff],
        "取消勾选后背景应变为浅色"
    );
    click(app, 1155., 24.);
    frame(app, "radix-check-checking", 60);
    let checking_box = snapshot_pixel(app, 1150, 19);
    assert!(
        checking_box[0] > 0x20 && checking_box[0] < 0xff,
        "勾选时复选框背景应平滑过渡"
    );
    snapshot(app, "radix-check-checked");
    assert_eq!(
        snapshot_pixel(app, 1150, 19),
        [0x20, 0x20, 0x20, 0xff],
        "勾选后背景应恢复深色"
    );
    settle(jobs);

    radix.set_input("".into());
    snapshot(app, "radix-placeholder-visible");
    let visible = app.window().take_snapshot().unwrap();
    radix.set_input("7".into());
    frame(app, "radix-placeholder-hiding", 60);
    let hiding = app.window().take_snapshot().unwrap();
    snapshot(app, "radix-placeholder-hidden");
    let hidden = app.window().take_snapshot().unwrap();
    let mut sample = None;
    'outer: for y in 108..134 {
        for x in 430..520 {
            let offset = (y * visible.width() as usize + x) * 4;
            let value = visible.as_bytes()[offset];
            let gone = hidden.as_bytes()[offset];
            if value < 150 && gone > 230 {
                sample = Some((x, y, value, gone));
                break 'outer;
            }
        }
    }
    let (x, y, value, gone) = sample.expect("应找到占位文字像素");
    let offset = (y * hiding.width() as usize + x) * 4;
    let fading = hiding.as_bytes()[offset];
    assert!(
        fading > value && fading < gone,
        "占位文字隐藏时应在 120ms 内淡出"
    );
    radix.set_input("".into());
    frame(app, "radix-placeholder-showing", 60);
    let showing = app.window().take_snapshot().unwrap();
    let offset = (y * showing.width() as usize + x) * 4;
    let rising = showing.as_bytes()[offset];
    assert!(
        rising > value && rising < gone,
        "占位文字显示时应在 120ms 内淡入"
    );
    snapshot(app, "radix-placeholder-shown");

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
    snapshot(app, "editor-find-closed");
    let closed = app.window().take_snapshot().unwrap();
    ctrl_key(app, "f");
    frame(app, "editor-find-opening", 60);
    let opening = app.window().take_snapshot().unwrap();
    snapshot(app, "editor-find-open");
    let open = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&closed, &opening, 250, 130, 750, 220) > 50,
        "查找栏展开时应出现中间帧"
    );
    assert!(
        changed_pixels(&opening, &open, 250, 130, 750, 220) > 50,
        "查找栏展开动画应继续到最终状态"
    );
    key(app, "正");
    key(app, "文");
    frame(app, "editor-find-typed", 60);
    snapshot(app, "editor-find-typed-final");
    let typed = app.window().take_snapshot().unwrap();
    key(app, Key::Escape);
    frame(app, "editor-find-closing", 60);
    let closing = app.window().take_snapshot().unwrap();
    snapshot(app, "editor-find-closed-final");
    let closed_final = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&typed, &closing, 250, 130, 750, 220) > 50,
        "查找栏收起时应出现中间帧"
    );
    assert!(
        changed_pixels(&closing, &closed_final, 250, 130, 750, 220) > 50,
        "查找栏收起动画应继续到最终状态"
    );
}
