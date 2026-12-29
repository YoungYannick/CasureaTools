use crate::{ThemeMode, TrayMenuCategory, TrayMenuPage, TrayMenuWindow};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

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
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(200));
    slint::platform::update_timers_and_animations();
}

fn click(menu: &TrayMenuWindow, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    let window = menu.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
    sync_size(menu);
}

fn hover(menu: &TrayMenuWindow, x: f32, y: f32) {
    menu.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(x, y),
    });
    slint::platform::update_timers_and_animations();
    sync_size(menu);
}

fn move_pointer(menu: &TrayMenuWindow, x: f32, y: f32) {
    menu.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(x, y),
    });
    slint::platform::update_timers_and_animations();
}

fn wait(millis: u64) {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(millis));
    slint::platform::update_timers_and_animations();
}

fn key(menu: &TrayMenuWindow, text: impl Into<SharedString>) {
    let text = text.into();
    menu.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    menu.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
    sync_size(menu);
}

fn pixel(image: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, x: usize, y: usize) -> Vec<u8> {
    let offset = (y * image.width() as usize + x) * 4;
    image.as_bytes()[offset..offset + 4].to_vec()
}

fn capture(menu: &TrayMenuWindow, name: &str) {
    let image = menu.window().take_snapshot().expect("离屏快照未生成");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/preview")
        .join(format!("{name}.png"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_bytes()).unwrap();
}

pub(super) fn check() {
    crate::app::verify_tray_menu_open();
    let menu = TrayMenuWindow::new().unwrap();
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
    slint::platform::update_timers_and_animations();

    let light = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-light");
    assert_eq!(
        pixel(&light, 220, 228),
        vec![0xfc, 0xfc, 0xfc, 0xff],
        "浅色托盘菜单应使用浅色卡片背景"
    );

    menu.set_theme(ThemeMode::Dark);
    menu.set_pure_black(true);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();
    let black = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-black");
    assert_eq!(
        pixel(&black, 220, 228),
        vec![0x09, 0x09, 0x09, 0xff],
        "纯黑托盘菜单应同步纯黑卡片背景"
    );

    menu.set_pure_black(false);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();
    let dark = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-dark");
    assert_eq!(
        pixel(&dark, 220, 228),
        vec![0x22, 0x22, 0x22, 0xff],
        "深色托盘菜单应同步深色卡片背景"
    );

    menu.set_theme(ThemeMode::Light);
    menu.set_pure_black(false);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();
    let light_again = menu.window().take_snapshot().unwrap();
    assert_eq!(
        pixel(&light_again, 100, 20),
        vec![0xe7, 0xe7, 0xe7, 0xff],
        "切回浅色主题后托盘菜单项背景应立即更新"
    );

    let row_position = slint::LogicalPosition::new(100., 95.);
    menu.window().dispatch_event(WindowEvent::PointerMoved {
        position: row_position,
    });
    slint::platform::update_timers_and_animations();
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(60));
    slint::platform::update_timers_and_animations();
    let hover_mid = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-row-hover-060ms");
    let mid_pixel = pixel(&hover_mid, 100, 95);
    assert!(
        mid_pixel[0] > 0xe7 && mid_pixel[0] < 0xfc,
        "托盘菜单行悬停背景应平滑过渡，当前 {:?}",
        mid_pixel
    );
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(150));
    slint::platform::update_timers_and_animations();
    sync_size(&menu);
    hover(&menu, 100., 95.);
    assert_eq!(menu.get_menu_width(), 455.0, "悬停分类应展开二级菜单");
    let submenu = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-submenu");
    assert_eq!(
        pixel(&submenu, 100, 20),
        vec![0xfc, 0xfc, 0xfc, 0xff],
        "展开二级菜单时一级菜单的显示主窗口项不应出现悬浮背景"
    );
    assert_eq!(
        pixel(&submenu, 100, 95),
        vec![0xe7, 0xe7, 0xe7, 0xff],
        "悬停分类项应保持选中背景"
    );
    assert_eq!(
        pixel(&submenu, 300, 20),
        vec![0, 0, 0, 0],
        "二级菜单应与所悬停选项对齐，不应出现在主菜单顶部"
    );
    assert_eq!(
        pixel(&submenu, 235, 90),
        vec![0xdc, 0xdc, 0xdc, 0xff],
        "二级菜单应显示与主题一致的边框"
    );
    assert_eq!(
        pixel(&submenu, 300, 200),
        vec![0, 0, 0, 0],
        "二级菜单应按内容高度显示，不应与主菜单等高"
    );

    hover(&menu, 100., 127.);
    hover(&menu, 300., 127.);
    assert_eq!(menu.get_menu_width(), 674.0, "悬停文件共享应展开三级菜单");
    let share = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-share");
    assert_eq!(
        pixel(&share, 100, 20),
        vec![0xfc, 0xfc, 0xfc, 0xff],
        "展开三级菜单时一级菜单的显示主窗口项不应出现悬浮背景"
    );
    assert_eq!(
        pixel(&share, 500, 20),
        vec![0, 0, 0, 0],
        "三级菜单应与文件共享选项对齐，不应出现在主菜单顶部"
    );
    assert_eq!(
        pixel(&share, 454, 120),
        vec![0xdc, 0xdc, 0xdc, 0xff],
        "三级菜单应显示与主题一致的边框"
    );
    assert_eq!(
        pixel(&share, 500, 220),
        vec![0, 0, 0, 0],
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
    wait(80);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "安全三角内短暂经过不应切换二级菜单"
    );
    move_pointer(&menu, 300., 127.);
    wait(250);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "经过紫色区域后应保持原分类二级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 95.);
    move_pointer(&menu, 200., 127.);
    wait(100);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "安全三角停留未满阈值时不应切换二级菜单"
    );
    wait(120);
    wait(200);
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
    wait(80);
    move_pointer(&menu, 300., 135.);
    wait(250);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "经过蓝色区域进入文件共享行应保留分类菜单并展开三级菜单"
    );

    menu.invoke_reset();
    sync_size(&menu);
    hover(&menu, 100., 135.);
    move_pointer(&menu, 220., 147.);
    wait(100);
    assert_eq!(
        menu.get_menu_width(),
        455.0,
        "蓝色区域停留未满阈值时不应关闭二级菜单"
    );
    wait(120);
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
    wait(80);
    move_pointer(&menu, 500., 160.);
    wait(250);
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
    wait(100);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "三级菜单紫色区域停留未满阈值时不应切换"
    );
    wait(120);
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
    wait(80);
    move_pointer(&menu, 500., 190.);
    wait(250);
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
    wait(100);
    assert_eq!(
        menu.get_menu_width(),
        674.0,
        "三级菜单蓝色区域停留未满阈值时不应关闭"
    );
    wait(120);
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
    let left = menu.window().take_snapshot().unwrap();
    capture(&menu, "tray-menu-left");
    assert_eq!(
        pixel(&left, 100, 20),
        vec![0, 0, 0, 0],
        "向左展开时二级菜单也应与所悬停选项对齐"
    );
    assert_eq!(
        pixel(&left, 219, 90),
        vec![0xdc, 0xdc, 0xdc, 0xff],
        "靠近屏幕右侧时二级菜单应向左展开"
    );
    menu.set_submenu_left(false);
    menu.invoke_reset();
    sync_size(&menu);
    menu.window().request_redraw();
    slint::platform::update_timers_and_animations();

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
