use super::hotkeys::HotkeyRuntime;
use super::theme::apply_native_theme;
use super::{NOTICE_DURATION, SharedState, geometry, navigation};
use crate::AppWindow;
use crate::services::config::Window as WindowConfig;
use crate::services::jobs::Jobs;
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use std::time::Instant;

pub(super) async fn show_window(
    app: &AppWindow,
    saved: &WindowConfig,
    jobs: Jobs,
    shared: SharedState,
    hotkeys: HotkeyRuntime,
) -> Result<(), slint::PlatformError> {
    // Windows 在事件循环启动后创建隐藏窗口，先定位再显示，避免第一帧出现在系统默认位置
    #[cfg(windows)]
    let native = app.window().winit_window().await?;
    install_window_events(app, jobs, shared, hotkeys);
    #[cfg(windows)]
    if saved.remember {
        let primary = native.primary_monitor();
        let monitors = native
            .available_monitors()
            .map(|monitor| {
                let position = monitor.position();
                let size = monitor.size();
                geometry::Monitor {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                    scale: monitor.scale_factor(),
                    primary: primary.as_ref() == Some(&monitor),
                }
            })
            .collect::<Vec<_>>();
        let placement = geometry::restore(saved, &monitors);
        if let Some((x, y)) = placement.position {
            app.window()
                .set_position(slint::PhysicalPosition::new(x, y));
        }
        app.window().set_size(slint::LogicalSize::new(
            placement.width as f32,
            placement.height as f32,
        ));
        if placement.maximized {
            native.set_title(crate::product::NAME);
            crate::platform::show_maximized(&native);
        }
    }
    app.show()
}

pub(super) fn window_is_visible(app: &AppWindow) -> bool {
    app.window()
        .with_winit_window(|window| window.is_visible())
        .flatten()
        .unwrap_or(false)
}

pub(super) fn window_is_minimized(app: &AppWindow) -> bool {
    app.window()
        .with_winit_window(|window| window.is_minimized().unwrap_or(false))
        .unwrap_or(false)
}

pub(super) fn restore_main_window(app: &AppWindow, page: Option<&str>) {
    if let Some(page) = page {
        navigation::navigate(app, page);
    }
    let _ = app.show();
    app.window().with_winit_window(|window| {
        window.set_minimized(false);
        window.set_visible(true);
        window.focus_window();
    });
}

pub(super) fn install_window_events(
    app: &AppWindow,
    jobs: Jobs,
    shared: SharedState,
    hotkeys: HotkeyRuntime,
) {
    // 部分后端要在事件循环启动后才创建窗口，首次收到事件时补上标题栏主题
    let mut initialized = apply_native_theme(app);
    app.window().on_winit_window_event({
        let weak = app.as_weak();
        let mut drop_batch = crate::tools::Drops::default();
        move |_window, event| {
            if let Some(app) = weak.upgrade() {
                if hotkeys.handle_event(&app, &shared, event) {
                    return EventResult::PreventDefault;
                }
                drop_batch.handle(&app, &jobs, event);
            }
            if (!initialized || matches!(event, winit::event::WindowEvent::ThemeChanged(_)))
                && let Some(app) = weak.upgrade()
            {
                // 系统更改主题时，Windows 可能重置手动指定的窗口配色
                initialized = apply_native_theme(&app);
            }
            EventResult::Propagate
        }
    });
}

pub(super) fn current_geometry(app: &AppWindow) -> Option<geometry::Current> {
    let window = app.window();
    let scale = window.scale_factor().max(0.1);
    let size = slint::LogicalSize::from_physical(window.size(), scale);
    window
        .with_winit_window(|native| {
            let position = native.outer_position().ok()?;
            Some(geometry::Current {
                width: size.width.round() as u32,
                height: size.height.round() as u32,
                x: position.x,
                y: position.y,
                maximized: native.is_maximized(),
                minimized: native.is_minimized().unwrap_or(false),
            })
        })
        .flatten()
}

pub(super) fn save_window(app: &AppWindow, shared: &SharedState) {
    let mut state = shared.borrow_mut();
    if !state.config.window.remember {
        return;
    }
    let baseline = state.last_geometry.as_ref().unwrap_or(&state.config.window);
    let Some(candidate) =
        current_geometry(app).and_then(|current| geometry::merge(baseline, current))
    else {
        return;
    };
    if geometry::differs(&state.config.window, &candidate) {
        let mut next = state.config.clone();
        next.window = candidate;
        if state.persist(&next, "window").is_ok() {
            state.config = next;
        }
    }
}

pub(super) fn notify(app: &AppWindow, shared: &SharedState, message: String) {
    app.set_notice(message.into());
    shared.borrow_mut().notice_until = Some(Instant::now() + NOTICE_DURATION);
}
