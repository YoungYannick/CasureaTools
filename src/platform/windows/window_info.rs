use super::wide;
use crate::platform::{PickResult, WindowInfo};
use slint::winit_030::winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};
use std::path::Path;
use windows::Win32::{
    Foundation::{HMODULE, HWND, POINT, RECT},
    Graphics::Gdi::{DrawFocusRect, GetDC, ReleaseDC},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW,
            TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
        },
        LibraryLoader::GetModuleFileNameW,
        Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, ReleaseCapture, SetCapture, VK_ESCAPE, VK_LBUTTON,
        },
        WindowsAndMessaging::{
            GA_ROOT, GA_ROOTOWNER, GCL_HMODULE, GCW_ATOM, GWL_EXSTYLE, GWL_STYLE, GWLP_HINSTANCE,
            GWLP_ID, GetAncestor, GetClassLongPtrW, GetClassNameW, GetCursorPos, GetParent,
            GetWindowLongPtrW, GetWindowModuleFileNameW, GetWindowRect, GetWindowTextLengthW,
            GetWindowTextW, GetWindowThreadProcessId, IsWindow, WindowFromPoint,
        },
    },
};
use windows::core::{Owned, PWSTR};

pub(crate) struct WindowPicker {
    highlight: Option<(HWND, RECT)>,
}

impl WindowPicker {
    pub fn start(window: &Window) -> Result<Self, &'static str> {
        let handle = window
            .window_handle()
            .map_err(|_| "window_info.capture")?
            .as_raw();
        let RawWindowHandle::Win32(handle) = handle else {
            return Err("window_info.capture");
        };
        let own = HWND(handle.hwnd.get() as _);
        if own.0.is_null() || !unsafe { IsWindow(Some(own)) }.as_bool() {
            return Err("window_info.capture");
        }
        unsafe {
            SetCapture(own);
        }
        Ok(Self { highlight: None })
    }

    pub fn poll(&mut self, top_only: bool) -> PickResult {
        if key_down(VK_ESCAPE) {
            self.cancel();
            return PickResult::Cancelled;
        }
        let target = cursor_target(top_only);
        self.highlight(target);
        if key_down(VK_LBUTTON) {
            return PickResult::Picking;
        }
        let target = target.map(|hwnd| hwnd.0 as usize);
        self.finish();
        PickResult::Finished(target)
    }

    pub fn cancel(&mut self) {
        self.finish();
    }

    fn highlight(&mut self, target: Option<HWND>) {
        let current = target.and_then(window_rect);
        if self.highlight.as_ref().is_some_and(|(old, old_rect)| {
            current
                .as_ref()
                .is_some_and(|(new, new_rect)| old == new && old_rect == new_rect)
        }) {
            return;
        }
        if let Some((_, rect)) = self.highlight.take() {
            draw_focus(&rect);
        }
        if let Some((target, rect)) = current {
            draw_focus(&rect);
            self.highlight = Some((target, rect));
        }
    }

    fn finish(&mut self) {
        if let Some((_, rect)) = self.highlight.take() {
            draw_focus(&rect);
        }
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

impl Drop for WindowPicker {
    fn drop(&mut self) {
        self.finish();
    }
}

const WINDOW_STYLE_FLAGS: &[(u32, &str)] = &[
    (0x40000000, "WS_CHILD"),
    (0x02000000, "WS_CLIPCHILDREN"),
    (0x04000000, "WS_CLIPSIBLINGS"),
    (0x00100000, "WS_HSCROLL"),
    (0x10000000, "WS_VISIBLE"),
    (0x00200000, "WS_VSCROLL"),
    (0x80000000, "WS_POPUP"),
    (0x20000000, "WS_MINIMIZE"),
    (0x01000000, "WS_MAXIMIZE"),
    (0x00C00000, "WS_CAPTION"),
    (0x08000000, "WS_DISABLED"),
    (0x00800000, "WS_BORDER"),
    (0x00400000, "WS_DLGFRAME"),
    (0x00080000, "WS_SYSMENU"),
    (0x00040000, "WS_THICKFRAME"),
    (0x00020000, "WS_MINIMIZEBOX"),
    (0x00010000, "WS_MAXIMIZEBOX"),
];

const WINDOW_EX_STYLE_FLAGS: &[(u32, &str)] = &[
    (0x00000001, "WS_EX_DLGMODALFRAME"),
    (0x00000004, "WS_EX_NOPARENTNOTIFY"),
    (0x00000008, "WS_EX_TOPMOST"),
    (0x00000010, "WS_EX_ACCEPTFILES"),
    (0x00000020, "WS_EX_TRANSPARENT"),
    (0x00000040, "WS_EX_MDICHILD"),
    (0x00000080, "WS_EX_TOOLWINDOW"),
    (0x00000100, "WS_EX_WINDOWEDGE"),
    (0x00000200, "WS_EX_CLIENTEDGE"),
    (0x00000400, "WS_EX_CONTEXTHELP"),
    (0x00001000, "WS_EX_RIGHT"),
    (0x00002000, "WS_EX_RTLREADING"),
    (0x00004000, "WS_EX_LEFTSCROLLBAR"),
    (0x00010000, "WS_EX_CONTROLPARENT"),
    (0x00020000, "WS_EX_STATICEDGE"),
    (0x00040000, "WS_EX_APPWINDOW"),
    (0x00080000, "WS_EX_LAYERED"),
    (0x00100000, "WS_EX_NOINHERITLAYOUT"),
    (0x00200000, "WS_EX_NOREDIRECTIONBITMAP"),
    (0x00400000, "WS_EX_LAYOUTRTL"),
    (0x02000000, "WS_EX_COMPOSITED"),
    (0x08000000, "WS_EX_NOACTIVATE"),
];

fn format_number(value: usize, width: usize, hexadecimal: bool) -> String {
    if hexadecimal {
        format!("0x{value:0width$X}")
    } else {
        value.to_string()
    }
}

fn style_text(value: u32, flags: &[(u32, &str)], hexadecimal: bool) -> String {
    let mut remaining = value;
    let mut names = Vec::new();
    for &(mask, name) in flags {
        if remaining & mask == mask {
            names.push(name);
            remaining &= !mask;
        }
    }
    let number = format_number(value as usize, 8, hexadecimal);
    if names.is_empty() {
        number
    } else {
        format!("{} ({number})", names.join("|"))
    }
}

fn related_windows(hwnd: HWND) -> Vec<HWND> {
    let mut windows = Vec::with_capacity(2);
    let mut push = |window: HWND| {
        if !window.0.is_null()
            && window != hwnd
            && unsafe { IsWindow(Some(window)) }.as_bool()
            && !windows.contains(&window)
        {
            windows.push(window);
        }
    };
    if let Ok(parent) = unsafe { GetParent(hwnd) } {
        push(parent);
    }
    push(unsafe { GetAncestor(hwnd, GA_ROOTOWNER) });
    windows
}

fn bracket_values(values: impl IntoIterator<Item = String>) -> String {
    let values = values.into_iter().collect::<Vec<_>>();
    if values.is_empty() {
        String::new()
    } else {
        format!("[{}]", values.join("]["))
    }
}

pub(crate) fn inspect_window(value: usize, hexadecimal: bool) -> Result<WindowInfo, &'static str> {
    let hwnd = HWND(value as _);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err("window_info.destroyed");
    }
    let mut process_id = 0;
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
    if thread_id == 0 || process_id == 0 {
        return Err("window_info.destroyed");
    }

    let instance = unsafe { GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) } as usize;
    let class_module = unsafe { GetClassLongPtrW(hwnd, GCL_HMODULE) } as usize;
    let class_atom = unsafe { GetClassLongPtrW(hwnd, GCW_ATOM) };
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as usize;
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as usize;
    let window_id = unsafe { GetWindowLongPtrW(hwnd, GWLP_ID) } as usize;
    let mut info = WindowInfo {
        handle: format_number(value, 8, hexadecimal),
        title: window_text(hwnd),
        class_name: class_name(hwnd),
        class_atom: format_number(class_atom, 4, hexadecimal),
        style: style_text(style as u32, WINDOW_STYLE_FLAGS, hexadecimal),
        ex_style: style_text(ex_style as u32, WINDOW_EX_STYLE_FLAGS, hexadecimal),
        window_id: format_number(window_id, 4, hexadecimal),
        thread_id: format_number(thread_id as usize, 8, hexadecimal),
        process_id: format_number(process_id as usize, 8, hexadecimal),
        instance_handle: format_number(instance, 16, hexadecimal),
        ..Default::default()
    };

    let related = related_windows(hwnd);
    if related.is_empty() {
        info.message = Some("window_info.no_parent");
    } else {
        info.parent_handle = bracket_values(
            related
                .iter()
                .map(|window| format_number(window.0 as usize, 8, hexadecimal)),
        );
        info.parent_title = bracket_values(related.iter().map(|&window| window_text(window)));
        info.parent_class = bracket_values(related.iter().map(|&window| class_name(window)));
    }

    match process_info(process_id) {
        Some((name, path)) => {
            info.process_name = name;
            info.process_path = path;
        }
        None => info.message = Some("window_info.process_error"),
    }

    match window_module_path(hwnd, process_id, class_module, instance) {
        Some(path) => {
            info.module_name = Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            info.module_path = path;
        }
        None => {
            if matches!(info.message, None | Some("window_info.no_parent")) {
                info.message = Some("window_info.module_error");
            }
        }
    }

    Ok(info)
}

fn key_down(key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn cursor_target(top_only: bool) -> Option<HWND> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    normalize_target(unsafe { WindowFromPoint(point) }, top_only)
}

fn resolve_ancestor(mut hwnd: HWND, top_only: bool) -> Option<HWND> {
    if hwnd.0.is_null() {
        return None;
    }
    if top_only {
        hwnd = unsafe { GetAncestor(hwnd, GA_ROOT) };
    }
    (!hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)) }.as_bool()).then_some(hwnd)
}

fn normalize_target(hwnd: HWND, top_only: bool) -> Option<HWND> {
    let hwnd = resolve_ancestor(hwnd, top_only)?;
    let mut process_id = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process_id));
    }
    (process_id != 0).then_some(hwnd)
}

fn window_rect(hwnd: HWND) -> Option<(HWND, RECT)> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some((hwnd, rect))
}

fn draw_focus(rect: &RECT) {
    let dc = unsafe { GetDC(None) };
    if !dc.0.is_null() {
        unsafe {
            let _ = DrawFocusRect(dc, rect);
            ReleaseDC(None, dc);
        }
    }
}

fn window_text(hwnd: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
    wide(&buffer[..copied])
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let copied = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    wide(&buffer[..copied])
}

fn process_info(process_id: u32) -> Option<(String, String)> {
    let process = unsafe {
        Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?)
    };
    let mut buffer = vec![0u16; 32_768];
    let mut size = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    let path = String::from_utf16(&buffer[..size as usize]).ok()?;
    let name = Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some((name, path))
}

fn window_module_path(
    hwnd: HWND,
    process_id: u32,
    class_module: usize,
    instance: usize,
) -> Option<String> {
    let mut buffer = vec![0u16; 32_768];
    let copied = unsafe { GetWindowModuleFileNameW(hwnd, &mut buffer) };
    if copied != 0 && copied < buffer.len() as u32 {
        return Some(wide(&buffer[..copied as usize]));
    }
    process_module_path(process_id, class_module).or_else(|| module_path(instance))
}

fn process_module_path(process_id: u32, base: usize) -> Option<String> {
    if base == 0 {
        return None;
    }
    let snapshot = unsafe {
        CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, process_id).ok()?
    };
    let snapshot = unsafe { Owned::new(snapshot) };
    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Module32FirstW(*snapshot, &mut entry) }.is_err() {
        return None;
    }
    loop {
        if entry.modBaseAddr as usize == base {
            let path = wide(&entry.szExePath);
            return (!path.is_empty()).then_some(path);
        }
        if unsafe { Module32NextW(*snapshot, &mut entry) }.is_err() {
            return None;
        }
    }
}

fn module_path(instance: usize) -> Option<String> {
    if instance == 0 {
        return None;
    }
    let module = HMODULE(instance as _);
    let mut buffer = vec![0u16; 32_768];
    let copied = unsafe { GetModuleFileNameW(Some(module), &mut buffer) };
    (copied != 0 && copied < buffer.len() as u32).then(|| wide(&buffer[..copied as usize]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
    };
    use windows::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, HMENU, RegisterClassW,
            UnregisterClassW, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW,
        },
    };
    use windows::core::{HSTRING, PCWSTR};

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    #[test]
    fn formats_known_window_values_and_reads_current_process() {
        assert_eq!(format!("0x{:08X}", 0x305f6usize), "0x000305F6");
        assert_eq!(format!("0x{:04X}", 0xc094u32), "0xC094");
        let (name, path) = process_info(std::process::id()).unwrap();
        assert!(!name.is_empty());
        assert!(Path::new(&path).is_absolute());
        assert_eq!(module_path(0), None);
        assert_eq!(
            style_text(0x56300000, WINDOW_STYLE_FLAGS, true),
            "WS_CHILD|WS_CLIPCHILDREN|WS_CLIPSIBLINGS|WS_HSCROLL|WS_VISIBLE|WS_VSCROLL (0x56300000)"
        );
        assert_eq!(
            style_text(0x20, WINDOW_EX_STYLE_FLAGS, false),
            "WS_EX_TRANSPARENT (32)"
        );
        assert_eq!(format_number(65_548, 8, true), "0x0001000C");
        assert_eq!(format_number(65_548, 8, false), "65548");
    }

    #[test]
    fn reads_parent_child_and_module_without_using_process_path_as_module() {
        let module = unsafe { GetModuleHandleW(None) }.unwrap();
        assert!(
            process_module_path(std::process::id(), module.0 as usize)
                .is_some_and(|path| Path::new(&path).is_absolute())
        );
        let instance = windows::Win32::Foundation::HINSTANCE(module.0);
        let class = HSTRING::from(format!("CasureaToolsWindowInfoTest{}", std::process::id()));
        let expected_class = class.to_string();
        let title = HSTRING::from("Window Inspector Test");
        let class_ptr = PCWSTR(class.as_ptr());
        let class_atom = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class_ptr,
                ..Default::default()
            })
        };
        assert_ne!(class_atom, 0);
        let parent = unsafe {
            CreateWindowExW(
                Default::default(),
                class_ptr,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                180,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .unwrap();
        let child = unsafe {
            CreateWindowExW(
                Default::default(),
                class_ptr,
                PCWSTR(title.as_ptr()),
                WS_CHILD,
                0,
                0,
                100,
                30,
                Some(parent),
                Some(HMENU(42 as _)),
                Some(instance),
                None,
            )
        }
        .unwrap();

        let parent_info = inspect_window(parent.0 as usize, true).unwrap();
        assert_eq!(parent_info.title, "Window Inspector Test");
        assert_eq!(parent_info.class_name.as_str(), expected_class.as_str());
        assert!(!parent_info.process_path.is_empty());
        assert!(!parent_info.module_path.is_empty());
        assert_eq!(
            Path::new(&parent_info.module_path).extension(),
            Some(std::ffi::OsStr::new("exe"))
        );
        assert_eq!(parent_info.message, Some("window_info.no_parent"));

        let child_info = inspect_window(child.0 as usize, true).unwrap();
        assert!(
            child_info
                .parent_handle
                .contains(&format!("0x{:08X}", parent.0 as usize))
        );
        assert!(child_info.parent_title.contains("Window Inspector Test"));
        assert!(child_info.parent_class.contains(&expected_class));
        assert_eq!(child_info.window_id, "0x002A");
        assert_eq!(child_info.message, None);
        let child_decimal = inspect_window(child.0 as usize, false).unwrap();
        assert_eq!(child_decimal.window_id, "42");
        assert_eq!(resolve_ancestor(child, false), Some(child));
        assert_eq!(resolve_ancestor(child, true), Some(parent));
        assert_eq!(normalize_target(parent, false), Some(parent));
        assert_eq!(normalize_target(parent, true), Some(parent));
        assert_eq!(normalize_target(child, false), Some(child));
        assert_eq!(normalize_target(child, true), Some(parent));
        assert_eq!(normalize_target(HWND::default(), false), None);
        unsafe {
            let _ = DestroyWindow(child);
        }
        assert_eq!(normalize_target(child, false), None);
        assert!(matches!(
            inspect_window(child.0 as usize, true),
            Err("window_info.destroyed")
        ));

        unsafe {
            let _ = DestroyWindow(parent);
            let _ = UnregisterClassW(class_ptr, Some(instance));
        }
    }

    #[test]
    fn child_window_for_cross_process_inspection() {
        if std::env::var_os("CTS_WINDOW_INFO_HELPER").is_none() {
            return;
        }
        let module = unsafe { GetModuleHandleW(None) }.unwrap();
        let instance = windows::Win32::Foundation::HINSTANCE(module.0);
        let class = HSTRING::from(format!(
            "CasureaToolsWindowInfoHelper{}",
            std::process::id()
        ));
        let title = HSTRING::from("Window Inspector Cross Process Test");
        let class_ptr = PCWSTR(class.as_ptr());
        let class_atom = unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class_ptr,
                ..Default::default()
            })
        };
        assert_ne!(class_atom, 0);
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                class_ptr,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                180,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .unwrap();
        println!("WINDOW_INFO_HELPER_HWND={}", window.0 as usize);
        std::io::stdout().flush().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(10));
        unsafe {
            let _ = DestroyWindow(window);
            let _ = UnregisterClassW(class_ptr, Some(instance));
        }
    }

    #[test]
    fn reads_class_module_from_another_process() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::windows::window_info::tests::child_window_for_cross_process_inspection",
                "--nocapture",
            ])
            .env("CTS_WINDOW_INFO_HELPER", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut handle = None;
        for line in BufReader::new(stdout).lines() {
            let line = line.unwrap();
            if let Some(value) = line.strip_prefix("WINDOW_INFO_HELPER_HWND=") {
                handle = value.parse::<usize>().ok();
                break;
            }
        }
        let handle = handle.expect("跨进程窗口助手未返回句柄");
        let info = inspect_window(handle, true).unwrap();
        assert_eq!(info.title, "Window Inspector Cross Process Test");
        assert!(!info.module_name.is_empty());
        assert!(Path::new(&info.module_path).is_absolute());
        assert_ne!(info.process_id, std::process::id().to_string());
        let _ = child.kill();
        let _ = child.wait();
    }
}
