use crate::platform::hotkey::{Hotkey, HotkeyError, Modifiers};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage, UnregisterClassW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_HOTKEY, WNDCLASSEXW,
};
use windows::core::{HRESULT, PCWSTR};

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
static CLASS_COUNTER: AtomicU32 = AtomicU32::new(0);

enum Command {
    Register {
        action: u32,
        hotkey: Hotkey,
        reply: SyncSender<Result<(), HotkeyError>>,
    },
    Unregister {
        action: u32,
        reply: SyncSender<()>,
    },
    Shutdown {
        reply: SyncSender<()>,
    },
}

pub(crate) struct Hotkeys {
    window: isize,
    sender: Sender<Command>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Hotkeys {
    pub(crate) fn start(
        on_trigger: impl Fn(u32) + Send + Sync + 'static,
    ) -> Result<Self, HotkeyError> {
        let (sender, receiver) = mpsc::channel();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("casurea-hotkeys".into())
            .spawn(move || run_loop(receiver, ready_sender, on_trigger))
            .map_err(|_| HotkeyError::Failed)?;
        let window = match ready_receiver.recv_timeout(REPLY_TIMEOUT) {
            Ok(Ok(window)) => window,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(error);
            }
            Err(_) => {
                let _ = thread.join();
                return Err(HotkeyError::Failed);
            }
        };
        Ok(Self {
            window,
            sender,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(crate) fn register(&self, action: u32, hotkey: Hotkey) -> Result<(), HotkeyError> {
        let (reply, response) = mpsc::sync_channel(1);
        self.send(Command::Register {
            action,
            hotkey,
            reply,
        })?;
        response
            .recv_timeout(REPLY_TIMEOUT)
            .unwrap_or(Err(HotkeyError::Failed))
    }

    pub(crate) fn unregister(&self, action: u32) {
        let (reply, response) = mpsc::sync_channel(1);
        if self.send(Command::Unregister { action, reply }).is_ok() {
            let _ = response.recv_timeout(REPLY_TIMEOUT);
        }
    }

    pub(crate) fn shutdown(&self) {
        let (reply, response) = mpsc::sync_channel(1);
        if self.send(Command::Shutdown { reply }).is_ok() {
            let _ = response.recv_timeout(REPLY_TIMEOUT);
        }
        if let Some(thread) = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = thread.join();
        }
    }

    fn send(&self, command: Command) -> Result<(), HotkeyError> {
        self.sender.send(command).map_err(|_| HotkeyError::Failed)?;
        let window = HWND(self.window as *mut c_void);
        // SAFETY: 窗口句柄由快捷键线程创建并保持存活，只投递唤醒消息
        unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) }
            .map_err(|_| HotkeyError::Failed)
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_loop(
    receiver: Receiver<Command>,
    ready: SyncSender<Result<isize, HotkeyError>>,
    on_trigger: impl Fn(u32) + Send + Sync + 'static,
) {
    let class_name: Vec<u16> = format!(
        "CasureaToolsHotkey{}\0",
        CLASS_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
    .encode_utf16()
    .collect();
    // SAFETY: 只读取当前模块句柄
    let module = match unsafe { GetModuleHandleW(None) } {
        Ok(module) => module,
        Err(_) => {
            let _ = ready.send(Err(HotkeyError::Failed));
            return;
        }
    };
    let instance = HINSTANCE(module.0);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: 窗口类结构有效，类名在本次线程存活期间保持有效
    if unsafe { RegisterClassExW(&class) } == 0 {
        let _ = ready.send(Err(HotkeyError::Failed));
        return;
    }
    // SAFETY: 创建只接收消息的隐藏窗口，不显示在桌面或任务栏
    let window = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
    } {
        Ok(window) => window,
        Err(_) => {
            // SAFETY: 类刚注册成功，释放类注册
            unsafe {
                let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(instance));
            }
            let _ = ready.send(Err(HotkeyError::Failed));
            return;
        }
    };
    let _ = ready.send(Ok(window.0 as isize));
    let mut slots: HashMap<i32, (u32, Hotkey)> = HashMap::new();
    let mut next_slot = 1i32;
    loop {
        let mut message = MSG::default();
        // SAFETY: message 是有效可写结构，读取当前线程消息队列
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        if message.message == WM_HOTKEY {
            let slot = message.wParam.0 as i32;
            if let Some((action, _)) = slots.get(&slot) {
                on_trigger(*action);
            }
            continue;
        }
        if message.message == WM_APP {
            while let Ok(command) = receiver.try_recv() {
                match command {
                    Command::Register {
                        action,
                        hotkey,
                        reply,
                    } => {
                        let result =
                            register_action(window, &mut slots, &mut next_slot, action, hotkey);
                        let _ = reply.send(result);
                    }
                    Command::Unregister { action, reply } => {
                        unregister_action(window, &mut slots, action);
                        let _ = reply.send(());
                    }
                    Command::Shutdown { reply } => {
                        for slot in slots.keys() {
                            // SAFETY: slot 由本线程注册，窗口句柄有效
                            let _ = unsafe { UnregisterHotKey(Some(window), *slot) };
                        }
                        slots.clear();
                        let _ = reply.send(());
                        // SAFETY: 退出本线程消息循环
                        unsafe { PostQuitMessage(0) };
                    }
                }
            }
            continue;
        }
        // SAFETY: 消息来自本线程窗口队列
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    for slot in slots.keys() {
        // SAFETY: 退出前释放仍注册的快捷键
        let _ = unsafe { UnregisterHotKey(Some(window), *slot) };
    }
    // SAFETY: 窗口与类由本线程创建，退出时释放
    unsafe {
        let _ = DestroyWindow(window);
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(instance));
    }
}

fn register_action(
    window: HWND,
    slots: &mut HashMap<i32, (u32, Hotkey)>,
    next_slot: &mut i32,
    action: u32,
    hotkey: Hotkey,
) -> Result<(), HotkeyError> {
    let existing = slots
        .iter()
        .find(|(_, (owner, _))| *owner == action)
        .map(|(slot, (_, current))| (*slot, *current));
    if let Some((_, current)) = existing
        && current == hotkey
    {
        return Ok(());
    }
    let slot = loop {
        let candidate = *next_slot;
        *next_slot = next_slot.wrapping_add(1).max(1);
        if !slots.contains_key(&candidate) {
            break candidate;
        }
    };
    // SAFETY: 窗口句柄属于当前线程，快捷键参数由纯逻辑模型校验
    if let Err(error) = unsafe {
        RegisterHotKey(
            Some(window),
            slot,
            modifiers(hotkey),
            hotkey.key.virtual_key(),
        )
    } {
        return Err(
            if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED) {
                HotkeyError::Conflict
            } else {
                HotkeyError::Failed
            },
        );
    }
    if let Some((old_slot, _)) = existing {
        // SAFETY: 新组合注册成功后再注销旧组合，失败时旧绑定保持不变
        let _ = unsafe { UnregisterHotKey(Some(window), old_slot) };
        slots.remove(&old_slot);
    }
    slots.insert(slot, (action, hotkey));
    Ok(())
}

fn unregister_action(window: HWND, slots: &mut HashMap<i32, (u32, Hotkey)>, action: u32) {
    let slot = slots
        .iter()
        .find(|(_, (owner, _))| *owner == action)
        .map(|(slot, _)| *slot);
    if let Some(slot) = slot {
        // SAFETY: slot 由本线程注册，窗口句柄有效
        let _ = unsafe { UnregisterHotKey(Some(window), slot) };
        slots.remove(&slot);
    }
}

fn modifiers(hotkey: Hotkey) -> HOT_KEY_MODIFIERS {
    let mut flags = MOD_NOREPEAT.0;
    if hotkey.modifiers.contains(Modifiers::CONTROL) {
        flags |= MOD_CONTROL.0;
    }
    if hotkey.modifiers.contains(Modifiers::ALT) {
        flags |= MOD_ALT.0;
    }
    if hotkey.modifiers.contains(Modifiers::SHIFT) {
        flags |= MOD_SHIFT.0;
    }
    if hotkey.modifiers.contains(Modifiers::SUPER) {
        flags |= MOD_WIN.0;
    }
    HOT_KEY_MODIFIERS(flags)
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: 消息只来自本线程创建的消息窗口，交给系统默认过程处理
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
