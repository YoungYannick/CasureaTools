use std::fmt;

const TRAY_GUID: u128 = 0x4354_5354_5241_5900_0000_0000_0000_0001;
const TRAY_GUID_TEXT: &str = "{43545354-5241-5900-0000-000000000001}";

pub(crate) fn tray_guid_text() -> &'static str {
    TRAY_GUID_TEXT
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayPage {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayCategory {
    pub label: String,
    pub pages: Vec<TrayPage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayLabels {
    pub show: String,
    pub share: String,
    pub categories: Vec<TrayCategory>,
    pub open_home: String,
    pub settings: String,
    pub exit: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrayStatus {
    pub tooltip: String,
    pub status: String,
    pub share_toggle: String,
    pub share_toggle_enabled: bool,
    pub share_running: bool,
    pub open_home_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrayEvent {
    ShowWindow,
    OpenMenu { x: i32, y: i32 },
    ToggleShare,
    OpenShareHome,
    Navigate(String),
    OpenSettings,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrayError {
    #[cfg(not(windows))]
    Unsupported,
    MissingFileShare,
    IncompatibleMenu,
    Failed(String),
}

impl TrayError {
    pub(crate) fn message_key(&self) -> Option<&'static str> {
        match self {
            #[cfg(not(windows))]
            Self::Unsupported => Some("tray.error_unsupported"),
            Self::MissingFileShare => Some("tray.error_missing_file_share"),
            Self::IncompatibleMenu => Some("tray.error_incompatible_menu"),
            Self::Failed(_) => None,
        }
    }

    pub(crate) fn diagnostic(&self) -> &str {
        match self {
            #[cfg(not(windows))]
            Self::Unsupported => "tray.error_unsupported",
            Self::MissingFileShare => "tray.error_missing_file_share",
            Self::IncompatibleMenu => "tray.error_incompatible_menu",
            Self::Failed(reason) => reason,
        }
    }
}

impl fmt::Display for TrayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic())
    }
}

#[cfg(windows)]
pub(crate) fn configure_menu_window(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::platform::windows::WindowExtWindows;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    window.with_winit_window(|window| {
        window.set_skip_taskbar(true);
        window.set_undecorated_shadow(false);
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        // SAFETY: 句柄来自当前窗口，读写扩展样式只影响该窗口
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
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn configure_menu_window(_: &slint::Window) {}

#[cfg(windows)]
mod backend {
    use super::{TRAY_GUID, TrayError, TrayEvent, TrayLabels, TrayStatus};
    use std::fmt;
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    pub(crate) struct Tray {
        icon: TrayIcon,
        structure: Vec<Vec<String>>,
    }

    impl Tray {
        pub(crate) fn create(labels: &TrayLabels, status: &TrayStatus) -> Result<Self, TrayError> {
            if !labels
                .categories
                .iter()
                .any(|category| category.pages.iter().any(|page| page.id == "file_share"))
            {
                return Err(TrayError::MissingFileShare);
            }
            let icon = TrayIconBuilder::new()
                .with_id("casurea-tools")
                .with_guid(TRAY_GUID)
                .with_icon(load_icon()?)
                .with_tooltip(&status.tooltip)
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(false)
                .build()
                .map_err(failure)?;
            // 提示文本在构建时已随 NIF_GUID 一并注册，此后不再调用 set_tooltip
            // tray-icon 0.28 的 Windows 实现发 NIM_MODIFY 时不携带 NIF_GUID，会以 E_FAIL 失败
            Ok(Self {
                icon,
                structure: structure(labels),
            })
        }

        pub(crate) fn update(
            &mut self,
            labels: &TrayLabels,
            _status: &TrayStatus,
        ) -> Result<(), TrayError> {
            let next = structure(labels);
            if next != self.structure {
                return Err(TrayError::IncompatibleMenu);
            }
            self.structure = next;
            Ok(())
        }

        pub(crate) fn poll(&self) -> Vec<TrayEvent> {
            let mut events = Vec::new();
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if event.id() != self.icon.id() {
                    continue;
                }
                match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => events.push(TrayEvent::ShowWindow),
                    TrayIconEvent::Click {
                        button: MouseButton::Right,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } => events.push(TrayEvent::OpenMenu {
                        x: position.x.round() as i32,
                        y: position.y.round() as i32,
                    }),
                    _ => {}
                }
            }
            events
        }

        pub(crate) fn shutdown(self) {
            // 由 tray-icon 向 Shell 注销当前图标，不直接修改系统缓存
            drop(self.icon);
        }
    }

    fn structure(labels: &TrayLabels) -> Vec<Vec<String>> {
        labels
            .categories
            .iter()
            .map(|category| category.pages.iter().map(|page| page.id.clone()).collect())
            .collect()
    }

    fn load_icon() -> Result<Icon, TrayError> {
        if let Ok(icon) = Icon::from_resource(1, None) {
            return Ok(icon);
        }
        let image = image::load_from_memory(include_bytes!("../../assets/icons/app-mark.png"))
            .map_err(failure)?
            .to_rgba8();
        let (width, height) = image.dimensions();
        Icon::from_rgba(image.into_raw(), width, height).map_err(failure)
    }

    fn failure(error: impl fmt::Display) -> TrayError {
        TrayError::Failed(error.to_string())
    }
}

#[cfg(not(windows))]
mod backend {
    use super::{TrayError, TrayEvent, TrayLabels, TrayStatus};

    pub(crate) struct Tray;

    impl Tray {
        pub(crate) fn create(_: &TrayLabels, _: &TrayStatus) -> Result<Self, TrayError> {
            Err(TrayError::Unsupported)
        }

        pub(crate) fn update(&mut self, _: &TrayLabels, _: &TrayStatus) -> Result<(), TrayError> {
            Err(TrayError::Unsupported)
        }

        pub(crate) fn poll(&self) -> Vec<TrayEvent> {
            Vec::new()
        }

        pub(crate) fn shutdown(self) {}
    }
}

pub(crate) use backend::Tray;
