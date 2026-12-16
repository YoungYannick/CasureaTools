use super::{config::LogLevel, path_service::Paths};
use chrono::Local;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
};

struct Shared {
    paths: Paths,
    threshold: AtomicU8,
    writer: Mutex<()>,
}

/// 所有克隆共用实时日志级别和写锁，后台任务也遵循设置页的当前选择
#[derive(Clone)]
pub struct Logger(Arc<Shared>);

impl Logger {
    pub fn new(paths: Paths, threshold: LogLevel) -> Self {
        Self(Arc::new(Shared {
            paths,
            threshold: AtomicU8::new(threshold as u8),
            writer: Mutex::new(()),
        }))
    }

    pub fn set_level(&self, threshold: LogLevel) {
        self.0.threshold.store(threshold as u8, Ordering::Release);
    }

    pub fn enabled(&self, level: LogLevel) -> bool {
        level as u8 <= self.0.threshold.load(Ordering::Acquire)
    }

    /// 事件和字段名由程序固定提供；值仅传诊断标识、计数和耗时，禁止输入正文及错误正文
    pub fn write(
        &self,
        level: LogLevel,
        event: &'static str,
        fields: &[(&'static str, &str)],
    ) -> io::Result<()> {
        if !self.enabled(level) {
            return Ok(());
        }
        let _writer = self.0.writer.lock().unwrap_or_else(|e| e.into_inner());
        if !self.enabled(level) {
            return Ok(());
        }
        let path = self
            .0
            .paths
            .logs
            .join(concat!(env!("CARGO_PKG_NAME"), ".log"));
        self.0.paths.check_file(&path)?;
        let mut line = format!(
            "{} [{level:?}] {event}",
            Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z")
        );
        for (name, value) in fields {
            // JSON 转义阻止换行伪造日志；限制字段长度，避免意外的大正文淹没诊断
            let value: String = value.chars().take(256).collect();
            let value = serde_json::to_string(&value).map_err(io::Error::other)?;
            line.push(' ');
            line.push_str(name);
            line.push('=');
            line.push_str(&value);
        }
        line.push('\n');
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?
            .write_all(line.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;
    use std::{fs, thread};

    fn contents(paths: &Paths) -> String {
        fs::read_to_string(paths.logs.join("CasureaTools.log")).unwrap()
    }

    #[test]
    fn thresholds_filter_all_levels_and_changes_reach_existing_clones() {
        let (_dir, paths) = fixture();
        let logger = Logger::new(paths.clone(), LogLevel::Error);
        let worker = logger.clone();
        for threshold in [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
        ] {
            logger.set_level(threshold);
            for level in [
                LogLevel::Error,
                LogLevel::Warn,
                LogLevel::Info,
                LogLevel::Debug,
            ] {
                assert_eq!(worker.enabled(level), level <= threshold);
                worker.write(level, "test.event", &[]).unwrap();
            }
        }
        let text = contents(&paths);
        assert_eq!(text.lines().count(), 10);
        assert_eq!(text.matches("[Error]").count(), 4);
        assert_eq!(text.matches("[Warn]").count(), 3);
        assert_eq!(text.matches("[Info]").count(), 2);
        assert_eq!(text.matches("[Debug]").count(), 1);
        for line in text.lines() {
            let timestamp = line.split(' ').next().unwrap();
            assert!(chrono::DateTime::parse_from_rfc3339(timestamp).is_ok());
        }
        logger.set_level(LogLevel::Error);
        fs::remove_file(paths.logs.join("CasureaTools.log")).unwrap();
        fs::remove_dir(&paths.logs).unwrap();
        // 被过滤的事件不能触碰磁盘，即使日志目录失效也不返回文件错误
        worker.write(LogLevel::Debug, "test.filtered", &[]).unwrap();
    }

    #[test]
    fn concurrent_lines_remain_complete_and_field_values_cannot_inject_events() {
        let (_dir, paths) = fixture();
        let logger = Logger::new(paths.clone(), LogLevel::Debug);
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let logger = logger.clone();
                thread::spawn(move || {
                    for n in 0..20 {
                        logger
                            .write(
                                LogLevel::Info,
                                "test.concurrent",
                                &[
                                    ("count", &n.to_string()),
                                    ("reason", "line\n[Error] forged\r\t\""),
                                ],
                            )
                            .unwrap();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let text = contents(&paths);
        assert_eq!(text.lines().count(), 160);
        for line in text.lines() {
            assert!(line.contains("[Info] test.concurrent count=\""));
            assert!(line.ends_with("reason=\"line\\n[Error] forged\\r\\t\\\"\""));
        }
    }
}
