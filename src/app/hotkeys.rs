use super::SharedState;
use crate::AppWindow;
use crate::platform::hotkey::{Hotkey, HotkeyError, Key, Modifiers, Punctuation};
use crate::services::config::{Hotkeys, LogLevel};
use crate::services::hotkeys::{HotkeyAction, HotkeyService, Registrar};
use crate::services::log::Logger;
use slint::ComponentHandle;
use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};
use std::cell::RefCell;
use std::rc::Rc;

struct RuntimeState {
    service: Option<HotkeyService<Box<dyn Registrar>>>,
    recording: Option<HotkeyAction>,
    error: Option<(HotkeyAction, &'static str)>,
    modifiers: Modifiers,
}

#[derive(Clone)]
pub(super) struct HotkeyRuntime {
    state: Rc<RefCell<RuntimeState>>,
}

impl HotkeyRuntime {
    pub(super) fn start(app: &AppWindow, config: &Hotkeys, logger: &Logger) -> Self {
        let weak = app.as_weak();
        let service = match crate::platform::Hotkeys::start(move |action| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = weak.upgrade() {
                    app.invoke_hotkey_triggered(action as i32);
                }
            });
        }) {
            Ok(hotkeys) => Some(HotkeyService::new(Box::new(hotkeys) as Box<dyn Registrar>)),
            Err(error) => {
                let _ = logger.write(
                    LogLevel::Warn,
                    "hotkey.start.failed",
                    &[("reason", error.key())],
                );
                None
            }
        };
        let runtime = Self {
            state: Rc::new(RefCell::new(RuntimeState {
                service,
                recording: None,
                error: None,
                modifiers: Modifiers::NONE,
            })),
        };
        {
            let mut state = runtime.state.borrow_mut();
            let mut failure = None;
            if let Some(service) = state.service.as_mut() {
                for action in HotkeyAction::ALL {
                    let Some(hotkey) = config.hotkey(action) else {
                        continue;
                    };
                    if let Err(error) = service.apply(action, Some(hotkey)) {
                        let _ = logger.write(
                            LogLevel::Warn,
                            "hotkey.register.failed",
                            &[("action", action.config_key()), ("reason", error.key())],
                        );
                        failure = Some((action, error.key()));
                    }
                }
            } else if let Some(action) = HotkeyAction::ALL
                .into_iter()
                .find(|action| config.hotkey(*action).is_some())
            {
                failure = Some((action, HotkeyError::Unsupported.key()));
            }
            if let Some(failure) = failure {
                state.error = Some(failure);
            }
        }
        runtime.sync(app, config);
        runtime
    }

    #[cfg(test)]
    pub(crate) fn disabled() -> Self {
        Self {
            state: Rc::new(RefCell::new(RuntimeState {
                service: None,
                recording: None,
                error: None,
                modifiers: Modifiers::NONE,
            })),
        }
    }

    pub(super) fn is_recording(&self) -> bool {
        self.state.borrow().recording.is_some()
    }

    pub(super) fn begin_recording(
        &self,
        app: &AppWindow,
        shared: &SharedState,
        action: HotkeyAction,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.recording = Some(action);
            state.error = None;
            state.modifiers = Modifiers::NONE;
        }
        let config = shared.borrow().config.hotkeys.clone();
        self.sync(app, &config);
    }

    pub(super) fn cancel_recording(&self, app: &AppWindow, shared: &SharedState) {
        {
            let mut state = self.state.borrow_mut();
            state.recording = None;
            state.modifiers = Modifiers::NONE;
        }
        let config = shared.borrow().config.hotkeys.clone();
        self.sync(app, &config);
    }

    pub(super) fn clear(&self, app: &AppWindow, shared: &SharedState, action: HotkeyAction) {
        let result = self.apply_binding(app, shared, action, None);
        {
            let mut state = self.state.borrow_mut();
            state.recording = None;
            state.modifiers = Modifiers::NONE;
            match result {
                Ok(()) => {
                    if state.error.is_some_and(|(current, _)| current == action) {
                        state.error = None;
                    }
                }
                Err(key) => state.error = Some((action, key)),
            }
        }
        let config = shared.borrow().config.hotkeys.clone();
        self.sync(app, &config);
    }

    pub(super) fn reset(&self, app: &AppWindow, config: &Hotkeys) {
        {
            let mut state = self.state.borrow_mut();
            state.recording = None;
            state.modifiers = Modifiers::NONE;
            state.error = None;
            if let Some(service) = state.service.as_mut() {
                for action in HotkeyAction::ALL {
                    let _ = service.apply(action, None);
                }
            }
        }
        self.sync(app, config);
    }

    pub(super) fn shutdown(&self) {
        let mut state = self.state.borrow_mut();
        state.recording = None;
        state.modifiers = Modifiers::NONE;
        if let Some(service) = state.service.as_mut() {
            service.shutdown();
        }
        state.service = None;
    }

    pub(super) fn handle_event(
        &self,
        app: &AppWindow,
        shared: &SharedState,
        event: &WindowEvent,
    ) -> bool {
        let Some(action) = self.state.borrow().recording else {
            return false;
        };
        match event {
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                let mut flags = Modifiers::NONE;
                if state.control_key() {
                    flags = flags | Modifiers::CONTROL;
                }
                if state.alt_key() {
                    flags = flags | Modifiers::ALT;
                }
                if state.shift_key() {
                    flags = flags | Modifiers::SHIFT;
                }
                if state.super_key() {
                    flags = flags | Modifiers::SUPER;
                }
                self.state.borrow_mut().modifiers = flags;
                true
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed || event.repeat {
                    return true;
                }
                let PhysicalKey::Code(code) = event.physical_key else {
                    return true;
                };
                let modifiers = self.state.borrow().modifiers;
                self.handle_key(app, shared, action, modifiers, code);
                true
            }
            _ => false,
        }
    }

    fn handle_key(
        &self,
        app: &AppWindow,
        shared: &SharedState,
        action: HotkeyAction,
        modifiers: Modifiers,
        code: KeyCode,
    ) {
        if code == KeyCode::Escape {
            if modifiers.is_empty() {
                self.cancel_recording(app, shared);
            }
            return;
        }
        let Some(key) = map_key_code(code) else {
            return;
        };
        match Hotkey::new(modifiers, key) {
            Ok(hotkey) => self.finish_recording(app, shared, action, Some(hotkey)),
            Err(error) => {
                self.state.borrow_mut().error = Some((action, error.key()));
                let config = shared.borrow().config.hotkeys.clone();
                self.sync(app, &config);
            }
        }
    }

    fn finish_recording(
        &self,
        app: &AppWindow,
        shared: &SharedState,
        action: HotkeyAction,
        desired: Option<Hotkey>,
    ) {
        let result = self.apply_binding(app, shared, action, desired);
        {
            let mut state = self.state.borrow_mut();
            state.recording = None;
            state.modifiers = Modifiers::NONE;
            match result {
                Ok(()) => {
                    if state.error.is_some_and(|(current, _)| current == action) {
                        state.error = None;
                    }
                }
                Err(key) => state.error = Some((action, key)),
            }
        }
        let config = shared.borrow().config.hotkeys.clone();
        self.sync(app, &config);
    }

    fn apply_binding(
        &self,
        _app: &AppWindow,
        shared: &SharedState,
        action: HotkeyAction,
        desired: Option<Hotkey>,
    ) -> Result<(), &'static str> {
        let old = shared.borrow().config.hotkeys.hotkey(action);
        let result = {
            let mut state = self.state.borrow_mut();
            match state.service.as_mut() {
                Some(service) => service.apply(action, desired),
                None => {
                    if desired.is_some() {
                        Err(HotkeyError::Unsupported)
                    } else {
                        Ok(())
                    }
                }
            }
        };
        if let Err(error) = result {
            return Err(error.key());
        }
        let canonical = desired.map(|hotkey| hotkey.display()).unwrap_or_default();
        let saved = {
            let mut state = shared.borrow_mut();
            let mut next = state.config.clone();
            next.hotkeys.set(action, canonical);
            if state.persist(&next, "hotkeys").is_ok() {
                state.config = next;
                true
            } else {
                false
            }
        };
        if !saved {
            if let Some(service) = self.state.borrow_mut().service.as_mut()
                && let Err(error) = service.apply(action, old)
            {
                // 旧组合可能已被其他程序占用，回滚失败也不能留下未保存的新绑定
                let _ = service.apply(action, None);
                shared.borrow().log(
                    LogLevel::Warn,
                    "hotkey.rollback.failed",
                    &[("action", action.config_key()), ("reason", error.key())],
                );
            }
            return Err("hotkey.save_failed");
        }
        Ok(())
    }

    fn sync(&self, app: &AppWindow, config: &Hotkeys) {
        let state = self.state.borrow();
        app.set_color_hotkey(config.color_picker.as_str().into());
        app.set_recording_hotkey(
            state
                .recording
                .map(|action| action.index() as i32)
                .unwrap_or(-1),
        );
        match state.error {
            Some((action, key)) => {
                app.set_hotkey_error(key.into());
                app.set_hotkey_error_action(action.index() as i32);
            }
            None => {
                app.set_hotkey_error("".into());
                app.set_hotkey_error_action(-1);
            }
        }
    }
}

pub(super) fn sync_initial(app: &AppWindow, config: &Hotkeys) {
    app.set_color_hotkey(config.color_picker.as_str().into());
    app.set_recording_hotkey(-1);
    app.set_hotkey_error("".into());
    app.set_hotkey_error_action(-1);
}

fn map_key_code(code: KeyCode) -> Option<Key> {
    use KeyCode::*;
    Some(match code {
        F1 => Key::Function(1),
        F2 => Key::Function(2),
        F3 => Key::Function(3),
        F4 => Key::Function(4),
        F5 => Key::Function(5),
        F6 => Key::Function(6),
        F7 => Key::Function(7),
        F8 => Key::Function(8),
        F9 => Key::Function(9),
        F10 => Key::Function(10),
        F11 => Key::Function(11),
        F12 => Key::Function(12),
        KeyA => Key::Letter(b'A'),
        KeyB => Key::Letter(b'B'),
        KeyC => Key::Letter(b'C'),
        KeyD => Key::Letter(b'D'),
        KeyE => Key::Letter(b'E'),
        KeyF => Key::Letter(b'F'),
        KeyG => Key::Letter(b'G'),
        KeyH => Key::Letter(b'H'),
        KeyI => Key::Letter(b'I'),
        KeyJ => Key::Letter(b'J'),
        KeyK => Key::Letter(b'K'),
        KeyL => Key::Letter(b'L'),
        KeyM => Key::Letter(b'M'),
        KeyN => Key::Letter(b'N'),
        KeyO => Key::Letter(b'O'),
        KeyP => Key::Letter(b'P'),
        KeyQ => Key::Letter(b'Q'),
        KeyR => Key::Letter(b'R'),
        KeyS => Key::Letter(b'S'),
        KeyT => Key::Letter(b'T'),
        KeyU => Key::Letter(b'U'),
        KeyV => Key::Letter(b'V'),
        KeyW => Key::Letter(b'W'),
        KeyX => Key::Letter(b'X'),
        KeyY => Key::Letter(b'Y'),
        KeyZ => Key::Letter(b'Z'),
        Digit0 => Key::Digit(b'0'),
        Digit1 => Key::Digit(b'1'),
        Digit2 => Key::Digit(b'2'),
        Digit3 => Key::Digit(b'3'),
        Digit4 => Key::Digit(b'4'),
        Digit5 => Key::Digit(b'5'),
        Digit6 => Key::Digit(b'6'),
        Digit7 => Key::Digit(b'7'),
        Digit8 => Key::Digit(b'8'),
        Digit9 => Key::Digit(b'9'),
        Minus => Key::Punctuation(Punctuation::Minus),
        Equal => Key::Punctuation(Punctuation::Equal),
        BracketLeft => Key::Punctuation(Punctuation::BracketLeft),
        BracketRight => Key::Punctuation(Punctuation::BracketRight),
        Backslash => Key::Punctuation(Punctuation::Backslash),
        Semicolon => Key::Punctuation(Punctuation::Semicolon),
        Quote => Key::Punctuation(Punctuation::Quote),
        Comma => Key::Punctuation(Punctuation::Comma),
        Period => Key::Punctuation(Punctuation::Period),
        Slash => Key::Punctuation(Punctuation::Slash),
        Backquote => Key::Punctuation(Punctuation::Backquote),
        Space => Key::Space,
        Tab => Key::Tab,
        Enter => Key::Enter,
        Backspace => Key::Backspace,
        Delete => Key::Delete,
        Insert => Key::Insert,
        Home => Key::Home,
        End => Key::End,
        PageUp => Key::PageUp,
        PageDown => Key::PageDown,
        ArrowUp => Key::Up,
        ArrowDown => Key::Down,
        ArrowLeft => Key::Left,
        ArrowRight => Key::Right,
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) fn verify_recording(app: &AppWindow) {
    use super::{State, initialize_window};
    use crate::services::config::Config;
    use crate::services::instance::Instance;
    use crate::services::locale::Locale;
    use crate::services::path_service::fixture;
    use std::rc::Rc;

    #[derive(Default, Clone)]
    struct Fake {
        conflict: Rc<RefCell<Option<Hotkey>>>,
        calls: Rc<RefCell<Vec<String>>>,
    }

    impl Registrar for Fake {
        fn register(&self, action: HotkeyAction, hotkey: Hotkey) -> Result<(), HotkeyError> {
            self.calls
                .borrow_mut()
                .push(format!("register:{}:{hotkey}", action.config_key()));
            if *self.conflict.borrow() == Some(hotkey) {
                Err(HotkeyError::Conflict)
            } else {
                Ok(())
            }
        }

        fn unregister(&self, action: HotkeyAction) {
            self.calls
                .borrow_mut()
                .push(format!("unregister:{}", action.config_key()));
        }
    }

    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Info);
    let state = Rc::new(RefCell::new(State {
        instance: Instance::acquire(&paths).unwrap().unwrap(),
        paths: paths.clone(),
        logger: logger.clone(),
        config: Config::default(),
        locale: Locale::builtins(),
        snapshot: None,
        generation: 0,
        collector_in_flight: false,
        busy: false,
        closing: false,
        notice_until: None,
        geometry_changed: None,
        geometry_notice_until: None,
        tool_settings_changed: None,
        tool_settings_notice_until: None,
        last_geometry: None,
    }));
    initialize_window(app, &state);
    let fake = Fake {
        conflict: Rc::new(RefCell::new(Some(Hotkey::parse("Ctrl+Shift+C").unwrap()))),
        calls: Rc::new(RefCell::new(Vec::new())),
    };
    let fake_calls = fake.clone();
    let runtime = HotkeyRuntime {
        state: Rc::new(RefCell::new(RuntimeState {
            service: Some(HotkeyService::new(Box::new(fake) as Box<dyn Registrar>)),
            recording: None,
            error: None,
            modifiers: Modifiers::NONE,
        })),
    };
    let press = |runtime: &HotkeyRuntime, modifiers: Modifiers, code: KeyCode| {
        runtime.handle_key(app, &state, HotkeyAction::ColorPicker, modifiers, code);
    };
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    assert_eq!(app.get_recording_hotkey(), 0);
    press(&runtime, Modifiers::NONE, KeyCode::KeyC);
    assert_eq!(app.get_hotkey_error(), "hotkey.invalid");
    assert_eq!(app.get_recording_hotkey(), 0);
    assert!(state.borrow().config.hotkeys.color_picker.is_empty());
    press(&runtime, Modifiers::CONTROL, KeyCode::KeyC);
    assert_eq!(app.get_recording_hotkey(), -1);
    assert_eq!(app.get_color_hotkey(), "Ctrl+C");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "Ctrl+C");
    assert_eq!(app.get_hotkey_error(), "");
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    press(
        &runtime,
        Modifiers::CONTROL | Modifiers::SHIFT,
        KeyCode::KeyC,
    );
    assert_eq!(app.get_hotkey_error(), "hotkey.conflict");
    assert_eq!(app.get_color_hotkey(), "Ctrl+C");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "Ctrl+C");
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    runtime.handle_key(
        app,
        &state,
        HotkeyAction::ColorPicker,
        Modifiers::NONE,
        KeyCode::Escape,
    );
    assert_eq!(app.get_recording_hotkey(), -1);
    assert_eq!(app.get_hotkey_error(), "");
    assert_eq!(app.get_color_hotkey(), "Ctrl+C");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "Ctrl+C");
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    runtime.handle_key(
        app,
        &state,
        HotkeyAction::ColorPicker,
        Modifiers::NONE,
        KeyCode::F9,
    );
    assert_eq!(app.get_color_hotkey(), "F9");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "F9");
    let config_bytes = std::fs::read(&paths.config).unwrap();
    std::fs::write(&paths.config, "version = 999999\n").unwrap();
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    press(&runtime, Modifiers::NONE, KeyCode::F10);
    assert_eq!(app.get_hotkey_error(), "hotkey.save_failed");
    assert_eq!(app.get_color_hotkey(), "F9");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "F9");
    assert_eq!(
        runtime
            .state
            .borrow()
            .service
            .as_ref()
            .unwrap()
            .active(HotkeyAction::ColorPicker),
        Hotkey::parse("F9")
    );
    *fake_calls.conflict.borrow_mut() = Hotkey::parse("F9");
    runtime.begin_recording(app, &state, HotkeyAction::ColorPicker);
    press(&runtime, Modifiers::NONE, KeyCode::F10);
    assert_eq!(app.get_hotkey_error(), "hotkey.save_failed");
    assert_eq!(app.get_recording_hotkey(), -1);
    assert_eq!(app.get_color_hotkey(), "F9");
    assert_eq!(state.borrow().config.hotkeys.color_picker, "F9");
    assert_eq!(
        runtime
            .state
            .borrow()
            .service
            .as_ref()
            .unwrap()
            .active(HotkeyAction::ColorPicker),
        None
    );
    assert_eq!(
        std::fs::read_to_string(&paths.config).unwrap(),
        "version = 999999\n"
    );
    let log = std::fs::read_to_string(paths.logs.join("CasureaTools.log")).unwrap();
    assert!(log.contains(
        "[Warn] hotkey.rollback.failed action=\"color_picker\" reason=\"hotkey.conflict\""
    ));
    std::fs::write(&paths.config, config_bytes).unwrap();
    runtime.clear(app, &state, HotkeyAction::ColorPicker);
    assert_eq!(app.get_color_hotkey(), "");
    assert!(state.borrow().config.hotkeys.color_picker.is_empty());
    runtime.shutdown();
    let calls = fake_calls.calls.borrow();
    assert!(
        calls
            .iter()
            .any(|call| call == "register:color_picker:Ctrl+C")
    );
    assert!(calls.iter().any(|call| call == "register:color_picker:F9"));
    assert!(calls.iter().any(|call| call == "unregister:color_picker"));
    app.set_color_hotkey("".into());
    app.set_busy(false);
}
