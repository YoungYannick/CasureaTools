use crate::{AppWindow, tools::Issue};
use slint::{ComponentHandle, Weak};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{runtime::Handle, sync::Semaphore};

type Receiver = dyn Fn(&AppWindow, Vec<PathBuf>) + Send + Sync;

#[derive(Clone)]
pub struct Jobs {
    runtime: Handle,
    app: Weak<AppWindow>,
    queue: Arc<Semaphore>,
    active: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    files: Arc<Mutex<HashMap<&'static str, Arc<Receiver>>>>,
}

#[derive(Clone)]
pub struct Token {
    cancelled: Arc<AtomicBool>,
    app: Weak<AppWindow>,
}

impl Token {
    pub fn check(&self) -> Result<(), Issue> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(Issue::new("tool.cancelled"))
        } else {
            Ok(())
        }
    }

    pub fn update(&self, f: impl FnOnce(&AppWindow) + Send + 'static) {
        let token = self.clone();
        let _ = self.app.upgrade_in_event_loop(move |app| {
            if token.check().is_ok() {
                f(&app);
            }
        });
    }
}

impl Jobs {
    pub fn new(app: &AppWindow, runtime: Handle) -> Self {
        Self {
            runtime,
            app: app.as_weak(),
            queue: Arc::new(Semaphore::new(16)),
            active: Default::default(),
            files: Default::default(),
        }
    }

    pub fn busy(&self) -> bool {
        !self.active.lock().unwrap().is_empty()
    }

    pub fn cancel(&self, id: &str) {
        if let Some(token) = self.active.lock().unwrap().remove(id) {
            token.store(true, Ordering::Release);
        }
    }

    pub fn shutdown(&self) {
        self.queue.close();
        self.files.lock().unwrap().clear();
        for (_, token) in self.active.lock().unwrap().drain() {
            token.store(true, Ordering::Release);
        }
    }

    pub fn on_files(
        &self,
        id: &'static str,
        f: impl Fn(&AppWindow, Vec<PathBuf>) + Send + Sync + 'static,
    ) {
        self.files.lock().unwrap().insert(id, Arc::new(f));
    }

    pub fn dispatch(&self, app: &AppWindow, id: &str, paths: Vec<PathBuf>) -> bool {
        let receiver = self.files.lock().unwrap().get(id).cloned();
        if let Some(f) = receiver {
            f(app, paths);
            true
        } else {
            false
        }
    }

    pub fn run<T: Send + 'static>(
        &self,
        id: &str,
        work: impl FnOnce(Token) -> Result<T, Issue> + Send + 'static,
        done: impl FnOnce(&AppWindow, Result<T, Issue>) + Send + 'static,
    ) {
        self.run_with_timeout(id, Duration::from_secs(300), work, done);
    }

    pub fn run_with_timeout<T: Send + 'static>(
        &self,
        id: &str,
        timeout: Duration,
        work: impl FnOnce(Token) -> Result<T, Issue> + Send + 'static,
        done: impl FnOnce(&AppWindow, Result<T, Issue>) + Send + 'static,
    ) {
        self.cancel(id);
        let id = id.to_owned();
        let cancelled = Arc::new(AtomicBool::new(false));
        let token = Token {
            cancelled: cancelled.clone(),
            app: self.app.clone(),
        };
        self.active
            .lock()
            .unwrap()
            .insert(id.clone(), cancelled.clone());
        let active = self.active.clone();
        let app = self.app.clone();
        let permit = self.queue.clone().try_acquire_owned();
        self.runtime.spawn(async move {
            let result = if let Ok(permit) = permit {
                let task = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    token.check()?;
                    work(token)
                });
                match tokio::time::timeout(timeout, task).await {
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) => Err(Issue::new("tool.failed")),
                    Err(_) => Err(Issue::new("tool.timeout")),
                }
            } else {
                Err(Issue::new("tool.queue"))
            };
            // 只允许当前代任务交付结果，已取消的任务即使完成也不能覆盖后续输入
            let _ = app.upgrade_in_event_loop(move |app| {
                let mut running = active.lock().unwrap();
                if !running.get(&id).is_some_and(|v| Arc::ptr_eq(v, &cancelled)) {
                    return;
                }
                running.remove(&id);
                cancelled.store(true, Ordering::Release);
                drop(running);
                done(&app, result);
            });
        });
    }
}
