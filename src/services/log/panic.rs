use super::{Logger, append_line, format_line};
use crate::services::config::LogLevel;
use crate::services::locale::{Locale, default_text};
use std::cell::RefCell;
use std::io;
use std::panic::PanicHookInfo;
use std::sync::{OnceLock, TryLockError};

static PANIC_LOGGER: OnceLock<Logger> = OnceLock::new();

#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) struct DiagnosticText {
    application_failed: String,
    application_panicked: String,
    unknown_location: String,
    unnamed_thread: String,
    payload_text_hidden: String,
    payload_opaque_hidden: String,
    panic_writer_busy: String,
    panic_write_failed: String,
}

impl DiagnosticText {
    fn translated(mut tr: impl FnMut(&str) -> String) -> Self {
        Self {
            application_failed: tr("log.application_failed"),
            application_panicked: tr("log.application_panicked"),
            unknown_location: tr("log.unknown_location"),
            unnamed_thread: tr("log.unnamed_thread"),
            payload_text_hidden: tr("log.payload_text_hidden"),
            payload_opaque_hidden: tr("log.payload_opaque_hidden"),
            panic_writer_busy: tr("log.panic_writer_busy"),
            panic_write_failed: tr("log.panic_write_failed"),
        }
    }

    pub(super) fn startup() -> Self {
        Self::translated(|key| default_text(key).to_owned())
    }

    fn keys() -> Self {
        Self::translated(str::to_owned)
    }
}

thread_local! {
    static PANIC_TASK: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// 尽早安装一次，覆盖主线程、独立线程和被任务运行时捕获的 panic
pub(crate) fn install_panic_hook(logger: &Logger) {
    if PANIC_LOGGER.set(logger.clone()).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(logger) = PANIC_LOGGER.get() {
            let _ = logger.write_panic(info);
        }
        previous(info);
    }));
}

/// 最外层错误只补固定诊断事件，错误正文仍通过原有启动提示呈现
pub(crate) fn log_application_failure() {
    if let Some(logger) = PANIC_LOGGER.get() {
        let text = logger.diagnostic_text();
        let _ = logger.write(
            LogLevel::Error,
            "application.failed",
            &[
                ("description", &text.application_failed),
                ("version", env!("CARGO_PKG_VERSION")),
            ],
        );
    }
}

/// 工作线程复用时恢复上一次上下文，避免后续任务关联到旧任务
pub(crate) fn with_panic_task<T>(id: &str, work: impl FnOnce() -> T) -> T {
    struct Reset(Option<String>);
    impl Drop for Reset {
        fn drop(&mut self) {
            let _ = PANIC_TASK.try_with(|task| {
                *task.borrow_mut() = self.0.take();
            });
        }
    }
    let _reset = Reset(PANIC_TASK.with(|task| task.replace(Some(id.to_owned()))));
    work()
}

impl Logger {
    /// 在界面线程提取当前词典，后台诊断只读取自身快照
    pub fn set_locale(&self, locale: &Locale) {
        let text = DiagnosticText::translated(|key| locale.tr(key));
        *self
            .0
            .diagnostics
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = text;
    }

    fn diagnostic_text(&self) -> DiagnosticText {
        match self.0.diagnostics.try_lock() {
            Ok(text) => text.clone(),
            Err(TryLockError::Poisoned(error)) => error.into_inner().clone(),
            // panic 发生在同步词典期间时只写机器键，避免等待当前线程持有的锁
            Err(TryLockError::WouldBlock) => DiagnosticText::keys(),
        }
    }

    fn write_panic(&self, info: &PanicHookInfo<'_>) -> io::Result<()> {
        let text = self.diagnostic_text();
        let thread = std::thread::current();
        let thread_id = format!("{:?}", thread.id());
        let (file, line, column) = info.location().map_or_else(
            || (text.unknown_location.as_str(), String::new(), String::new()),
            |location| {
                (
                    location.file(),
                    location.line().to_string(),
                    location.column().to_string(),
                )
            },
        );
        let (payload_type, payload_class) = if info.payload().is::<&str>() {
            ("&str", text.payload_text_hidden.as_str())
        } else if info.payload().is::<String>() {
            ("String", text.payload_text_hidden.as_str())
        } else {
            ("other", text.payload_opaque_hidden.as_str())
        };
        let task = PANIC_TASK
            .try_with(|task| task.try_borrow().ok().and_then(|task| task.clone()))
            .ok()
            .flatten()
            .unwrap_or_default();
        let fields = [
            ("description", text.application_panicked.as_str()),
            ("file", file),
            ("line", line.as_str()),
            ("column", column.as_str()),
            ("thread", thread.name().unwrap_or(&text.unnamed_thread)),
            ("thread_id", thread_id.as_str()),
            ("version", env!("CARGO_PKG_VERSION")),
            ("channel", env!("CTS_CHANNEL")),
            ("payload_type", payload_type),
            ("payload_class", payload_class),
            ("task", task.as_str()),
        ];
        let line = format_line(LogLevel::Error, "application.panicked", &fields)?;
        let writer = match self.0.writer.try_lock() {
            Ok(writer) => Some(writer),
            Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let fallback_reason = if let Some(_writer) = writer {
            let path = self
                .0
                .paths
                .logs
                .join(concat!(env!("CARGO_PKG_NAME"), ".log"));
            if append_line(&self.0.paths, &path, &line, true).is_ok() {
                return Ok(());
            }
            text.panic_write_failed.as_str()
        } else {
            text.panic_writer_busy.as_str()
        };

        // 回退锁只用于 panic，与常规日志锁独立，串行保护独立文件的轮转
        let _writer = self
            .0
            .crash_writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let path = self
            .0
            .paths
            .logs
            .join(concat!(env!("CARGO_PKG_NAME"), ".crash.log"));
        let mut fallback_fields = fields.to_vec();
        fallback_fields.push(("fallback_reason", fallback_reason));
        let line = format_line(LogLevel::Error, "application.panicked", &fallback_fields)?;
        append_line(&self.0.paths, &path, &line, true)
    }
}

#[cfg(test)]
mod tests;
