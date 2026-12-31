use crate::platform::hotkey::{Hotkey, HotkeyError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    ColorPicker,
}

impl HotkeyAction {
    pub const ALL: [Self; 1] = [Self::ColorPicker];

    pub fn index(self) -> usize {
        match self {
            Self::ColorPicker => 0,
        }
    }

    pub fn id(self) -> u32 {
        self.index() as u32
    }

    pub fn from_id(id: u32) -> Option<Self> {
        match id {
            0 => Some(Self::ColorPicker),
            _ => None,
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::ColorPicker => "color_picker",
        }
    }
}

pub trait Registrar {
    fn register(&self, action: HotkeyAction, hotkey: Hotkey) -> Result<(), HotkeyError>;
    fn unregister(&self, action: HotkeyAction) -> Result<(), HotkeyError>;
}

impl Registrar for crate::platform::Hotkeys {
    fn register(&self, action: HotkeyAction, hotkey: Hotkey) -> Result<(), HotkeyError> {
        crate::platform::Hotkeys::register(self, action.id(), hotkey)
    }

    fn unregister(&self, action: HotkeyAction) -> Result<(), HotkeyError> {
        crate::platform::Hotkeys::unregister(self, action.id())
    }
}

impl Registrar for Box<dyn Registrar> {
    fn register(&self, action: HotkeyAction, hotkey: Hotkey) -> Result<(), HotkeyError> {
        (**self).register(action, hotkey)
    }

    fn unregister(&self, action: HotkeyAction) -> Result<(), HotkeyError> {
        (**self).unregister(action)
    }
}

pub struct HotkeyService<R: Registrar> {
    registrar: R,
    active: [Option<Hotkey>; 1],
}

impl<R: Registrar> HotkeyService<R> {
    pub fn new(registrar: R) -> Self {
        Self {
            registrar,
            active: [None],
        }
    }

    // 先尝试注册新组合，成功后才替换当前绑定；失败时旧绑定保持有效
    pub fn apply(
        &mut self,
        action: HotkeyAction,
        desired: Option<Hotkey>,
    ) -> Result<(), HotkeyError> {
        let index = action.index();
        if self.active[index] == desired {
            return Ok(());
        }
        match desired {
            Some(hotkey) => {
                self.registrar.register(action, hotkey)?;
                self.active[index] = Some(hotkey);
                Ok(())
            }
            None => {
                self.registrar.unregister(action)?;
                self.active[index] = None;
                Ok(())
            }
        }
    }

    #[cfg(test)]
    pub fn active(&self, action: HotkeyAction) -> Option<Hotkey> {
        self.active[action.index()]
    }

    pub fn shutdown(&mut self) {
        for action in HotkeyAction::ALL {
            if self.active[action.index()].take().is_some() {
                let _ = self.registrar.unregister(action);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        conflict: Option<Hotkey>,
        unregister_fails: std::cell::Cell<bool>,
        calls: RefCell<Vec<String>>,
    }

    impl Registrar for &Fake {
        fn register(&self, action: HotkeyAction, hotkey: Hotkey) -> Result<(), HotkeyError> {
            self.calls
                .borrow_mut()
                .push(format!("register:{}:{hotkey}", action.config_key()));
            if self.conflict == Some(hotkey) {
                Err(HotkeyError::Conflict)
            } else {
                Ok(())
            }
        }

        fn unregister(&self, action: HotkeyAction) -> Result<(), HotkeyError> {
            self.calls
                .borrow_mut()
                .push(format!("unregister:{}", action.config_key()));
            if self.unregister_fails.replace(false) {
                Err(HotkeyError::Failed)
            } else {
                Ok(())
            }
        }
    }

    fn key(text: &str) -> Hotkey {
        Hotkey::parse(text).unwrap()
    }

    #[test]
    fn keeps_old_binding_when_new_registration_conflicts() {
        let conflict = key("Ctrl+Shift+C");
        let fake = Fake {
            conflict: Some(conflict),
            ..Default::default()
        };
        let mut service = HotkeyService::new(&fake);
        service
            .apply(HotkeyAction::ColorPicker, Some(key("F8")))
            .unwrap();
        assert_eq!(
            service.apply(HotkeyAction::ColorPicker, Some(conflict)),
            Err(HotkeyError::Conflict)
        );
        assert_eq!(service.active(HotkeyAction::ColorPicker), Some(key("F8")));
        assert_eq!(
            fake.calls.borrow().as_slice(),
            [
                "register:color_picker:F8",
                "register:color_picker:Ctrl+Shift+C"
            ]
        );
    }

    #[test]
    fn failed_clear_keeps_active_binding() {
        let fake = Fake::default();
        let mut service = HotkeyService::new(&fake);
        service
            .apply(HotkeyAction::ColorPicker, Some(key("F8")))
            .unwrap();
        fake.unregister_fails.set(true);
        assert_eq!(
            service.apply(HotkeyAction::ColorPicker, None),
            Err(HotkeyError::Failed)
        );
        assert_eq!(service.active(HotkeyAction::ColorPicker), Some(key("F8")));
        service.apply(HotkeyAction::ColorPicker, None).unwrap();
        assert_eq!(service.active(HotkeyAction::ColorPicker), None);
        assert_eq!(
            fake.calls.borrow().as_slice(),
            [
                "register:color_picker:F8",
                "unregister:color_picker",
                "unregister:color_picker"
            ]
        );
    }

    #[test]
    fn applies_clears_and_shuts_down_registrations() {
        let fake = Fake::default();
        let mut service = HotkeyService::new(&fake);
        service
            .apply(HotkeyAction::ColorPicker, Some(key("F9")))
            .unwrap();
        service
            .apply(HotkeyAction::ColorPicker, Some(key("F9")))
            .unwrap();
        service.apply(HotkeyAction::ColorPicker, None).unwrap();
        service
            .apply(HotkeyAction::ColorPicker, Some(key("Ctrl+Alt+C")))
            .unwrap();
        assert_eq!(
            service.active(HotkeyAction::ColorPicker),
            Some(key("Ctrl+Alt+C"))
        );
        service.shutdown();
        assert_eq!(service.active(HotkeyAction::ColorPicker), None);
        assert_eq!(
            fake.calls.borrow().as_slice(),
            [
                "register:color_picker:F9",
                "unregister:color_picker",
                "register:color_picker:Ctrl+Alt+C",
                "unregister:color_picker"
            ]
        );
    }
}
