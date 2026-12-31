use super::helpers::*;
use crate::ThemeMode;
use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};

pub(super) fn chevrons_follow_expanded_state() {
    let app = app();
    app.window().set_size(slint::LogicalSize::new(1280., 720.));
    app.window().show().unwrap();

    // 只比较箭头内部的亮像素，避开边框、焦点和悬停底色
    let category = (200, 100, "sidebar-chevron");
    let select = (1129, 320, "select-chevron");
    let arrow = |(x, y, prefix): (usize, usize, &str), state: &str, elapsed: u64| {
        move_pointer(&app, 700., 500.);
        let image = frame(&app, &format!("{prefix}-{state}"), elapsed);
        let mask = (y..y + 20)
            .flat_map(|row| (x..x + 20).map(move |col| (col, row)))
            .map(|(col, row)| pixel(&image, col, row)[0] > 40)
            .collect::<Vec<_>>();
        assert!(
            mask.iter().filter(|pixel| **pixel).count() > 4,
            "应采集到箭头字形"
        );
        mask
    };
    let rotating = |target, from: &[bool], opening: bool, name: &str| {
        let step = |stage: &str, ms| {
            if opening {
                arrow(target, stage, ms)
            } else {
                arrow(target, &format!("closing-{stage}"), ms)
            }
        };
        assert_eq!(step("000ms", 0), from, "{name}应从当前角度开始");
        let early = step("045ms", 45);
        let late = step("105ms", 60);
        let to = step(if opening { "open" } else { "closed" }, 250);
        assert!(
            early != from && early != to && late != from && late != to && early != late,
            "{name}应连续旋转，45ms 和 105ms 的中间帧应区别于起点、终点和彼此"
        );
        to
    };

    let category_closed = arrow(category, "closed", 250);
    click(&app, 80., 110.);
    let category_open = rotating(category, &category_closed, true, "分类展开时箭头");
    click(&app, 80., 110.);
    let closed = rotating(category, &category_open, false, "分类收起时箭头");
    assert_eq!(closed, category_closed, "再次收起分类后应恢复原方向");
    click(&app, 80., 110.);
    assert_eq!(arrow(category, "reopening", 0), category_closed);
    let turning = arrow(category, "turning", 60);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(category, "reversing", 0),
        turning,
        "转动中反向收起应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(category, "restored", 250), category_closed);

    go(&app, "settings");
    {
        let weak = app.as_weak();
        app.on_select_language(move |index| {
            if let Some(app) = weak.upgrade() {
                app.set_language(index);
            }
        });
    }
    let select_closed = arrow(select, "closed", 250);
    click(&app, 1054., 328.);
    let select_open = rotating(select, &select_closed, true, "下拉框打开时箭头");
    key(&app, Key::Escape);
    let closed = rotating(select, &select_open, false, "下拉框关闭时箭头");
    assert_eq!(closed, select_closed, "Esc 关闭下拉框后应恢复向下箭头");
    assert_eq!(app.get_language(), 0);
    key(&app, Key::Space);
    assert_eq!(arrow(select, "reopening", 0), select_closed);
    let turning = arrow(select, "turning", 60);
    key(&app, Key::Escape);
    assert_eq!(
        arrow(select, "reversing", 0),
        turning,
        "下拉框转动中关闭应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(select, "restored", 250), select_closed);

    // 关闭后焦点仍在选择器，空格应能重新展开
    key(&app, Key::Space);
    assert_eq!(
        arrow(select, "keyboard-open", 250),
        select_open,
        "键盘展开应与鼠标展开使用相同方向"
    );
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 1);
    assert_eq!(
        arrow(select, "submitted", 250),
        select_closed,
        "提交选项后应恢复向下箭头"
    );
    click(&app, 1054., 328.);
    key(&app, Key::UpArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 0);

    click(&app, 1054., 328.);
    assert_eq!(arrow(select, "mouse-open", 250), select_open);
    click(&app, 700., 500.);
    assert_eq!(
        arrow(select, "outside-closed", 250),
        select_closed,
        "点击外部关闭下拉框后应恢复向下箭头"
    );

    click(&app, 1154., 586.);
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_log_level(), 3);
    assert!(
        category_closed != category_open && select_closed != select_open,
        "展开状态必须改变箭头方向：侧栏分类={}，普通下拉框={}",
        category_closed != category_open,
        select_closed != select_open
    );
    app.window().hide().unwrap();
    full_width_rows_and_narrow_scrollbar();
}

fn full_width_rows_and_narrow_scrollbar() {
    let app = app();
    app.window().set_size(slint::LogicalSize::new(1280., 720.));
    app.window().show().unwrap();
    for (theme, pure_black, name) in [
        (ThemeMode::Light, false, "light"),
        (ThemeMode::Dark, false, "dark"),
        (ThemeMode::Dark, true, "black"),
    ] {
        app.set_theme(theme);
        app.set_pure_black(pure_black);
        hover(&app, 700., 500.);
        let idle = pixel(&frame(&app, &format!("sidebar-idle-{name}"), 0), 220, 110);
        hover(&app, 100., 110.);
        let category = pixel(
            &snapshot(&app, &format!("sidebar-full-width-{name}")),
            220,
            110,
        );
        assert_ne!(category, idle, "{name} 分类悬停底色应延伸到原先扣宽的右缘");
        hover(&app, 100., 615.);
        assert_eq!(
            category,
            pixel(
                &frame(&app, &format!("sidebar-settings-{name}"), 0),
                220,
                615
            ),
            "{name} 分类与设置项的悬停底色应使用相同宽度"
        );
    }

    // 右缘点击应仍属于选项，不因过去的滚动条预留而失效
    click(&app, 220., 110.);
    snapshot(&app, "sidebar-full-width-expanded");
    click(&app, 220., 145.);
    assert_eq!(
        app.get_page().id.as_str(),
        "structured_data",
        "分类和工具行右缘均应可以点击"
    );

    app.window().set_size(slint::LogicalSize::new(960., 600.));
    go(&app, "base64_text");
    snapshot(&app, "sidebar-scroll-groups-expanded");
    go(&app, "home");
    let scroll = |delta_y| {
        app.window().dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(225., 200.),
            delta_x: 0.,
            delta_y,
        });
    };
    scroll(10000.);
    hover(&app, 100., 110.);
    assert_eq!(
        pixel(&frame(&app, "sidebar-scroll-hover", 0), 220, 110),
        [0x15, 0x15, 0x15, 0xff],
        "出现滚动条后分类悬停背景仍应延伸到窄轨道左缘"
    );
    move_away(&app);
    let top = snapshot(&app, "sidebar-scroll-top");
    let changes = |state: &str| {
        let after = snapshot(&app, &format!("sidebar-scroll-{state}"));
        changed_pixels(&top, &after, 12, 98, 210, 450)
    };
    drag(&app, (225., 120.), (225., 440.));
    move_away(&app);
    assert!(
        changes("dragged") > 100,
        "最右侧 6px 轨道拖动应滚动展开后的分类列表"
    );
    scroll(10000.);
    move_away(&app);
    assert_eq!(
        changes("wheel-restored"),
        0,
        "窄轨道上的滚轮应能将分类列表恢复到顶部"
    );
    click(&app, 225., 430.);
    move_away(&app);
    assert!(
        changes("track-clicked") > 100,
        "点击窄轨道空白处应滚动分类列表"
    );

    // 可视范围扩大到足以容纳内容后，原有负偏移应由 Flickable 自动回收
    app.window().set_size(slint::LogicalSize::new(960., 1600.));
    snapshot(&app, "sidebar-scroll-expanded-viewport");
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    assert_eq!(
        changes("resize-restored"),
        0,
        "扩大可视范围后不应保留越界偏移或出现空白"
    );
    app.window().hide().unwrap();
}
