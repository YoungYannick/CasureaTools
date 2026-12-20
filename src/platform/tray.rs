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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrayRegistryFailure {
    StillPresent,
    System(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayRegistryCleanup {
    pub registry_key: String,
    pub removed: bool,
    pub reason: Option<TrayRegistryFailure>,
}

#[cfg(windows)]
mod backend {
    use super::{
        TRAY_GUID, TRAY_GUID_TEXT, TrayCategory, TrayError, TrayEvent, TrayLabels,
        TrayRegistryCleanup, TrayRegistryFailure, TrayStatus,
    };
    use std::fmt;
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    };
    use windows::Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
            WIN32_ERROR,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_WRITE, REG_SAM_FLAGS, REG_SZ,
            RegCloseKey, RegDeleteTreeW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
        },
    };
    use windows::core::{PCWSTR, PWSTR};

    const ID_SHOW: &str = "tray.show";
    const ID_QUICK_STOP: &str = "tray.share.quick_stop";
    const ID_SHARE_MENU: &str = "tray.nav.file_share";
    const ID_STATUS: &str = "tray.share.status";
    const ID_TOGGLE: &str = "tray.share.toggle";
    const ID_HOME: &str = "tray.share.home";
    const ID_SETTINGS: &str = "tray.settings";
    const ID_EXIT: &str = "tray.exit";
    const NAV_PREFIX: &str = "tray.nav.";
    const NOTIFY_ICON_SETTINGS: &str = r"Control Panel\NotifyIconSettings";
    const REGISTRY_PREFIX: &str = r"HKEY_CURRENT_USER\Control Panel\NotifyIconSettings";
    const KEY_DELETE: REG_SAM_FLAGS = REG_SAM_FLAGS(0x0001_0000);

    struct CategoryMenu {
        submenu: Submenu,
        pages: Vec<CategoryPage>,
    }

    enum CategoryPage {
        Navigate { id: String, item: MenuItem },
        Share,
    }

    pub(crate) struct Tray {
        icon: TrayIcon,
        menu: Menu,
        show: MenuItem,
        quick_stop: MenuItem,
        quick_stop_visible: bool,
        categories: Vec<CategoryMenu>,
        share: Submenu,
        status: MenuItem,
        toggle: MenuItem,
        home: MenuItem,
        settings: MenuItem,
        exit: MenuItem,
    }

    impl Tray {
        pub(crate) fn create(labels: &TrayLabels, status: &TrayStatus) -> Result<Self, TrayError> {
            let menu = Menu::new();
            let show = MenuItem::with_id(ID_SHOW, &labels.show, true, None);
            let quick_stop = MenuItem::with_id(
                ID_QUICK_STOP,
                &status.share_toggle,
                status.share_toggle_enabled,
                None,
            );
            let status_item = MenuItem::with_id(ID_STATUS, &status.status, false, None);
            let toggle = MenuItem::with_id(
                ID_TOGGLE,
                &status.share_toggle,
                status.share_toggle_enabled,
                None,
            );
            let home =
                MenuItem::with_id(ID_HOME, &labels.open_home, status.open_home_enabled, None);
            let share = Submenu::with_id_and_items(
                ID_SHARE_MENU,
                &labels.share,
                true,
                &[&status_item, &toggle, &home],
            )
            .map_err(failure)?;
            let mut categories = Vec::with_capacity(labels.categories.len());
            let mut share_found = false;
            for (index, category) in labels.categories.iter().enumerate() {
                let pages = category_pages(category, &mut share_found);
                let items: Vec<&dyn IsMenuItem> = pages
                    .iter()
                    .map(|entry| match entry {
                        CategoryPage::Navigate { item, .. } => item as &dyn IsMenuItem,
                        CategoryPage::Share => &share as &dyn IsMenuItem,
                    })
                    .collect();
                let submenu = Submenu::with_id_and_items(
                    format!("tray.category.{index}"),
                    &category.label,
                    true,
                    &items,
                )
                .map_err(failure)?;
                categories.push(CategoryMenu { submenu, pages });
            }
            if !share_found {
                return Err(TrayError::MissingFileShare);
            }
            let settings = MenuItem::with_id(ID_SETTINGS, &labels.settings, true, None);
            let exit = MenuItem::with_id(ID_EXIT, &labels.exit, true, None);
            let separator_after_show = PredefinedMenuItem::separator();
            let separator_before_settings = PredefinedMenuItem::separator();
            let separator_before_exit = PredefinedMenuItem::separator();
            let quick_stop_visible = status.share_running;
            {
                let mut items: Vec<&dyn IsMenuItem> = vec![&show, &separator_after_show];
                if quick_stop_visible {
                    items.push(&quick_stop);
                }
                items.extend(
                    categories
                        .iter()
                        .map(|category| &category.submenu as &dyn IsMenuItem),
                );
                items.push(&separator_before_settings);
                items.push(&settings);
                items.push(&separator_before_exit);
                items.push(&exit);
                menu.append_items(&items).map_err(failure)?;
            }
            let icon = TrayIconBuilder::new()
                .with_id("casurea-tools")
                .with_guid(TRAY_GUID)
                .with_menu(Box::new(menu.clone()))
                .with_icon(load_icon()?)
                .with_tooltip(&status.tooltip)
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true)
                .build()
                .map_err(failure)?;
            // 提示文本在构建时已随 NIF_GUID 一并注册，此后不再调用 set_tooltip
            // tray-icon 0.28 的 Windows 实现发 NIM_MODIFY 时不携带 NIF_GUID，会以 E_FAIL 失败
            Ok(Self {
                icon,
                menu,
                show,
                quick_stop,
                quick_stop_visible,
                categories,
                share,
                status: status_item,
                toggle,
                home,
                settings,
                exit,
            })
        }

        pub(crate) fn update(
            &mut self,
            labels: &TrayLabels,
            status: &TrayStatus,
        ) -> Result<(), TrayError> {
            if !self.compatible(labels) {
                return Err(TrayError::IncompatibleMenu);
            }
            self.show.set_text(&labels.show);
            self.share.set_text(&labels.share);
            for (menu, category) in self.categories.iter().zip(&labels.categories) {
                menu.submenu.set_text(&category.label);
                for (entry, page) in menu.pages.iter().zip(&category.pages) {
                    if let CategoryPage::Navigate { item, .. } = entry {
                        item.set_text(&page.label);
                    }
                }
            }
            self.status.set_text(&status.status);
            self.toggle.set_text(&status.share_toggle);
            self.toggle.set_enabled(status.share_toggle_enabled);
            self.home.set_text(&labels.open_home);
            self.home.set_enabled(status.open_home_enabled);
            self.quick_stop.set_text(&status.share_toggle);
            self.quick_stop.set_enabled(status.share_toggle_enabled);
            if status.share_running != self.quick_stop_visible {
                if status.share_running {
                    self.menu.insert(&self.quick_stop, 2).map_err(failure)?;
                } else {
                    self.menu.remove(&self.quick_stop).map_err(failure)?;
                }
                self.quick_stop_visible = status.share_running;
            }
            self.settings.set_text(&labels.settings);
            self.exit.set_text(&labels.exit);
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
                    _ => {}
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                let id = event.id();
                let parsed = match id.as_ref() {
                    ID_SHOW => TrayEvent::ShowWindow,
                    ID_QUICK_STOP | ID_TOGGLE => TrayEvent::ToggleShare,
                    ID_HOME => TrayEvent::OpenShareHome,
                    ID_SETTINGS => TrayEvent::OpenSettings,
                    ID_EXIT => TrayEvent::Exit,
                    value => {
                        let Some(page) = value.strip_prefix(NAV_PREFIX) else {
                            continue;
                        };
                        TrayEvent::Navigate(page.to_owned())
                    }
                };
                events.push(parsed);
            }
            events
        }

        pub(crate) fn registry_keys(&self) -> Result<Vec<String>, TrayError> {
            matching_registry_keys().map_err(TrayError::Failed)
        }

        fn compatible(&self, labels: &TrayLabels) -> bool {
            self.categories.len() == labels.categories.len()
                && self
                    .categories
                    .iter()
                    .zip(&labels.categories)
                    .all(|(menu, category)| {
                        menu.pages.len() == category.pages.len()
                            && menu.pages.iter().zip(&category.pages).all(|(entry, page)| {
                                match entry {
                                    CategoryPage::Navigate { id, .. } => id == &page.id,
                                    CategoryPage::Share => page.id == "file_share",
                                }
                            })
                    })
        }

        pub(crate) fn shutdown(self) -> Result<Vec<TrayRegistryCleanup>, TrayError> {
            // 先向 Shell 注销当前实例，再清除固定 GUID 对应的缓存项
            drop(self.icon);
            cleanup_registry_keys().map_err(TrayError::Failed)
        }
    }

    struct OwnedKey(HKEY);

    impl Drop for OwnedKey {
        fn drop(&mut self) {
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn matching_registry_keys() -> Result<Vec<String>, String> {
        let executable = current_executable()?;
        let parent = match open_registry_key(NOTIFY_ICON_SETTINGS, KEY_READ) {
            Ok(parent) => parent,
            Err(RegistryOpenError::Missing) => return Ok(Vec::new()),
            Err(RegistryOpenError::Failed(reason)) => return Err(reason),
        };
        let mut keys = Vec::new();
        for subkey in enumerate_subkeys(parent.0)? {
            let child = match open_registry_key(
                &format!(r"{NOTIFY_ICON_SETTINGS}\{subkey}"),
                KEY_QUERY_VALUE,
            ) {
                Ok(child) => child,
                Err(RegistryOpenError::Missing) => continue,
                Err(RegistryOpenError::Failed(reason)) => return Err(reason),
            };
            if registry_entry_matches(child.0, &executable)? {
                keys.push(full_registry_key(&subkey));
            }
        }
        Ok(keys)
    }

    fn cleanup_registry_keys() -> Result<Vec<TrayRegistryCleanup>, String> {
        let executable = current_executable()?;
        let parent =
            match open_registry_key(NOTIFY_ICON_SETTINGS, KEY_READ | KEY_WRITE | KEY_DELETE) {
                Ok(parent) => parent,
                Err(RegistryOpenError::Missing) => return Ok(Vec::new()),
                Err(RegistryOpenError::Failed(reason)) => return Err(reason),
            };
        let mut cleanup = Vec::new();
        for subkey in enumerate_subkeys(parent.0)? {
            let full = full_registry_key(&subkey);
            let child = match open_registry_key(
                &format!(r"{NOTIFY_ICON_SETTINGS}\{subkey}"),
                KEY_QUERY_VALUE,
            ) {
                Ok(child) => child,
                Err(RegistryOpenError::Missing) => continue,
                Err(RegistryOpenError::Failed(reason)) => return Err(reason),
            };
            let matches = registry_entry_matches(child.0, &executable)?;
            drop(child);
            if !matches {
                continue;
            }

            let name = wide(&subkey);
            let delete = unsafe { RegDeleteTreeW(parent.0, PCWSTR(name.as_ptr())) };
            let absent = match open_registry_key(
                &format!(r"{NOTIFY_ICON_SETTINGS}\{subkey}"),
                KEY_QUERY_VALUE,
            ) {
                Ok(_) => false,
                Err(RegistryOpenError::Missing) => true,
                Err(RegistryOpenError::Failed(reason)) => {
                    cleanup.push(TrayRegistryCleanup {
                        registry_key: full,
                        removed: false,
                        reason: Some(TrayRegistryFailure::System(reason)),
                    });
                    continue;
                }
            };
            cleanup.push(TrayRegistryCleanup {
                registry_key: full,
                removed: absent,
                reason: (!absent).then(|| {
                    if delete != ERROR_SUCCESS {
                        TrayRegistryFailure::System(registry_error(delete))
                    } else {
                        TrayRegistryFailure::StillPresent
                    }
                }),
            });
        }
        Ok(cleanup)
    }

    fn registry_entry_matches(key: HKEY, executable: &str) -> Result<bool, String> {
        if let Some(guid) = registry_string(key, "IconGuid")? {
            return Ok(guid.eq_ignore_ascii_case(TRAY_GUID_TEXT));
        }
        let Some(path) = registry_string(key, "ExecutablePath")? else {
            return Ok(false);
        };
        Ok(same_executable(&path, executable))
    }

    enum RegistryOpenError {
        Missing,
        Failed(String),
    }

    fn open_registry_key(
        path: &str,
        access: windows::Win32::System::Registry::REG_SAM_FLAGS,
    ) -> Result<OwnedKey, RegistryOpenError> {
        let path = wide(path);
        let mut key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                access,
                &mut key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Err(RegistryOpenError::Missing);
        }
        if status != ERROR_SUCCESS {
            return Err(RegistryOpenError::Failed(registry_error(status)));
        }
        Ok(OwnedKey(key))
    }

    fn enumerate_subkeys(key: HKEY) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        let mut index = 0;
        loop {
            let mut buffer = [0u16; 256];
            let mut length = buffer.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut length,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                return Ok(names);
            }
            if status != ERROR_SUCCESS {
                return Err(registry_error(status));
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
            index += 1;
        }
    }

    fn registry_string(key: HKEY, name: &str) -> Result<Option<String>, String> {
        let name = wide(name);
        let mut kind = REG_SZ;
        let mut length = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut length),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(registry_error(status));
        }
        if kind != REG_SZ {
            return Ok(None);
        }
        let mut value = vec![0u16; length.div_ceil(2) as usize];
        let mut actual = length;
        let status = unsafe {
            RegQueryValueExW(
                key,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(value.as_mut_ptr().cast()),
                Some(&mut actual),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(registry_error(status));
        }
        let used = (actual as usize / 2).min(value.len());
        let used = value[..used]
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(used);
        Ok(Some(String::from_utf16_lossy(&value[..used])))
    }

    fn current_executable() -> Result<String, String> {
        let path = std::env::current_exe().map_err(|error| error.to_string())?;
        let path = dunce::canonicalize(&path).unwrap_or(path);
        Ok(path.to_string_lossy().into_owned())
    }

    fn same_executable(left: &str, right: &str) -> bool {
        left.eq_ignore_ascii_case(right)
    }

    fn full_registry_key(subkey: &str) -> String {
        format!(r"{REGISTRY_PREFIX}\{subkey}")
    }

    fn registry_error(status: WIN32_ERROR) -> String {
        std::io::Error::from_raw_os_error(status.0 as i32).to_string()
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn category_pages(category: &TrayCategory, share_found: &mut bool) -> Vec<CategoryPage> {
        category
            .pages
            .iter()
            .map(|page| {
                if page.id == "file_share" {
                    *share_found = true;
                    CategoryPage::Share
                } else {
                    CategoryPage::Navigate {
                        id: page.id.clone(),
                        item: MenuItem::with_id(
                            format!("{NAV_PREFIX}{}", page.id),
                            &page.label,
                            true,
                            None,
                        ),
                    }
                }
            })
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
    use super::{TrayError, TrayEvent, TrayLabels, TrayRegistryCleanup, TrayStatus};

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

        pub(crate) fn registry_keys(&self) -> Result<Vec<String>, TrayError> {
            Ok(Vec::new())
        }

        pub(crate) fn shutdown(self) -> Result<Vec<TrayRegistryCleanup>, TrayError> {
            Ok(Vec::new())
        }
    }
}

pub(crate) use backend::Tray;
