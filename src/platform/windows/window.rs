use slint::winit_030::winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GetWindowPlacement, SW_SHOWMAXIMIZED, SetWindowPlacement, WINDOWPLACEMENT,
    },
};

pub(crate) fn show_maximized(window: &Window) {
    // winit 对隐藏窗口设置最大化会先显示再隐藏，直接沿用系统记录的普通窗口矩形
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        let hwnd = HWND(raw.hwnd.get() as _);
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: 句柄来自当前线程持有的窗口，读写期间窗口与结构体都有效
        unsafe {
            if GetWindowPlacement(hwnd, &mut placement).is_ok() {
                placement.showCmd = SW_SHOWMAXIMIZED.0 as u32;
                if SetWindowPlacement(hwnd, &placement).is_ok() {
                    window.set_visible(true);
                    return;
                }
            }
        }
    }
    window.set_maximized(true);
}
