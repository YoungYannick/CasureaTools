use crate::platform::capture::{CaptureError, Display, Rect, validate};
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, GetMonitorInfoW,
    HDC, HMONITOR, MONITORINFOEXW, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, IsWindow, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetForegroundWindow,
};
use windows::core::BOOL;

pub(crate) struct RawCapture {
    pub bounds: Rect,
    pub pixels: Vec<u8>,
}

pub(crate) fn displays() -> Result<Vec<Display>, CaptureError> {
    let mut list: Vec<Display> = Vec::new();
    // SAFETY: 回调只在本次调用期间写入栈上的列表指针
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(monitor_proc),
            LPARAM(&mut list as *mut Vec<Display> as isize),
        )
    };
    if ok.as_bool() && !list.is_empty() {
        Ok(list)
    } else {
        Err(CaptureError::Unavailable)
    }
}

unsafe extern "system" fn monitor_proc(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: data 来自 displays 中仍然存活的列表指针
    let list = unsafe { &mut *(data.0 as *mut Vec<Display>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: 结构体按 MONITORINFOEXW 分配，系统只写入该结构
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut _) };
    if ok.as_bool() {
        let area = info.monitorInfo.rcMonitor;
        let end = info
            .szDevice
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(info.szDevice.len());
        list.push(Display {
            bounds: Rect {
                x: area.left,
                y: area.top,
                width: (area.right - area.left).max(0) as u32,
                height: (area.bottom - area.top).max(0) as u32,
            },
            // MONITORINFOF_PRIMARY 固定为 1，windows crate 未导出该常量
            primary: info.monitorInfo.dwFlags & 1 != 0,
            name: String::from_utf16_lossy(&info.szDevice[..end]),
        });
    }
    BOOL(1)
}

pub(crate) fn capture_desktop() -> Result<RawCapture, CaptureError> {
    // SAFETY: 只读取系统虚拟桌面度量
    let (x, y, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if width <= 0 || height <= 0 {
        return Err(CaptureError::Unavailable);
    }
    let width = width as u32;
    let height = height as u32;
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(CaptureError::TooLarge)?;
    validate(width, height, bytes)?;
    // SAFETY: 获取屏幕设备上下文，失败时返回空句柄
    let screen = unsafe { GetDC(None) };
    if screen.0.is_null() {
        return Err(CaptureError::Unavailable);
    }
    let result = capture_into(screen, x, y, width, height);
    // SAFETY: screen 由 GetDC 返回，必须配对释放
    unsafe {
        ReleaseDC(None, screen);
    }
    result.map(|pixels| RawCapture {
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        pixels,
    })
}

fn capture_into(
    screen: HDC,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, CaptureError> {
    // SAFETY: 使用屏幕设备上下文创建兼容内存上下文
    let memory = unsafe { CreateCompatibleDC(Some(screen)) };
    if memory.0.is_null() {
        return Err(CaptureError::Failed);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // 负高度表示自上而下的像素行
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: bmi 与输出指针有效，位图由系统分配
    let bitmap =
        match unsafe { CreateDIBSection(Some(memory), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
            Ok(bitmap) => bitmap,
            Err(_) => {
                // SAFETY: memory 由 CreateCompatibleDC 创建
                unsafe {
                    let _ = DeleteDC(memory);
                }
                return Err(CaptureError::Failed);
            }
        };
    if bits.is_null() {
        // SAFETY: 释放刚创建的位图与内存上下文
        unsafe {
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
        }
        return Err(CaptureError::Failed);
    }
    // SAFETY: 位图与内存上下文均有效，SelectObject 返回原对象
    let previous = unsafe { SelectObject(memory, bitmap.into()) };
    if previous.is_invalid() {
        unsafe {
            let _ = DeleteDC(memory);
            let _ = DeleteObject(bitmap.into());
        }
        return Err(CaptureError::Failed);
    }
    // SAFETY: 源与目标设备上下文有效，区域在虚拟桌面范围内
    let copied = unsafe {
        BitBlt(
            memory,
            0,
            0,
            width as i32,
            height as i32,
            Some(screen),
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .or_else(|_| {
        // 部分环境不支持 CAPTUREBLT 时退回普通拷贝
        // SAFETY: 同上，仅减少光栅操作标志
        unsafe {
            BitBlt(
                memory,
                0,
                0,
                width as i32,
                height as i32,
                Some(screen),
                x,
                y,
                SRCCOPY,
            )
        }
    });
    // SAFETY: 恢复原对象并释放本次创建的 GDI 资源
    let ready = unsafe {
        let flushed = GdiFlush().as_bool();
        !SelectObject(memory, previous).is_invalid() && flushed
    };
    let pixels = if copied.is_ok() && ready {
        let length = width as usize * height as usize * 4;
        // SAFETY: 位图缓冲区按 width * height * 32bpp 分配，读取范围不越界
        let raw = unsafe { std::slice::from_raw_parts(bits as *const u8, length) };
        let mut rgba = vec![0u8; length];
        let (source_pixels, _) = raw.as_chunks::<4>();
        let (target_pixels, _) = rgba.as_chunks_mut::<4>();
        for (source, target) in source_pixels.iter().zip(target_pixels.iter_mut()) {
            target[0] = source[2];
            target[1] = source[1];
            target[2] = source[0];
            target[3] = 255;
        }
        Ok(rgba)
    } else {
        Err(CaptureError::Failed)
    };
    // SAFETY: 释放本次创建的位图与内存上下文
    unsafe {
        let _ = DeleteDC(memory);
        let _ = DeleteObject(bitmap.into());
    }
    pixels
}

pub(crate) fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: point 是有效可写结构
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

pub(crate) fn foreground_window() -> Option<isize> {
    // SAFETY: 只读取当前前台窗口句柄
    let window = unsafe { GetForegroundWindow() };
    (!window.0.is_null()).then_some(window.0 as isize)
}

pub(crate) fn restore_foreground(handle: isize) {
    let window = HWND(handle as *mut c_void);
    // SAFETY: 句柄来自先前记录的前台窗口，恢复前确认窗口仍然存在
    unsafe {
        if IsWindow(Some(window)).as_bool() {
            let _ = SetForegroundWindow(window);
        }
    }
}

pub(crate) fn configure_overlay(window: &slint::Window, bounds: Rect) {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::dpi::{PhysicalPosition, PhysicalSize};
    use slint::winit_030::winit::platform::windows::WindowExtWindows;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW,
    };

    window.with_winit_window(|window| {
        window.set_skip_taskbar(true);
        window.set_undecorated_shadow(false);
        window.set_outer_position(PhysicalPosition::new(bounds.x, bounds.y));
        let _ = window.request_inner_size(PhysicalSize::new(bounds.width, bounds.height));
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        // SAFETY: 句柄来自当前浮层窗口，只修改该窗口的扩展样式与位置
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = (style & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_TOOLWINDOW.0 as isize);
            if next != style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            // 按物理像素覆盖整个虚拟桌面并保持置顶，不抢占当前焦点
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE,
            );
        }
    });
}
