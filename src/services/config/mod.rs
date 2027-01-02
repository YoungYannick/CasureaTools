use super::locale::{default_locale, default_text};
use super::path_service::Paths;
use crate::platform::hotkey::Hotkey;
use crate::services::hotkeys::HotkeyAction;
use chrono::FixedOffset;
use serde::{Deserialize, Serialize};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

mod file_share;
mod tools;

pub use file_share::{FileShareSettings, SharedPath, SharedPathKind};
pub use tools::*;

const VERSION: i64 = 1;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Config {
    version: i64,
    pub theme: Theme,
    pub pure_black: bool,
    pub locale: String,
    pub log_level: LogLevel,
    pub window: Window,
    pub tray: Tray,
    pub sidebar: Sidebar,
    pub hotkeys: Hotkeys,
    pub tools: ToolPreferences,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Hotkeys {
    pub color_picker: String,
}

impl Hotkeys {
    pub fn get(&self, action: HotkeyAction) -> &str {
        match action {
            HotkeyAction::ColorPicker => &self.color_picker,
        }
    }

    pub fn set(&mut self, action: HotkeyAction, value: String) {
        match action {
            HotkeyAction::ColorPicker => self.color_picker = value,
        }
    }

    pub fn hotkey(&self, action: HotkeyAction) -> Option<Hotkey> {
        Hotkey::parse(self.get(action))
    }

    fn validate(&mut self) -> bool {
        let mut invalid = false;
        for action in HotkeyAction::ALL {
            let text = self.get(action).to_owned();
            if text.trim().is_empty() {
                if !text.is_empty() {
                    self.set(action, String::new());
                    invalid = true;
                }
                continue;
            }
            match Hotkey::parse(&text) {
                Some(hotkey) => {
                    let canonical = hotkey.display();
                    if canonical != text {
                        self.set(action, canonical);
                    }
                }
                None => {
                    self.set(action, String::new());
                    invalid = true;
                }
            }
        }
        invalid
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub remember: bool,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sidebar {
    pub pinned: bool,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tray {
    pub enabled: bool,
    pub close_to_tray: bool,
}

impl Default for Tray {
    fn default() -> Self {
        Self {
            enabled: true,
            close_to_tray: false,
        }
    }
}

impl Window {
    pub const DEFAULT_WIDTH: u32 = 1280;
    pub const DEFAULT_HEIGHT: u32 = 720;
    pub const MIN_WIDTH: u32 = 960;
    pub const MIN_HEIGHT: u32 = 600;
    pub const MAX_SIZE: u32 = 65_535;
}

impl Default for Window {
    fn default() -> Self {
        Self {
            remember: true,
            width: Self::DEFAULT_WIDTH,
            height: Self::DEFAULT_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            theme: Theme::System,
            pure_black: true,
            locale: default_locale().into(),
            log_level: LogLevel::Info,
            window: Window::default(),
            tray: Tray::default(),
            sidebar: Sidebar {
                pinned: true,
                collapsed: false,
            },
            hotkeys: Hotkeys::default(),
            tools: ToolPreferences::default(),
        }
    }
}

pub(crate) fn valid_baseline(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > 128 {
        return false;
    }
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut negative = false;
    if matches!(bytes[0], b'+' | b'-') {
        negative = bytes[0] == b'-';
        index = 1;
    }
    let mut digits = 0usize;
    let mut nonzero = false;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        digits += 1;
        nonzero |= bytes[index] != b'0';
        index += 1;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            digits += 1;
            nonzero |= bytes[index] != b'0';
            index += 1;
        }
    }
    if digits == 0 || digits > 64 || !nonzero || negative {
        return false;
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        let exponent = &text[start..index];
        if exponent.is_empty() || exponent.len() > 4 {
            return false;
        }
        match exponent.parse::<i32>() {
            Ok(value) if value <= 999 => {}
            _ => return false,
        }
    }
    index == bytes.len()
}

fn valid_offset(text: &str) -> bool {
    let [sign @ (b'+' | b'-'), h, hh, b':', m, mm] = *text.as_bytes() else {
        return false;
    };
    if ![h, hh, m, mm].iter().all(u8::is_ascii_digit) || m >= b'6' {
        return false;
    }
    let hours = i32::from((h - b'0') * 10 + hh - b'0');
    let minutes = i32::from((m - b'0') * 10 + mm - b'0');
    let direction = if sign == b'-' { -1 } else { 1 };
    FixedOffset::east_opt(direction * (hours * 3600 + minutes * 60)).is_some()
}

#[derive(Debug)]
pub enum ConfigWarning {
    Recovered(PathBuf),
    NewerVersion(i64),
    InvalidFields,
}

enum ConfigFile {
    Missing,
    Valid(toml::Table),
    Damaged(Vec<u8>),
}

fn read_table(paths: &Paths) -> io::Result<ConfigFile> {
    let bytes = match paths.read_limited(&paths.config, MAX_CONFIG_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(ConfigFile::Missing),
        Err(e) => return Err(e),
    };
    let parsed = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| toml::from_str::<toml::Table>(s).ok());
    Ok(match parsed {
        Some(table) => ConfigFile::Valid(table),
        None => ConfigFile::Damaged(bytes),
    })
}

impl Config {
    pub fn load(paths: &Paths) -> io::Result<(Self, Option<ConfigWarning>)> {
        let mut config = Self::default();
        let warning = match read_table(paths)? {
            ConfigFile::Missing => None,
            ConfigFile::Valid(table) => {
                let mut invalid = false;
                let version = table.get("version").and_then(toml::Value::as_integer);
                if let Some(v) = version.filter(|&v| v > VERSION) {
                    config.version = v;
                    return Ok((config, Some(ConfigWarning::NewerVersion(v))));
                }
                if table.contains_key("version") && version != Some(VERSION) {
                    invalid = true;
                }

                // 每个字段独立读取，错误类型只使该项恢复默认值
                macro_rules! read {
                    ($section:expr, $target:expr, $($field:ident),+) => {
                        $(if let Some(value) = $section.get(stringify!($field)) {
                            match value.clone().try_into() {
                                Ok(value) => $target.$field = value,
                                Err(_) => invalid = true,
                            }
                        })+
                    };
                    ($group:ident => $($field:ident),+) => {
                        if let Some(section) = table.get(stringify!($group)) {
                            if let Some(section) = section.as_table() {
                                read!(section, config.$group, $($field),+);
                            } else {
                                invalid = true;
                            }
                        }
                    };
                }
                macro_rules! read_tool {
                    ($tools:expr, $group:ident => $($field:ident),+) => {
                        if let Some(section) = $tools.get(stringify!($group)) {
                            if let Some(section) = section.as_table() {
                                read!(section, config.tools.$group, $($field),+);
                            } else {
                                invalid = true;
                            }
                        }
                    };
                }
                read!(table, config, theme, pure_black, locale, log_level);
                read!(window => remember, width, height, x, y, maximized);
                read!(tray => enabled, close_to_tray);
                read!(sidebar => pinned, collapsed);
                read!(hotkeys => color_picker);
                if let Some(tools) = table.get("tools") {
                    if let Some(tools) = tools.as_table() {
                        read_tool!(tools, strings => category, operation, scope, ignore_case, encoding, distribution_case);
                        read_tool!(tools, regex => case_insensitive, multi_line, dot_newline, ignore_whitespace);
                        read_tool!(tools, gzip => encoding, level);
                        read_tool!(tools, lorem => kind, count, prefix);
                        read_tool!(tools, ssh_key => algorithm, curve, bits);
                        let structured = tools
                            .get("structured_data")
                            .or_else(|| tools.get("json_yaml"));
                        if let Some(section) = structured {
                            if let Some(section) = section.as_table() {
                                read!(
                                    section,
                                    config.tools.structured_data,
                                    indent,
                                    compact,
                                    output
                                );
                            } else {
                                invalid = true;
                            }
                        }
                        read_tool!(tools, units => group, unit, root_size, parent_size);
                        read_tool!(tools, timestamp => zone, offset, millis);
                        read_tool!(tools, radix => from_base, to_base, upper);
                        read_tool!(tools, cron => dialect);
                        read_tool!(tools, url => mode, encoding);
                        read_tool!(tools, base64_text => alphabet, encoding, padding, columns);
                        read_tool!(tools, base64_image => data_uri);
                        read_tool!(tools, hash => file_mode, hmac, encoding, output);
                        read_tool!(tools, password => length, count, upper, lower, digits, symbols, special, exclude, avoid_similar, require_all, shown);
                        read_tool!(tools, uuid => version, count, upper, hyphens, braces);
                        read_tool!(tools, diff => encoding, ignore_case, trim, normalize, filtered, sync);
                        read_tool!(tools, markdown => view, forum, ansi);
                        read_tool!(tools, proxy => concurrency, timeout_seconds);
                        read_tool!(tools, asn => large);
                        read_tool!(tools, open_port => mode, protocol, local_ports, target, ports, concurrency, timeout_ms, service_type, port_description, service_version, http_status, server_header, tls_protocol, http_features, response_summary);
                        read_tool!(tools, connections => refresh_seconds);
                        read_tool!(tools, window_info => top_only, hexadecimal);
                        read_tool!(tools, image_compress => format, quality, compression, resize, width, height, keep_ratio, background, keep_metadata, suffix, same_directory, ico_sizes, custom_sizes);
                        read_tool!(tools, image_convert => format, quality, compression, resize, width, height, keep_ratio, background, keep_metadata, suffix, same_directory, ico_sizes, custom_sizes);
                        read_tool!(tools, subnet => full_groups);
                        read_tool!(tools, qr_code => mode, level, scale, quiet);
                    } else {
                        invalid = true;
                    }
                }
                invalid |= config.hotkeys.validate();
                invalid |= config.tools.validate();
                if config.locale.trim().is_empty() {
                    config.locale = Self::default().locale;
                    invalid = true;
                }
                let window = &mut config.window;
                if !(Window::MIN_WIDTH..=Window::MAX_SIZE).contains(&window.width) {
                    window.width = Window::DEFAULT_WIDTH;
                    invalid = true;
                }
                if !(Window::MIN_HEIGHT..=Window::MAX_SIZE).contains(&window.height) {
                    window.height = Window::DEFAULT_HEIGHT;
                    invalid = true;
                }
                if window.x.is_some() != window.y.is_some() {
                    window.x = None;
                    window.y = None;
                    invalid = true;
                }
                return Ok((config, invalid.then_some(ConfigWarning::InvalidFields)));
            }
            ConfigFile::Damaged(original) => {
                let mut backup = tempfile::Builder::new()
                    .prefix("config-")
                    .suffix(".toml.bak")
                    .tempfile_in(&paths.data)?;
                backup.write_all(&original)?;
                backup.as_file().sync_all()?;
                let (_, name) = backup.keep().map_err(|e| e.error)?;
                Some(ConfigWarning::Recovered(name))
            }
        };
        config.write(paths)?;
        Ok((config, warning))
    }

    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        // 用户可能在程序运行时替换文件，重置设置也不得绕过版本保护
        let version = match read_table(paths)? {
            ConfigFile::Valid(table) => table.get("version").and_then(toml::Value::as_integer),
            ConfigFile::Damaged(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    default_text("config.damaged"),
                ));
            }
            ConfigFile::Missing => None,
        };
        if self.version > VERSION || version.is_some_and(|v| v > VERSION) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                default_text("config.unsupported"),
            ));
        }
        self.write(paths)
    }

    fn write(&self, paths: &Paths) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if text.len() as u64 > MAX_CONFIG_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                default_text("startup.file_too_large"),
            ));
        }
        paths.check_file(&paths.config)?;
        let mut staging = tempfile::NamedTempFile::new_in(&paths.data)?;
        staging.write_all(text.as_bytes())?;
        staging.as_file().sync_all()?;
        staging.persist(&paths.config).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
