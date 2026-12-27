use super::helpers::*;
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

    let category_closed = arrow(188, 100, 250);
    frame(&app, "sidebar-chevron-closed", 0);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(188, 100, 0),
        category_closed,
        "分类展开应从原角度开始"
    );
    let early = arrow(188, 100, 45);
    frame(&app, "sidebar-chevron-045ms", 0);
    let late = arrow(188, 100, 60);
    frame(&app, "sidebar-chevron-105ms", 0);
    let category_open = arrow(188, 100, 250);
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
        arrow(188, 100, 0),
        category_open,
        "分类收起应从当前角度开始"
    );
    let early = arrow(188, 100, 45);
    let late = arrow(188, 100, 60);
    let closed = arrow(188, 100, 250);
    rotating(&category_open, &early, &late, &closed, "分类收起时箭头");
    assert_eq!(closed, category_closed, "再次收起分类后应恢复原方向");
    click(&app, 80., 110.);
    assert_eq!(arrow(188, 100, 0), category_closed);
    let turning = arrow(188, 100, 60);
    click(&app, 80., 110.);
    assert_eq!(
        arrow(188, 100, 0),
        turning,
        "转动中反向收起应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(188, 100, 250), category_closed);

    go(&app, "settings");
    {
        let weak = app.as_weak();
        app.on_select_language(move |index| {
            if let Some(app) = weak.upgrade() {
                app.set_language(index);
            }
        });
    }
    let select_closed = arrow(1115, 320, 250);
    frame(&app, "select-chevron-closed", 0);
    click(&app, 1054., 328.);
    assert_eq!(
        arrow(1115, 320, 0),
        select_closed,
        "下拉框打开应从原角度开始"
    );
    let early = arrow(1115, 320, 45);
    frame(&app, "select-chevron-045ms", 0);
    let late = arrow(1115, 320, 60);
    frame(&app, "select-chevron-105ms", 0);
    let select_open = arrow(1115, 320, 250);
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
        arrow(1115, 320, 0),
        select_open,
        "下拉框关闭应从当前角度开始"
    );
    let early = arrow(1115, 320, 45);
    let late = arrow(1115, 320, 60);
    let closed = arrow(1115, 320, 250);
    rotating(&select_open, &early, &late, &closed, "下拉框关闭时箭头");
    assert_eq!(closed, select_closed, "Esc 关闭下拉框后应恢复向下箭头");
    assert_eq!(app.get_language(), 0);
    key(&app, Key::Space);
    assert_eq!(arrow(1115, 320, 0), select_closed);
    let turning = arrow(1115, 320, 60);
    key(&app, Key::Escape);
    assert_eq!(
        arrow(1115, 320, 0),
        turning,
        "下拉框转动中关闭应从当前角度衔接，不跳回端点"
    );
    assert_eq!(arrow(1115, 320, 250), select_closed);

    // 关闭后焦点仍在选择器，空格应能重新展开
    key(&app, Key::Space);
    assert_eq!(
        arrow(1115, 320, 250),
        select_open,
        "键盘展开应与鼠标展开使用相同方向"
    );
    key(&app, Key::DownArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 1);
    assert_eq!(
        arrow(1115, 320, 250),
        select_closed,
        "提交选项后应恢复向下箭头"
    );
    click(&app, 1054., 328.);
    key(&app, Key::UpArrow);
    key(&app, Key::Return);
    assert_eq!(app.get_language(), 0);

    click(&app, 1054., 328.);
    assert_eq!(arrow(1115, 320, 250), select_open);
    click(&app, 700., 500.);
    assert_eq!(
        arrow(1115, 320, 250),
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
}
