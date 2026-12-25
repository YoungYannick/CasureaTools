use crate::{AppWindow, ThemeMode};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit;

pub(super) fn apply_native_theme(app: &AppWindow) -> bool {
    let theme = match app.get_theme() {
        ThemeMode::Light => Some(winit::window::Theme::Light),
        ThemeMode::Dark => Some(winit::window::Theme::Dark),
        ThemeMode::System => None,
    };
    app.window()
        .with_winit_window(|window| {
            // 临时补丁：官方修复可用后删除下方的兼容模块并恢复以下原实现
            // window.set_theme(theme);
            // if theme.is_none() {
            //     app.set_system_dark(window.theme() == Some(winit::window::Theme::Dark));
            // }
            winit_theme_workaround::apply(app, window, theme);
            #[cfg(windows)]
            {
                use winit::platform::windows::{Color, WindowExtWindows};

                // Windows 11 的系统强调色可能覆盖标题栏，直接沿用工作区的灰阶
                let palette = app.global::<crate::Theme>();
                let rgb = |c: slint::Color| Color::from_rgb(c.red(), c.green(), c.blue());
                window.set_title_background_color(Some(rgb(palette.get_canvas())));
                window.set_title_text_color(rgb(palette.get_ink()));
            }
        })
        .is_some()
}

// 临时补丁：集中绕开 winit 0.30 的 Windows 应用主题判断问题，官方修复后可整模块删除
mod winit_theme_workaround {
    use super::*;

    pub(super) fn apply(
        app: &AppWindow,
        window: &winit::window::Window,
        theme: Option<winit::window::Theme>,
    ) {
        if theme.is_none() {
            #[cfg(windows)]
            {
                install_hook(app, window);
                app.set_system_dark(
                    apps_use_dark_theme()
                        .unwrap_or(window.theme() == Some(winit::window::Theme::Dark)),
                );
            }
            #[cfg(not(windows))]
            app.set_system_dark(window.theme() == Some(winit::window::Theme::Dark));
        }
        window.set_theme(theme);
        window.request_redraw();
    }

    #[cfg(windows)]
    static SYSTEM_THEME_HOOK: std::sync::atomic::AtomicPtr<SystemThemeHook> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

    #[cfg(windows)]
    struct SystemThemeHook {
        previous: isize,
        app: slint::Weak<AppWindow>,
    }

    #[cfg(windows)]
    fn install_hook(app: &AppWindow, window: &winit::window::Window) {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GWLP_WNDPROC, IsWindow, SetWindowLongPtrW},
        };

        if !SYSTEM_THEME_HOOK
            .load(std::sync::atomic::Ordering::Acquire)
            .is_null()
        {
            return;
        }
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        // SAFETY: 句柄来自当前窗口，调用前只读取其窗口状态
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return;
        }
        // SAFETY: 已确认窗口有效，新过程与程序同生命周期，原过程由系统返回并保存
        let previous = unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                system_theme_window_proc as *const () as usize as isize,
            )
        };
        if previous == 0 {
            return;
        }
        // 主程序只有一个主窗口，临时钩子随进程存活，官方修复后随模块一起移除
        let hook = Box::into_raw(Box::new(SystemThemeHook {
            previous,
            app: app.as_weak(),
        }));
        SYSTEM_THEME_HOOK.store(hook, std::sync::atomic::Ordering::Release);
    }

    #[cfg(windows)]
    unsafe extern "system" fn system_theme_window_proc(
        hwnd: windows::Win32::Foundation::HWND,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::{
            CallWindowProcW, DefWindowProcW, WM_SETTINGCHANGE, WNDPROC,
        };

        let pointer = SYSTEM_THEME_HOOK.load(std::sync::atomic::Ordering::Acquire);
        if pointer.is_null() {
            // SAFETY: 回调参数由 Windows 传入，空钩子时直接交给系统默认过程处理
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        // SAFETY: 钩子只注册一次，指向 Box 泄漏且进程存活期间不会被释放
        let hook = unsafe { &*pointer };
        // SAFETY: previous 由 SetWindowLongPtrW 返回，是同一窗口原窗口过程地址
        let previous = unsafe { std::mem::transmute::<isize, WNDPROC>(hook.previous) };
        // SAFETY: previous 为系统返回的有效过程地址，回调参数原样来自窗口消息
        let result = unsafe { CallWindowProcW(previous, hwnd, message, wparam, lparam) };
        if message == WM_SETTINGCHANGE
            && let Some(app) = hook.app.upgrade()
            && app.get_theme() == ThemeMode::System
            && let Some(dark) = apps_use_dark_theme()
            && app.get_system_dark() != dark
        {
            apply_native_theme(&app);
        }
        result
    }

    #[cfg(windows)]
    fn apps_use_dark_theme() -> Option<bool> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::w;

        let mut light = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: 输出缓冲区与字节长度匹配，只接收一个 DWORD 注册表值
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut light as *mut u32).cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(light == 0)
    }
}
