pub mod capture;
pub(crate) mod file_access;
pub mod hotkey;
pub(crate) mod launch;
pub(crate) mod network;
pub mod pinyin;
pub mod system_info;
pub mod tray;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TcpState {
    Listen,
    Established,
    Closed,
    Transition(&'static str),
    Unknown(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProcessIssue {
    Denied,
    Exited,
    Unavailable,
    Critical,
}

#[derive(Clone, Debug)]
pub(crate) struct LocalPort {
    pub address: std::net::SocketAddr,
    pub remote: Option<std::net::SocketAddr>,
    pub tcp: Option<TcpState>,
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub started: Option<u64>,
    pub issue: Option<ProcessIssue>,
    pub service: String,
    pub description: String,
}

impl LocalPort {
    pub fn is_udp(&self) -> bool {
        self.tcp.is_none()
    }

    pub fn can_terminate(&self) -> bool {
        self.pid > 4
            && self.pid != std::process::id()
            && self.issue.is_none()
            && self.started.is_some()
            && !self.path.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminateError {
    Changed,
    Denied,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowInfo {
    pub identity: (u32, u32, usize),
    pub handle: String,
    pub title: String,
    pub class_name: String,
    pub class_atom: String,
    pub style: String,
    pub ex_style: String,
    pub window_id: String,
    pub thread_id: String,
    pub parent_handle: String,
    pub parent_title: String,
    pub parent_class: String,
    pub process_id: String,
    pub process_name: String,
    pub process_path: String,
    pub instance_handle: String,
    pub module_name: String,
    pub module_path: String,
    pub message: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickResult {
    Picking,
    Cancelled,
    Finished(Option<usize>),
}

#[cfg(windows)]
mod windows;

pub(crate) use launch::LaunchError;

#[cfg(windows)]
pub(crate) use windows::ports::{connections, local_ports, terminate_owner};

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn launch_target(program: &str, args: &[&str]) -> Result<(), LaunchError> {
    windows::launch::launch_target(program, args)
}
#[cfg(windows)]
pub(crate) use windows::window::show_maximized;
#[cfg(windows)]
pub(crate) use windows::window_info::{WindowPicker, inspect_window};

#[cfg(windows)]
pub(crate) use windows::capture::{
    RawCapture, capture_desktop, configure_overlay, cursor_position, displays as capture_displays,
    foreground_window, restore_foreground,
};
#[cfg(windows)]
pub(crate) use windows::fonts::install as install_fonts;
#[cfg(windows)]
pub(crate) use windows::hotkey::Hotkeys;

#[cfg(not(windows))]
pub(crate) fn install_fonts(_: &crate::services::log::Logger) {}

pub(crate) use file_access::DirectoryEntry;
#[cfg(not(windows))]
pub(crate) use file_access::{
    final_path, is_reparse, list_directory, open_without_reparse, restrict_private_file,
};
pub(crate) use network::LocalAddress;
#[cfg(not(windows))]
pub(crate) use network::local_unicast_addresses;
#[cfg(windows)]
pub(crate) use windows::file_access::{
    final_path, is_reparse, list_directory, open_without_reparse, restrict_private_file,
};
#[cfg(windows)]
pub(crate) use windows::network::local_unicast_addresses;

#[cfg(not(windows))]
pub(crate) struct RawCapture {
    pub bounds: capture::Rect,
    pub pixels: Vec<u8>,
}

#[cfg(not(windows))]
pub(crate) fn capture_displays() -> Result<Vec<capture::Display>, capture::CaptureError> {
    Err(capture::CaptureError::Unsupported)
}

#[cfg(not(windows))]
pub(crate) fn capture_desktop() -> Result<RawCapture, capture::CaptureError> {
    Err(capture::CaptureError::Unsupported)
}

#[cfg(not(windows))]
pub(crate) fn cursor_position() -> Option<(i32, i32)> {
    None
}

#[cfg(not(windows))]
pub(crate) fn foreground_window() -> Option<isize> {
    None
}

#[cfg(not(windows))]
pub(crate) fn restore_foreground(_: isize) {}

#[cfg(not(windows))]
pub(crate) fn configure_overlay(_: &slint::Window, _: capture::Rect) {}

#[cfg(not(windows))]
pub(crate) struct Hotkeys;

#[cfg(not(windows))]
impl Hotkeys {
    pub(crate) fn start(
        _: impl Fn(u32) + Send + Sync + 'static,
    ) -> Result<Self, hotkey::HotkeyError> {
        Err(hotkey::HotkeyError::Unsupported)
    }

    pub(crate) fn register(&self, _: u32, _: hotkey::Hotkey) -> Result<(), hotkey::HotkeyError> {
        Err(hotkey::HotkeyError::Unsupported)
    }

    pub(crate) fn unregister(&self, _: u32) -> Result<(), hotkey::HotkeyError> {
        Err(hotkey::HotkeyError::Unsupported)
    }

    pub(crate) fn shutdown(&self) {}
}

#[cfg(not(windows))]
pub(crate) fn local_ports() -> Result<(Vec<LocalPort>, bool), ()> {
    Err(())
}

#[cfg(not(windows))]
pub(crate) fn connections() -> Result<(Vec<LocalPort>, bool), ()> {
    Err(())
}

#[cfg(not(windows))]
pub(crate) fn terminate_owner(_: &LocalPort) -> Result<(), TerminateError> {
    Err(TerminateError::Denied)
}

#[cfg(not(windows))]
pub(crate) struct WindowPicker;

#[cfg(not(windows))]
impl WindowPicker {
    pub fn start(_: &slint::Window) -> Result<Self, &'static str> {
        Err("window_info.unsupported")
    }

    pub fn poll(&mut self, _: bool) -> PickResult {
        PickResult::Cancelled
    }

    pub fn cancel(&mut self) {}
}

#[cfg(not(windows))]
pub(crate) fn inspect_window(_: usize, _: bool) -> Result<WindowInfo, &'static str> {
    Err("window_info.unsupported")
}

#[cfg(not(windows))]
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn launch_target(_: &str, _: &[&str]) -> Result<(), LaunchError> {
    Err(LaunchError::Unsupported)
}
