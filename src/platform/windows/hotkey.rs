use crate::platform::hotkey::{Hotkey, HotkeyError, Modifiers};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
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
    MSG, PostMessageW, RegisterClassExW, TranslateMessage, UnregisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_HOTKEY, WNDCLASSEXW,
};
use windows::core::{HRESULT, PCWSTR};

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
static CLASS_COUNTER: AtomicU32 = AtomicU32::new(0);

enum Command {
    Register {
        action: u32,
        hotkey: Hotkey,
        request: Arc<Request>,
        reply: SyncSender<()>,
    },
    Unregister {
        action: u32,
        request: Arc<Request>,
        reply: SyncSender<()>,
    },
    Shutdown {
        reply: SyncSender<()>,
    },
}

#[derive(Default)]
enum RequestState {
    #[default]
    Pending,
    Cancelled,
    Completed(Result<(), HotkeyError>),
}

#[derive(Default)]
struct Request(Mutex<RequestState>);

impl Request {
    fn pending(&self) -> bool {
        matches!(
            *self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
            RequestState::Pending
        )
    }

    fn complete(&self, result: Result<(), HotkeyError>) -> bool {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if matches!(*state, RequestState::Pending) {
            *state = RequestState::Completed(result);
            true
        } else {
            false
        }
    }

    fn finish(&self) -> Result<(), HotkeyError> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let RequestState::Completed(result) = *state {
            result
        } else {
            *state = RequestState::Cancelled;
            Err(HotkeyError::Failed)
        }
    }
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
        let (ready_sender, ready_receiver) = mpsc::sync_channel(0);
        let thread = thread::Builder::new()
            .name("casurea-hotkeys".into())
            .spawn(move || run_loop(receiver, ready_sender, on_trigger))
            .map_err(|_| HotkeyError::Failed)?;
        let window = match ready_receiver.recv_timeout(REPLY_TIMEOUT) {
            Ok(Ok(window)) => window,
            Ok(Err(error)) => {
                join_finished(thread);
                return Err(error);
            }
            Err(_) => {
                drop(ready_receiver);
                join_finished(thread);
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
        let request = Arc::new(Request::default());
        let (reply, response) = mpsc::sync_channel(1);
        if self
            .send(Command::Register {
                action,
                hotkey,
                request: request.clone(),
                reply,
            })
            .is_ok()
        {
            let _ = response.recv_timeout(REPLY_TIMEOUT);
        }
        // 超时与完成在同一状态上交接，迟到的注册会撤回新组合并保留旧绑定
        request.finish()
    }

    pub(crate) fn unregister(&self, action: u32) -> Result<(), HotkeyError> {
        let request = Arc::new(Request::default());
        let (reply, response) = mpsc::sync_channel(1);
        if self
            .send(Command::Unregister {
                action,
                request: request.clone(),
                reply,
            })
            .is_ok()
        {
            let _ = response.recv_timeout(REPLY_TIMEOUT);
        }
        // 超时与完成在同一状态上交接，迟到的注销会回滚并保留原绑定
        request.finish()
    }

    pub(crate) fn shutdown(&self) {
        let Some(thread) = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        else {
            return;
        };
        let (reply, response) = mpsc::sync_channel(1);
        if self.send(Command::Shutdown { reply }).is_ok() {
            let _ = response.recv_timeout(REPLY_TIMEOUT);
        }
        join_finished(thread);
    }

    fn send(&self, command: Command) -> Result<(), HotkeyError> {
        self.sender.send(command).map_err(|_| HotkeyError::Failed)?;
        let window = HWND(self.window as *mut c_void);
        // SAFETY: 窗口句柄由快捷键线程创建并保持存活，只投递唤醒消息
        unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) }
            .map_err(|_| HotkeyError::Failed)
    }
}

fn join_finished(thread: JoinHandle<()>) {
    // Win32 调用或触发回调可能尚未返回，超时后不能在界面线程无限等待
    if thread.is_finished() {
        let _ = thread.join();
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
    let mut slots: HashMap<i32, (u32, Hotkey)> = HashMap::new();
    let mut next_slot = 1i32;
    let mut shutdown_reply = None;
    // 零容量握手失败代表启动方已超时，直接释放窗口而不进入消息循环
    if ready.send(Ok(window.0 as isize)).is_ok() {
        'messages: loop {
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
                            request,
                            reply,
                        } => {
                            if request.pending() {
                                register_action(
                                    window,
                                    &mut slots,
                                    &mut next_slot,
                                    action,
                                    hotkey,
                                    |result| request.complete(result),
                                );
                            }
                            let _ = reply.send(());
                        }
                        Command::Unregister {
                            action,
                            request,
                            reply,
                        } => {
                            if request.pending() {
                                unregister_action(window, &mut slots, action, |result| {
                                    request.complete(result)
                                });
                            }
                            let _ = reply.send(());
                        }
                        Command::Shutdown { reply } => {
                            shutdown_reply = Some(reply);
                            break 'messages;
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
    if let Some(reply) = shutdown_reply {
        let _ = reply.send(());
    }
}

fn register_action(
    window: HWND,
    slots: &mut HashMap<i32, (u32, Hotkey)>,
    next_slot: &mut i32,
    action: u32,
    hotkey: Hotkey,
    complete: impl FnOnce(Result<(), HotkeyError>) -> bool,
) {
    let existing = slots
        .iter()
        .find(|(_, (owner, _))| *owner == action)
        .map(|(slot, (_, current))| (*slot, *current));
    if let Some((_, current)) = existing
        && current == hotkey
    {
        complete(Ok(()));
        return;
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
        complete(Err(
            if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED) {
                HotkeyError::Conflict
            } else {
                HotkeyError::Failed
            },
        ));
        return;
    }
    if !complete(Ok(())) {
        // SAFETY: 新槽位刚由本线程注册，请求超时后撤销，旧槽位尚未更改
        let _ = unsafe { UnregisterHotKey(Some(window), slot) };
        return;
    }
    if let Some((old_slot, _)) = existing {
        // SAFETY: 新组合注册成功后再注销旧组合，失败时旧绑定保持不变
        let _ = unsafe { UnregisterHotKey(Some(window), old_slot) };
        slots.remove(&old_slot);
    }
    slots.insert(slot, (action, hotkey));
}

fn unregister_action(
    window: HWND,
    slots: &mut HashMap<i32, (u32, Hotkey)>,
    action: u32,
    complete: impl FnOnce(Result<(), HotkeyError>) -> bool,
) {
    let Some((slot, hotkey)) = slots
        .iter()
        .find(|(_, (owner, _))| *owner == action)
        .map(|(slot, (_, hotkey))| (*slot, *hotkey))
    else {
        complete(Ok(()));
        return;
    };
    unregister_slot(
        slots,
        slot,
        hotkey,
        |slot| {
            // SAFETY: slot 由本线程注册，窗口句柄有效
            unsafe { UnregisterHotKey(Some(window), slot).is_ok() }
        },
        |slot, hotkey| {
            // SAFETY: 超时后回滚重新注册原组合，窗口句柄与槽位有效
            unsafe {
                RegisterHotKey(
                    Some(window),
                    slot,
                    modifiers(hotkey),
                    hotkey.key.virtual_key(),
                )
            }
            .is_ok()
        },
        complete,
    );
}

fn unregister_slot(
    slots: &mut HashMap<i32, (u32, Hotkey)>,
    slot: i32,
    hotkey: Hotkey,
    unregister: impl FnOnce(i32) -> bool,
    register: impl FnOnce(i32, Hotkey) -> bool,
    complete: impl FnOnce(Result<(), HotkeyError>) -> bool,
) {
    if !unregister(slot) {
        complete(Err(HotkeyError::Failed));
        return;
    }
    if complete(Ok(())) || !register(slot, hotkey) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_registration_cannot_commit_after_timeout() {
        let request = Request::default();
        assert!(request.pending());
        assert_eq!(request.finish(), Err(HotkeyError::Failed));
        assert!(!request.pending());
        assert!(!request.complete(Ok(())));
        assert_eq!(request.finish(), Err(HotkeyError::Failed));
    }

    #[test]
    fn completed_registration_remains_visible_when_reply_is_missed() {
        for result in [Ok(()), Err(HotkeyError::Conflict)] {
            let request = Request::default();
            assert!(request.complete(result));
            assert_eq!(request.finish(), result);
        }
    }

    #[test]
    fn unregister_keeps_slot_on_failure_and_rolls_back_after_timeout() {
        let key = Hotkey::parse("F8").unwrap();
        let mut slots = HashMap::from([(1, (0, key))]);
        let mut completed = None;
        let mut registered = Vec::new();
        unregister_slot(
            &mut slots,
            1,
            key,
            |_| false,
            |slot, hotkey| {
                registered.push((slot, hotkey));
                true
            },
            |result| {
                completed = Some(result);
                true
            },
        );
        assert_eq!(completed, Some(Err(HotkeyError::Failed)));
        assert!(slots.contains_key(&1));
        assert!(registered.is_empty());

        let mut slots = HashMap::from([(1, (0, key))]);
        let mut completed = None;
        let mut registered = Vec::new();
        unregister_slot(
            &mut slots,
            1,
            key,
            |_| true,
            |slot, hotkey| {
                registered.push((slot, hotkey));
                true
            },
            |result| {
                completed = Some(result);
                false
            },
        );
        assert_eq!(completed, Some(Ok(())));
        assert_eq!(registered.as_slice(), &[(1, key)]);
        assert!(slots.contains_key(&1));

        let mut slots = HashMap::from([(1, (0, key))]);
        let mut completed = None;
        unregister_slot(
            &mut slots,
            1,
            key,
            |_| true,
            |_, _| false,
            |result| {
                completed = Some(result);
                false
            },
        );
        assert_eq!(completed, Some(Ok(())));
        assert!(slots.is_empty());

        let mut slots = HashMap::from([(1, (0, key))]);
        let mut completed = None;
        unregister_slot(
            &mut slots,
            1,
            key,
            |_| true,
            |_, _| true,
            |result| {
                completed = Some(result);
                true
            },
        );
        assert_eq!(completed, Some(Ok(())));
        assert!(slots.is_empty());
    }

    #[test]
    fn abandoned_startup_releases_the_message_thread() {
        let (_sender, receiver) = mpsc::channel();
        let (ready, response) = mpsc::sync_channel(0);
        drop(response);
        let (done, finished) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || {
            run_loop(receiver, ready, |_| {});
            let _ = done.send(());
        });
        let result = finished.recv_timeout(REPLY_TIMEOUT);
        if result.is_ok() {
            let _ = thread.join();
        }
        assert!(result.is_ok());
    }

    #[test]
    fn shutdown_does_not_join_an_unresponsive_worker() {
        let (release, wait) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let _ = wait.recv();
        });
        let (sender, _receiver) = mpsc::channel();
        let hotkeys = Hotkeys {
            window: isize::MAX,
            sender,
            thread: Mutex::new(Some(worker)),
        };
        let (done, finished) = mpsc::sync_channel(1);
        let shutdown = thread::spawn(move || {
            hotkeys.shutdown();
            let _ = done.send(());
        });
        let result = finished.recv_timeout(REPLY_TIMEOUT + Duration::from_secs(1));
        let _ = release.send(());
        let _ = shutdown.join();
        assert!(result.is_ok());
    }
}
