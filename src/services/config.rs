use super::locale::{default_locale, default_text};
use super::path_service::Paths;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

const VERSION: i64 = 1;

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
    pub sidebar: Sidebar,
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
            sidebar: Sidebar {
                pinned: true,
                collapsed: false,
            },
        }
    }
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
    paths.check_file(&paths.config)?;
    let bytes = match fs::read(&paths.config) {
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
                read!(table, config, theme, pure_black, locale, log_level);
                read!(window => remember, width, height, x, y, maximized);
                read!(sidebar => pinned, collapsed);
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
                    .tempfile_in(&paths.root)?;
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
        paths.check_file(&paths.config)?;
        let mut staging = tempfile::NamedTempFile::new_in(&paths.root)?;
        staging.write_all(text.as_bytes())?;
        staging.as_file().sync_all()?;
        staging.persist(&paths.config).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;

    #[test]
    fn first_launch_and_preferences_round_trip() {
        let (_dir, paths) = fixture();
        let (mut config, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert!(paths.config.is_file());
        assert!(config.pure_black);
        assert_eq!(config.locale, default_locale());
        config.theme = Theme::Dark;
        config.window.x = Some(-1340);
        config.window.y = Some(50);
        config.sidebar.collapsed = true;
        config.sidebar.pinned = false;
        config.save(&paths).unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded, config);
    }

    #[test]
    fn invalid_fields_are_localized() {
        let (_dir, paths) = fixture();
        fs::write(&paths.config, "theme = 'other'\npure_black = false\nlocale = 'en-US'\n[window]\nwidth = 1\nheight = 880\nx = -30\n[sidebar]\npinned = 1\ncollapsed = true").unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
        assert_eq!(loaded.theme, Theme::System);
        assert!(!loaded.pure_black);
        assert_eq!(loaded.locale, "en-US");
        assert_eq!((loaded.window.width, loaded.window.height), (1280, 880));
        assert!(loaded.window.x.is_none());
        assert!(loaded.sidebar.pinned && loaded.sidebar.collapsed);
    }

    #[test]
    fn corrupted_config_keeps_exact_backup_before_reset() {
        let (_dir, paths) = fixture();
        for original in [&b"[window"[..], &[0xff, 0xfe, 0x80]] {
            fs::write(&paths.config, original).unwrap();
            let (_, Some(ConfigWarning::Recovered(path))) = Config::load(&paths).unwrap() else {
                panic!("缺少原始文件备份");
            };
            assert_eq!(fs::read(path).unwrap(), original);
            assert_eq!(Config::load(&paths).unwrap().0, Config::default());
        }
    }

    #[test]
    fn resetting_or_saving_cannot_overwrite_newer_schema() {
        let (_dir, paths) = fixture();
        let text = "version = 2\nnew_setting = true";
        fs::write(&paths.config, text).unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::NewerVersion(2))));
        assert!(loaded.save(&paths).is_err());
        assert!(Config::default().save(&paths).is_err());
        assert_eq!(fs::read_to_string(&paths.config).unwrap(), text);
    }
}
