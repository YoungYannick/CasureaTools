use super::helpers::{advance, frame, move_pointer, pixel};
use crate::{ThemeMode, TrayMenuCategory, TrayMenuPage, TrayMenuWindow};
use slint::platform::Key;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

fn page(id: &str, label: &str, share: bool) -> TrayMenuPage {
    TrayMenuPage {
        id: id.into(),
        label: label.into(),
        share,
    }
}

fn category(label: &str, pages: Vec<TrayMenuPage>) -> TrayMenuCategory {
    TrayMenuCategory {
        label: label.into(),
        pages: model(pages),
    }
}

fn sync_size(menu: &TrayMenuWindow) {
    menu.window().set_size(slint::LogicalSize::new(
        menu.get_menu_width(),
        menu.get_menu_height(),
    ));
    advance(200);
}

fn click(menu: &TrayMenuWindow, x: f32, y: f32) {
    super::helpers::click(menu, x, y);
    sync_size(menu);
}

fn hover(menu: &TrayMenuWindow, x: f32, y: f32) {
    move_pointer(menu, x, y);
    sync_size(menu);
}

fn key(menu: &TrayMenuWindow, text: impl Into<SharedString>) {
    super::helpers::key(menu, text);
    sync_size(menu);
}

pub(super) fn check() {
    crate::app::verify_tray_menu_open();
    let menu = TrayMenuWindow::new().unwrap();
    menu.set_space_left(1000.0);
    menu.set_space_right(1000.0);
    menu.set_space_top(1000.0);
    menu.set_space_bottom(1000.0);
    let events = Rc::new(RefCell::new(Vec::<String>::new()));
    let layouts = Rc::new(RefCell::new(0usize));
    {
        let events = events.clone();
        menu.on_action(move |action| events.borrow_mut().push(format!("action:{action}")));
    }
    {
        let events = events.clone();
        menu.on_dismiss(move || events.borrow_mut().push("dismiss".into()));
    }
    {
        let layouts = layouts.clone();
        menu.on_layout_changed(move || *layouts.borrow_mut() += 1);
    }
    menu.set_window_title("Casurea Tools".into());
    menu.set_show_label("显示主窗口".into());
    menu.set_quick_stop_label("停止共享".into());
    menu.set_quick_stop_visible(true);
    menu.set_quick_stop_enabled(true);
    menu.set_categories(model(vec![
        category(
            "转换",
            vec![
                page("structured_data", "结构化数据", false),
                page("timestamp", "Unix 时间戳", false),
            ],
        ),
        category(
            "网络",
            vec![
                page("file_share", "文件共享", true),
                page("api", "API 调试", false),
            ],
        ),
    ]));
    menu.set_share_status("文件共享：运行中，3 人在线".into());
    menu.set_share_toggle_label("停止共享".into());
    menu.set_share_toggle_enabled(true);
    menu.set_share_home_label("打开共享首页".into());
    menu.set_share_home_enabled(true);
    menu.set_settings_label("设置".into());
    menu.set_exit_label("退出".into());
    menu.set_theme(ThemeMode::Light);
    menu.set_pure_black(false);
    menu.set_system_dark(false);
    menu.invoke_reset();
    assert_eq!(menu.get_menu_width(), 236.0);
    assert_eq!(menu.get_menu_height(), 231.0);
    sync_size(&menu);
    menu.show().unwrap();
    menu.invoke_focus_menu();
    assert_eq!(
        pixel(&frame(&menu, "tray-menu-light", 0), 220, 228),
        [0xfc, 0xfc, 0xfc, 0xff],
        "浅色托盘菜单应使用浅色卡片背景"
    );

    menu.set_theme(ThemeMode::Dark);
    menu.set_pure_black(true);
    assert_eq!(
        pixel(&frame(&menu, "tray-menu-black", 0), 220, 228),
        [0x09, 0x09, 0x09, 0xff],
        "纯黑托盘菜单应同步纯黑卡片背景"
    );

    menu.set_pure_black(false);
    assert_eq!(
        pixel(&frame(&menu, "tray-menu-dark", 0), 220, 228),
        [0x22, 0x22, 0x22, 0xff],
        "深色托盘菜单应同步深色卡片背景"
    );

    menu.set_theme(ThemeMode::Light);
    menu.set_pure_black(false);
    assert_eq!(
        pixel(&frame(&menu, "tray-menu-light-again", 0), 100, 20),
        [0xe7, 0xe7, 0xe7, 0xff],
        "切回浅色主题后托盘菜单项背景应立即更新"
    );

    move_pointer(&menu, 100., 95.);
    let mid_pixel = pixel(&frame(&menu, "tray-row-hover-060ms", 60), 100, 95);
    assert!(
        mid_pixel[0] > 0xe7 && mid_pixel[0] < 0xfc,
        "托盘菜单行悬停背景应平滑过渡，当前 {:?}",
        mid_pixel
    );
    advance(150);
    sync_size(&menu);
    hover(&menu, 100., 95.);
    assert_eq!(menu.get_menu_width(), 455.0, "悬停分类应展开二级菜单");
    let submenu = frame(&menu, "tray-menu-submenu", 0);
    assert_eq!(
        pixel(&submenu, 100, 20),
        [0xfc, 0xfc, 0xfc, 0xff],
        "展开二级菜单时一级菜单的显示主窗口项不应出现悬浮背景"
    );
    assert_eq!(
        pixel(&submenu, 100, 95),
        [0xe7, 0xe7, 0xe7, 0xff],
        "悬停分类项应保持选中背景"
    );
    assert_eq!(
        pixel(&submenu, 300, 20),
        [0, 0, 0, 0],
        "二级菜单应与所悬停选项对齐，不应出现在主菜单顶部"
    );
    assert_eq!(
        pixel(&submenu, 235, 90),
        [0xdc, 0xdc, 0xdc, 0xff],
        "二级菜单应显示与主题一致的边框"
    );
    assert_eq!(
        pixel(&submenu, 300, 200),
        [0, 0, 0, 0],
        "二级菜单应按内容高度显示，不应与主菜单等高"
    );

    hover(&menu, 100., 127.);
    hover(&menu, 300., 127.);
    assert_eq!(menu.get_menu_width(), 674.0, "悬停文件共享应展开三级菜单");
    let share = frame(&menu, "tray-menu-share", 0);
    assert_eq!(
        pixel(&share, 100, 20),
        [0xfc, 0xfc, 0xfc, 0xff],
        "展开三级菜单时一级菜单的显示主窗口项不应出现悬浮背景"
    );
    assert_eq!(
        pixel(&share, 500, 20),
        [0, 0, 0, 0],
        "三级菜单应与文件共享选项对齐，不应出现在主菜单顶部"
    );
    assert_eq!(
        pixel(&share, 454, 120),
        [0xdc, 0xdc, 0xdc, 0xff],
        "三级菜单应显示与主题一致的边框"
    );
    assert_eq!(
        pixel(&share, 500, 220),
        [0, 0, 0, 0],
        "三级菜单应按内容高度显示，不应与主菜单等高"
    );
    assert!(*layouts.borrow() > 0, "菜单展开时应通知重新定位");

    click(&menu, 500., 159.);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:toggle-share"],
        "点击共享启停应关闭菜单并触发对应动作"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 95.);
    assert_eq!(menu.get_menu_width(), 455.0);
    move_pointer(&menu, 200., 127.);
    advance(80);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "安全三角内短暂经过不应切换二级菜单"
    );
    move_pointer(&menu, 300., 127.);
    advance(250);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "经过紫色区域后应保持原分类二级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 95.);
    move_pointer(&menu, 200., 127.);
    advance(100);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "安全三角停留未满阈值时不应切换二级菜单"
    );
    advance(120);
    advance(200);
    move_pointer(&menu, 300., 127.);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "在紫色区域停留后应切换到新分类的二级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 95.);
    click(&menu, 200., 127.);
    move_pointer(&menu, 300., 127.);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "直接点击紫色区域内的一级选项应立即切换二级菜单"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    assert_eq!(menu.get_menu_width(), 455.0);
    move_pointer(&menu, 220., 147.);
    advance(80);
    move_pointer(&menu, 300., 135.);
    advance(250);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "经过蓝色区域进入文件共享行应保留分类菜单并展开三级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    move_pointer(&menu, 220., 147.);
    advance(100);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "蓝色区域停留未满阈值时不应关闭二级菜单"
    );
    advance(120);
    assert_eq!(
        menu.get_menu_width(),
        236.0,
        "在蓝色区域停留后应关闭当前二级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    hover(&menu, 300., 127.);
    assert_eq!(menu.get_menu_width(), 674.0);
    move_pointer(&menu, 420., 160.);
    advance(80);
    move_pointer(&menu, 500., 160.);
    advance(250);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "经过三级菜单紫色区域进入三级菜单应保持展开"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    hover(&menu, 300., 127.);
    move_pointer(&menu, 420., 160.);
    advance(100);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "三级菜单紫色区域停留未满阈值时不应切换"
    );
    advance(120);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "在三级菜单紫色区域停留后应切换到对应二级菜单项"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    hover(&menu, 300., 127.);
    move_pointer(&menu, 430., 190.);
    advance(80);
    move_pointer(&menu, 500., 190.);
    advance(250);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "经过三级菜单蓝色区域进入三级菜单应保持展开"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    hover(&menu, 300., 127.);
    move_pointer(&menu, 430., 190.);
    advance(100);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "三级菜单蓝色区域停留未满阈值时不应关闭"
    );
    advance(120);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "在三级菜单蓝色区域停留后应关闭三级菜单"
    );

    menu.invoke_reset();
    menu.set_submenu_left(true);
    sync_size(&menu);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();
    hover(&menu, 100., 95.);
    assert_eq!(menu.get_menu_width(), 455.0);
    let left = frame(&menu, "tray-menu-left", 0);
    assert_eq!(
        pixel(&left, 100, 20),
        [0, 0, 0, 0],
        "向左展开时二级菜单也应与所悬停选项对齐"
    );
    assert_eq!(
        pixel(&left, 219, 90),
        [0xdc, 0xdc, 0xdc, 0xff],
        "靠近屏幕右侧时二级菜单应向左展开"
    );
    menu.set_submenu_left(false);
    menu.invoke_reset();
    sync_size(&menu);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();

    menu.set_space_right(377.0);
    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 127.);
    hover(&menu, 300., 127.);
    assert_eq!(
        menu.get_menu_width(),
        613.0,
        "右侧空间不足时三级菜单应回叠到二级菜单上，窗口不应向左挤动"
    );
    let overlap = frame(&menu, "tray-menu-share-overlap", 0);
    assert_eq!(
        pixel(&overlap, 100, 20),
        [0xfc, 0xfc, 0xfc, 0xff],
        "三级菜单回叠时一级菜单位置应保持不变"
    );
    assert_eq!(
        pixel(&overlap, 235, 120),
        [0xdc, 0xdc, 0xdc, 0xff],
        "三级菜单回叠时二级菜单左边框应保持原位"
    );
    assert_eq!(
        pixel(&overlap, 390, 120),
        [0xe7, 0xe7, 0xe7, 0xff],
        "回叠应保留二级菜单可见部分"
    );
    assert_eq!(
        pixel(&overlap, 393, 120),
        [0xdc, 0xdc, 0xdc, 0xff],
        "三级菜单应在屏幕可用范围内向左回叠"
    );
    events.borrow_mut().clear();
    click(&menu, 500., 159.);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:toggle-share"],
        "回叠布局下三级菜单仍应正常触发操作"
    );
    events.borrow_mut().clear();

    menu.set_space_right(1000.0);
    menu.set_space_left(300.0);
    menu.set_submenu_left(true);
    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 127.);
    hover(&menu, 100., 127.);
    assert_eq!(
        menu.get_menu_width(),
        536.0,
        "左侧空间不足时三级菜单应回叠到二级菜单上，窗口不应向右挤动"
    );
    let left_overlap = frame(&menu, "tray-menu-share-left-overlap", 0);
    assert_eq!(
        pixel(&left_overlap, 300, 20),
        [0xdc, 0xdc, 0xdc, 0xff],
        "向左回叠时一级菜单左边框应保持原位"
    );
    assert_eq!(
        pixel(&left_overlap, 250, 120),
        [0xe7, 0xe7, 0xe7, 0xff],
        "向左回叠应保留二级菜单可见部分"
    );
    assert_eq!(
        pixel(&left_overlap, 0, 120),
        [0xdc, 0xdc, 0xdc, 0xff],
        "向左回叠的三级菜单应停在屏幕可用范围内"
    );

    menu.set_space_left(1000.0);
    menu.set_space_right(1000.0);
    menu.set_submenu_left(false);
    menu.invoke_reset();
    sync_size(&menu);

    menu.invoke_focus_menu();
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::RightArrow);
    assert_eq!(menu.get_menu_width(), 455.0, "右方向键应展开分类子菜单");
    key(&menu, Key::Return);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:nav:structured_data"],
        "回车应打开当前选中的工具"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    menu.invoke_focus_menu();
    menu.set_quick_stop_enabled(false);
    key(&menu, Key::DownArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::Return);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:nav:structured_data"],
        "禁用的一级菜单项应被方向键跳过"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    menu.invoke_focus_menu();
    menu.set_quick_stop_enabled(true);
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::Return);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:toggle-share"],
        "键盘应能进入文件共享三级菜单并触发启停"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    menu.invoke_focus_menu();
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::LeftArrow);
    key(&menu, Key::Return);
    key(&menu, Key::Return);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:toggle-share"],
        "左方向键应返回文件共享所在的二级菜单项"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    menu.invoke_focus_menu();
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::RightArrow);
    key(&menu, Key::LeftArrow);
    key(&menu, Key::LeftArrow);
    key(&menu, Key::DownArrow);
    key(&menu, Key::Return);
    assert_eq!(
        events.borrow().as_slice(),
        ["dismiss", "action:settings"],
        "左方向键应返回原分类并继续导航"
    );
    events.borrow_mut().clear();

    menu.invoke_reset();
    sync_size(&menu);
    menu.invoke_focus_menu();
    key(&menu, Key::Escape);
    assert_eq!(events.borrow().as_slice(), ["dismiss"], "Esc 应关闭菜单");
    let _ = menu.window().hide();
}
