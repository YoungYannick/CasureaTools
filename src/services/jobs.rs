use super::{
    config::LogLevel,
    lock_unpoisoned,
    log::{Logger, with_panic_task},
};
use crate::{AppWindow, tools::Issue};
use slint::{ComponentHandle, Weak};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::Semaphore};

type Receiver = dyn Fn(&AppWindow, Vec<PathBuf>) + Send + Sync;

#[derive(Clone)]
struct Running {
    cancelled: Arc<AtomicBool>,
    started: Instant,
}

#[derive(Clone)]
pub struct Jobs {
    runtime: Handle,
    app: Weak<AppWindow>,
    queue: Arc<Semaphore>,
    active: Arc<Mutex<HashMap<String, Running>>>,
    files: Arc<Mutex<HashMap<&'static str, Arc<Receiver>>>>,
    logger: Option<Logger>,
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
            logger: None,
        }
    }

    pub fn with_logger(mut self, logger: Logger) -> Self {
        self.logger = Some(logger);
        self
    }

    pub fn spawn(&self, future: impl std::future::Future<Output = ()> + Send + 'static) {
        if !self.queue.is_closed() {
            self.runtime.spawn(future);
        }
    }

    pub fn log(&self, level: LogLevel, event: &'static str, fields: &[(&'static str, &str)]) {
        if let Some(logger) = &self.logger {
            let _ = logger.write(level, event, fields);
        }
    }

    pub fn busy(&self) -> bool {
        !lock_unpoisoned(&self.active).is_empty()
    }

    pub fn cancel(&self, id: &str) {
        self.stop(id, "cancelled");
    }

    fn stop(&self, id: &str, reason: &'static str) {
        let running = {
            let mut active = lock_unpoisoned(&self.active);
            let running = active.remove(id);
            if let Some(running) = &running {
                running.cancelled.store(true, Ordering::Release);
            }
            running
        };
        if let Some(running) = running {
            self.log_cancelled(id, &running, reason);
        }
    }

    fn log_cancelled(&self, id: &str, running: &Running, reason: &'static str) {
        let level = if reason == "superseded" {
            LogLevel::Debug
        } else {
            completion_level(id)
        };
        self.log(
            level,
            "task.cancelled",
            &[
                ("task", id),
                ("reason", reason),
                (
                    "elapsed_ms",
                    &running.started.elapsed().as_millis().to_string(),
                ),
            ],
        );
    }

    pub fn shutdown(&self) {
        self.queue.close();
        lock_unpoisoned(&self.files).clear();
        let running = {
            let mut active = lock_unpoisoned(&self.active);
            for task in active.values() {
                task.cancelled.store(true, Ordering::Release);
            }
            std::mem::take(&mut *active)
        };
        for (id, _) in running {
            self.log(
                LogLevel::Debug,
                "task.cancelled",
                &[("task", &id), ("reason", "shutdown")],
            );
        }
    }

    pub fn on_files(
        &self,
        id: &'static str,
        f: impl Fn(&AppWindow, Vec<PathBuf>) + Send + Sync + 'static,
    ) {
        let mut files = lock_unpoisoned(&self.files);
        if !self.queue.is_closed() {
            files.insert(id, Arc::new(f));
        }
    }

    pub fn dispatch(&self, app: &AppWindow, id: &str, paths: Vec<PathBuf>) -> bool {
        let receiver = if self.queue.is_closed() {
            None
        } else {
            lock_unpoisoned(&self.files).get(id).cloned()
        };
        self.log(
            LogLevel::Debug,
            "files.dispatched",
            &[
                ("tool", id),
                ("count", &paths.len().to_string()),
                (
                    "accepted",
                    if receiver.is_some() { "true" } else { "false" },
                ),
            ],
        );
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
        let id = id.to_owned();
        let started = Instant::now();
        let cancelled = Arc::new(AtomicBool::new(false));
        let token = Token {
            cancelled: cancelled.clone(),
            app: self.app.clone(),
        };
        let previous = {
            let mut active = lock_unpoisoned(&self.active);
            // 与关闭和同名替换使用同一把锁，避免关停后重新挂入或漏掉被替代任务
            if self.queue.is_closed() {
                return;
            }
            let previous = active.insert(
                id.clone(),
                Running {
                    cancelled: cancelled.clone(),
                    started,
                },
            );
            if let Some(previous) = &previous {
                previous.cancelled.store(true, Ordering::Release);
            }
            previous
        };
        if let Some(previous) = previous {
            self.log_cancelled(&id, &previous, "superseded");
        }
        let active = self.active.clone();
        let app = self.app.clone();
        let permit = self.queue.clone().try_acquire_owned();
        let logger = self.logger.clone();
        self.log(
            LogLevel::Debug,
            "task.started",
            &[
                ("task", &id),
                ("timeout_ms", &timeout.as_millis().to_string()),
            ],
        );
        self.runtime.spawn(async move {
            let (result, failure) = if let Ok(permit) = permit {
                let panic_task = id.clone();
                let task = tokio::task::spawn_blocking(move || {
                    with_panic_task(&panic_task, || {
                        let _permit = permit;
                        token.check()?;
                        work(token)
                    })
                });
                match tokio::time::timeout(timeout, task).await {
                    Ok(Ok(result)) => (result, None),
                    Ok(Err(_)) => (Err(Issue::new("tool.failed")), Some("task.panicked")),
                    Err(_) => (Err(Issue::new("tool.timeout")), Some("task.timed_out")),
                }
            } else {
                (Err(Issue::new("tool.queue")), Some("task.rejected"))
            };
            // 超时立即停止协作任务和进度回调，不能等待界面线程交付超时结果才取消
            let previously_cancelled = if failure == Some("task.timed_out") {
                cancelled.swap(true, Ordering::AcqRel)
            } else {
                cancelled.load(Ordering::Acquire)
            };
            // 基础设施失败在工作线程立即落盘，窗口退出后不依赖 UI 回调交付
            if failure.is_some()
                && let Some(logger) = &logger
            {
                log_result(
                    logger,
                    &id,
                    started.elapsed(),
                    &result,
                    failure,
                    previously_cancelled,
                );
            }
            // 只允许当前代任务交付结果，已取消的任务即使完成也不能覆盖后续输入
            let _ = app.upgrade_in_event_loop(move |app| {
                let mut running = lock_unpoisoned(&active);
                let current = running
                    .get(&id)
                    .is_some_and(|v| Arc::ptr_eq(&v.cancelled, &cancelled));
                if !current {
                    drop(running);
                    if failure.is_none()
                        && let Some(logger) = &logger
                    {
                        log_result(logger, &id, started.elapsed(), &result, failure, true);
                    }
                    return;
                }
                running.remove(&id);
                cancelled.store(true, Ordering::Release);
                drop(running);
                if failure.is_none()
                    && let Some(logger) = &logger
                {
                    log_result(logger, &id, started.elapsed(), &result, failure, false);
                }
                done(&app, result);
            });
        });
    }
}

// 自动刷新和跟随键入的计算只写 Debug，显式生成、检测、导入和导出完成写 Info
fn completion_level(id: &str) -> LogLevel {
    if matches!(
        id,
        "structured_data"
            | "html"
            | "url"
            | "base64_text"
            | "base64_image"
            | "gzip"
            | "radix"
            | "cron"
            | "connections"
            | "strings"
            | "strings.distribution"
            | "hash"
    ) || id.ends_with(".preview")
    {
        LogLevel::Debug
    } else {
        LogLevel::Info
    }
}

fn log_result<T>(
    logger: &Logger,
    id: &str,
    elapsed: Duration,
    result: &Result<T, Issue>,
    failure: Option<&'static str>,
    cancelled: bool,
) {
    let (level, event, reason) = if failure == Some("task.panicked") {
        (LogLevel::Error, "task.panicked", "tool.failed")
    } else if cancelled {
        (LogLevel::Debug, "task.discarded", "tool.cancelled")
    } else if let Some(event) = failure {
        (
            if event == "task.rejected" {
                LogLevel::Warn
            } else {
                LogLevel::Error
            },
            event,
            result.as_ref().err().map(Issue::key).unwrap_or(""),
        )
    } else {
        match result {
            Ok(_) => (completion_level(id), "task.completed", ""),
            Err(issue) if issue.key() == "tool.cancelled" => {
                (completion_level(id), "task.cancelled", issue.key())
            }
            Err(issue) => (
                if completion_level(id) != LogLevel::Debug
                    || matches!(
                        issue.key(),
                        "tool.read"
                            | "tool.write"
                            | "picture.corrupt"
                            | "picture.unsupported"
                            | "picture.dimensions"
                            | "picture.large"
                    )
                {
                    LogLevel::Warn
                } else {
                    LogLevel::Debug
                },
                "task.failed",
                issue.key(),
            ),
        }
    };
    let _ = logger.write(
        level,
        event,
        &[
            ("task", id),
            ("elapsed_ms", &elapsed.as_millis().to_string()),
            ("reason", reason),
        ],
    );
}

#[cfg(test)]
pub(crate) fn verify_logging_lifecycle(app: &AppWindow, runtime: &Handle) {
    use crate::services::path_service::fixture;
    use std::{fs, thread};

    fn settle(jobs: &Jobs) {
        let start = Instant::now();
        while jobs.busy() {
            assert!(start.elapsed() < Duration::from_secs(3), "日志任务回归超时");
            thread::sleep(Duration::from_millis(2));
            slint::quit_event_loop().unwrap();
            slint::run_event_loop_until_quit().unwrap();
        }
    }

    let (_dir, paths) = fixture();
    let logger = Logger::new(paths.clone(), LogLevel::Debug);
    let jobs = Jobs::new(app, runtime.clone()).with_logger(logger.clone());
    let completed = Arc::new(Mutex::new(Vec::new()));
    let done = |id: &'static str| {
        let completed = completed.clone();
        move |_: &AppWindow, result: Result<(), Issue>| {
            lock_unpoisoned(&completed).push((id, result.err().map(|e| e.key())));
        }
    };
    jobs.run("logging.success", |_| Ok(()), done("success"));
    settle(&jobs);
    jobs.run(
        "logging.failure",
        |_| Err(Issue::new("tool.read").with("path", "private-input-must-stay-secret")),
        done("failure"),
    );
    settle(&jobs);
    jobs.run(
        "logging.panic",
        |_| panic!("panic-payload-must-stay-secret"),
        done("panic"),
    );
    settle(&jobs);
    let timeout_update_applied = Arc::new(AtomicBool::new(false));
    let update_applied = timeout_update_applied.clone();
    jobs.run_with_timeout(
        "logging.timeout",
        Duration::from_millis(5),
        move |token| {
            token.update(move |_| update_applied.store(true, Ordering::Release));
            loop {
                token.check()?;
                thread::sleep(Duration::from_millis(1));
            }
        },
        done("timeout"),
    );
    let timeout_cancelled = lock_unpoisoned(&jobs.active)["logging.timeout"]
        .cancelled
        .clone();
    let wait = Instant::now();
    while !timeout_cancelled.load(Ordering::Acquire) {
        assert!(
            wait.elapsed() < Duration::from_secs(3),
            "未运行界面回调时超时任务也必须收到取消"
        );
        thread::sleep(Duration::from_millis(2));
    }
    assert!(jobs.busy(), "超时结果应仍等待界面线程交付");
    settle(&jobs);
    assert!(!timeout_update_applied.load(Ordering::Acquire));
    let mut rejected = jobs.clone();
    rejected.queue = Arc::new(Semaphore::new(0));
    rejected.run("logging.queue", |_| Ok(()), done("queue"));
    settle(&rejected);
    jobs.run("gzip", |_| Ok(()), done("automatic"));
    settle(&jobs);
    jobs.run(
        "logging.cancel",
        |token| loop {
            token.check()?;
            thread::sleep(Duration::from_millis(1));
        },
        |_, _: Result<(), Issue>| panic!("已取消任务不得交付结果"),
    );
    jobs.cancel("logging.cancel");
    jobs.run(
        "logging.superseded",
        |token| loop {
            token.check()?;
            thread::sleep(Duration::from_millis(1));
        },
        |_, _: Result<(), Issue>| panic!("被替代任务不得交付结果"),
    );
    jobs.run("logging.superseded", |_| Ok(()), done("replacement"));
    settle(&jobs);
    jobs.on_files("logging.files", |_, paths| assert_eq!(paths.len(), 1));
    assert!(jobs.dispatch(
        app,
        "logging.files",
        vec![PathBuf::from("private-path-must-stay-secret")]
    ));
    assert!(!jobs.dispatch(app, "logging.missing", vec![]));
    jobs.run(
        "logging.shutdown",
        |token| loop {
            token.check()?;
            thread::sleep(Duration::from_millis(1));
        },
        |_, _: Result<(), Issue>| panic!("关闭任务不得交付结果"),
    );
    jobs.shutdown();
    let future_state = Arc::new(());
    let retained = future_state.clone();
    jobs.spawn(async move {
        std::future::pending::<()>().await;
        drop(retained);
    });
    assert_eq!(Arc::strong_count(&future_state), 1);
    jobs.run(
        "logging.after_shutdown",
        |_| panic!("关闭后不得启动新任务"),
        |_, _: Result<(), Issue>| panic!("关闭后不得交付新任务结果"),
    );
    assert!(!jobs.busy());
    jobs.on_files("logging.after_shutdown", |_, _| {
        panic!("关闭后不得重新挂接文件回调")
    });
    assert!(!jobs.dispatch(app, "logging.after_shutdown", vec![]));
    let path = paths.logs.join("CasureaTools.log");
    let wait = Instant::now();
    let text = loop {
        let text = fs::read_to_string(&path).unwrap();
        if text.matches("task.discarded").count() >= 3 {
            break text;
        }
        assert!(
            wait.elapsed() < Duration::from_secs(3),
            "取消任务没有写入丢弃事件"
        );
        thread::sleep(Duration::from_millis(2));
        slint::quit_event_loop().unwrap();
        slint::run_event_loop_until_quit().unwrap();
    };
    let completed = lock_unpoisoned(&completed);
    assert_eq!(completed.len(), 7);
    assert!(completed.contains(&("success", None)));
    assert!(completed.contains(&("failure", Some("tool.read"))));
    assert!(completed.contains(&("panic", Some("tool.failed"))));
    assert!(completed.contains(&("timeout", Some("tool.timeout"))));
    assert!(completed.contains(&("queue", Some("tool.queue"))));
    assert!(text.contains("[Info] task.completed task=\"logging.success\""));
    assert!(text.contains("[Warn] task.failed task=\"logging.failure\""));
    assert!(text.contains("[Error] task.panicked task=\"logging.panic\""));
    assert!(text.contains("[Error] task.timed_out task=\"logging.timeout\""));
    assert!(text.contains("[Warn] task.rejected task=\"logging.queue\""));
    assert!(text.contains("[Debug] task.completed task=\"gzip\""));
    assert!(text.contains("[Info] task.cancelled task=\"logging.cancel\""));
    assert!(
        text.contains(
            "[Debug] files.dispatched tool=\"logging.files\" count=\"1\" accepted=\"true\""
        )
    );
    assert!(text.contains("reason=\"superseded\""));
    assert!(text.contains("reason=\"shutdown\""));
    assert!(!text.contains("must-stay-secret"));
    // 后台已完成，排空被取消任务的回调，避免影响后续离屏交互
    slint::quit_event_loop().unwrap();
    slint::run_event_loop_until_quit().unwrap();
}
