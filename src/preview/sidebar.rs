use super::helpers::*;
use crate::ThemeMode;
use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};
use std::time::Duration;

pub(super) fn chevrons_follow_expanded_state() {
    let app = app();
    app.window().set_size(slint::LogicalSize::new(1280., 720.));
    app.window().show().unwrap();

    // 只比较箭头内部的亮像素，避开边框、焦点和悬停底色
    let arrow = |x: usize, y: usize, elapsed: u64| {
        app.window().dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(700., 500.),
        });
        slint::platform::update_timers_and_animations();
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(elapsed));
        app.window().request_redraw();
        let image = app.window().take_snapshot().unwrap();
        let bytes = image.as_bytes();
        let mask = (y..y + 20)
            .flat_map(|row| {
                let image = &image;
                (x..x + 20).map(move |col| bytes[(row * image.width() as usize + col) * 4] > 40)
            })
            .collect::<Vec<_>>();
        assert!(
            mask.iter().filter(|pixel| **pixel).count() > 4,
            "应采集到箭头字形"
        );
        mask
    };
    let rotating = |from: &[bool], early: &[bool], late: &[bool], to: &[bool], name: &str| {
        assert!(
            early != from && early != to && late != from && late != to && early != late,
            "{name}应连续旋转，45ms 和 105ms 的中间帧应区别于起点、终点和彼此"
        );
    };

    let category_closed = arrow(200, 100, 250);
    frame(&app, "sidebar-chevron-closed", 0);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(200, 100, 0),
        category_closed,
        "分类展开应从原角度开始"
    );
    let early = arrow(200, 100, 45);
    frame(&app, "sidebar-chevron-045ms", 0);
    let late = arrow(200, 100, 60);
    frame(&app, "sidebar-chevron-105ms", 0);
    let category_open = arrow(200, 100, 250);
    frame(&app, "sidebar-chevron-open", 0);
    rotating(
        &category_closed,
        &early,
        &late,
        &category_open,
        "分类展开时箭头",
    );
    click(&app, 80., 110.);
    assert_eq!(
        arrow(200, 100, 0),
        category_open,
        "分类收起应从当前角度开始"
    );
    let early = arrow(200, 100, 45);
    let late = arrow(200, 100, 60);
    let closed = arrow(200, 100, 250);
    rotating(&category_open, &early, &late, &closed, "分类收起时箭头");
    assert_eq!(closed, category_closed, "再次收起分类后应恢复原方向");
    click(&app, 80., 110.);
    assert_eq!(arrow(200, 100, 0), category_closed);
    let turning = arrow(200, 100, 60);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(200, 100, 0),
        turning,
        "转动中反向收起应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(200, 100, 250), category_closed);

    go(&app, "settings");
    {
        let weak = app.as_weak();
        app.on_select_language(move |index| {
            if let Some(app) = weak.upgrade() {
                app.set_language(index);
            }
        });
    }
    let select_closed = arrow(1129, 320, 250);
    frame(&app, "select-chevron-closed", 0);
    click(&app, 1054., 328.);
    assert_eq!(
        arrow(1129, 320, 0),
        select_closed,
        "下拉框打开应从原角度开始"
    );
    let early = arrow(1129, 320, 45);
    frame(&app, "select-chevron-045ms", 0);
    let late = arrow(1129, 320, 60);
    frame(&app, "select-chevron-105ms", 0);
    let select_open = arrow(1129, 320, 250);
    frame(&app, "select-chevron-open", 0);
    rotating(
        &select_closed,
        &early,
        &late,
        &select_open,
        "下拉框打开时箭头",
    );
    key(&app, Key::Escape);
    assert_eq!(
        arrow(1129, 320, 0),
        select_open,
        "下拉框关闭应从当前角度开始"
    );
    let early = arrow(1129, 320, 45);
    let late = arrow(1129, 320, 60);
    let closed = arrow(1129, 320, 250);
    rotating(&select_open, &early, &late, &closed, "下拉框关闭时箭头");
    assert_eq!(closed, select_closed, "Esc 关闭下拉框后应恢复向下箭头");
    assert_eq!(app.get_language(), 0);
    key(&app, Key::Space);
    assert_eq!(arrow(1129, 320, 0), select_closed);
    let turning = arrow(1129, 320, 60);
    key(&app, Key::Escape);
    assert_eq!(
        arrow(1129, 320, 0),
        turning,
        "下拉框转动中关闭应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(1129, 320, 250), select_closed);

    // 关闭后焦点仍在选择器，空格应能重新展开
    key(&app, Key::Space);
    assert_eq!(
        arrow(1129, 320, 250),
        select_open,
        "键盘展开应与鼠标展开使用相同方向"
    );
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 1);
    assert_eq!(
        arrow(1129, 320, 250),
        select_closed,
        "提交选项后应恢复向下箭头"
    );
    click(&app, 1054., 328.);
    key(&app, Key::UpArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 0);

    click(&app, 1054., 328.);
    assert_eq!(arrow(1129, 320, 250), select_open);
    click(&app, 700., 500.);
    assert_eq!(
        arrow(1129, 320, 250),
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
        let idle = snapshot_pixel(&app, 220, 110);
        hover(&app, 100., 110.);
        snapshot(&app, &format!("sidebar-full-width-{name}"));
        let category = snapshot_pixel(&app, 220, 110);
        assert_ne!(category, idle, "{name} 分类悬停底色应延伸到原先扣宽的右缘");
        hover(&app, 100., 615.);
        assert_eq!(
            category,
            snapshot_pixel(&app, 220, 615),
            "{name} 分类与设置项的悬停底色应使用相同宽度"
        );
    }

    // 右缘点击应仍属于选项，不因过去的滚动条预留而失效
    click(&app, 220., 110.);
    frame(&app, "sidebar-full-width-expanded", 250);
    click(&app, 220., 145.);
    assert_eq!(
        app.get_page().id.as_str(),
        "structured_data",
        "分类和工具行右缘均应可以点击"
    );

    app.window().set_size(slint::LogicalSize::new(960., 600.));
    go(&app, "base64_text");
    frame(&app, "sidebar-scroll-groups-expanded", 250);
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
        snapshot_pixel(&app, 220, 110),
        [0x15, 0x15, 0x15, 0xff],
        "出现滚动条后分类悬停背景仍应延伸到窄轨道左缘"
    );
    move_away(&app);
    snapshot(&app, "sidebar-scroll-top");
    let top = app.window().take_snapshot().unwrap();
    drag(&app, (225., 120.), (225., 440.));
    move_away(&app);
    snapshot(&app, "sidebar-scroll-dragged");
    let dragged = app.window().take_snapshot().unwrap();
    assert!(
        changed_pixels(&top, &dragged, 12, 98, 210, 450) > 100,
        "最右侧 6px 轨道拖动应滚动展开后的分类列表"
    );
    scroll(10000.);
    move_away(&app);
    snapshot(&app, "sidebar-scroll-wheel-restored");
    let restored = app.window().take_snapshot().unwrap();
    assert_eq!(
        changed_pixels(&top, &restored, 12, 98, 210, 450),
        0,
        "窄轨道上的滚轮应能将分类列表恢复到顶部"
    );
    click(&app, 225., 430.);
    move_away(&app);
    snapshot(&app, "sidebar-scroll-track-clicked");
    assert!(
        changed_pixels(
            &top,
            &app.window().take_snapshot().unwrap(),
            12,
            98,
            210,
            450
        ) > 100,
        "点击窄轨道空白处应滚动分类列表"
    );

    // 可视范围扩大到足以容纳内容后，原有负偏移应由 Flickable 自动回收
    app.window().set_size(slint::LogicalSize::new(960., 1600.));
    frame(&app, "sidebar-scroll-expanded-viewport", 250);
    app.window().set_size(slint::LogicalSize::new(960., 600.));
    snapshot(&app, "sidebar-scroll-resize-restored");
    assert_eq!(
        changed_pixels(
            &top,
            &app.window().take_snapshot().unwrap(),
            12,
            98,
            210,
            450
        ),
        0,
        "扩大可视范围后不应保留越界偏移或出现空白"
    );
    app.window().hide().unwrap();
}
