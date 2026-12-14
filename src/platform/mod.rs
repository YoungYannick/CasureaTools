pub mod pinyin;
pub mod system_info;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(crate) use windows::window::show_maximized;
