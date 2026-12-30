use super::{config::LogLevel, path_service::Paths};
use chrono::Local;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
};

mod panic;
pub(crate) use panic::{install_panic_hook, log_application_failure, with_panic_task};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_LOG_BYTES_USIZE: usize = 2 * 1024 * 1024;
const HISTORY_FILES: usize = 4;
const TRUNCATED_SUFFIX: &str = " [truncated]\n";

struct Shared {
    paths: Paths,
    threshold: AtomicU8,
    writer: Mutex<()>,
    crash_writer: Mutex<()>,
    diagnostics: Mutex<panic::DiagnosticText>,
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
            crash_writer: Mutex::new(()),
            diagnostics: Mutex::new(panic::DiagnosticText::startup()),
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
        let line = format_line(level, event, fields)?;
        append_line(&self.0.paths, &path, &line, false)
    }
}

fn format_line(
    level: LogLevel,
    event: &'static str,
    fields: &[(&'static str, &str)],
) -> io::Result<String> {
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
    Ok(limit_line(line))
}

fn append_line(paths: &Paths, path: &Path, line: &str, durable: bool) -> io::Result<()> {
    debug_assert!(line.len() <= MAX_LOG_BYTES_USIZE);
    paths.check_file(path)?;
    let current_size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    if should_rotate(current_size, line.len()) {
        rotate(paths, path)?;
    }
    let mut file = OpenOptions::new().append(true).create(true).open(path)?;
    file.write_all(line.as_bytes())?;
    if durable {
        file.sync_data()?;
    }
    Ok(())
}

fn should_rotate(current_size: u64, next_line_size: usize) -> bool {
    current_size > 0
        && (current_size >= MAX_LOG_BYTES
            || current_size.saturating_add(next_line_size as u64) > MAX_LOG_BYTES)
}

fn rotate(paths: &Paths, path: &Path) -> io::Result<()> {
    for index in 1..=HISTORY_FILES {
        paths.check_file(&history_path(path, index))?;
    }

    let oldest = history_path(path, HISTORY_FILES);
    match fs::remove_file(&oldest) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for index in (2..=HISTORY_FILES).rev() {
        let from = history_path(path, index - 1);
        let to = history_path(path, index);
        match fs::rename(&from, &to) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }

    let size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if size == 0 {
        return Ok(());
    }

    let first_history = history_path(path, 1);
    if size <= MAX_LOG_BYTES {
        fs::rename(path, first_history)?;
    } else {
        // 旧版本可能已经留下超过单文件上限的日志，只保留末尾可读内容再清空当前文件
        fs::write(&first_history, read_tail(path)?)?;
        OpenOptions::new().write(true).truncate(true).open(path)?;
    }
    Ok(())
}

fn history_path(path: &Path, index: usize) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn read_tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(MAX_LOG_BYTES)))?;
    let mut tail = Vec::new();
    file.take(MAX_LOG_BYTES).read_to_end(&mut tail)?;

    // 丢弃从行中间截入的首行片段，避免把半个 UTF-8 字符或残缺字段留给后续轮转
    let start = tail
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1);
    let candidate = if start < tail.len() {
        &tail[start..]
    } else {
        &tail
    };
    let mut normalized = String::from_utf8_lossy(candidate).into_owned().into_bytes();
    truncate_utf8(&mut normalized, MAX_LOG_BYTES_USIZE);
    Ok(normalized)
}

fn limit_line(mut line: String) -> String {
    if line.len() <= MAX_LOG_BYTES_USIZE {
        return line;
    }
    let mut end = MAX_LOG_BYTES_USIZE - TRUNCATED_SUFFIX.len();
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line.truncate(end);
    line.push_str(TRUNCATED_SUFFIX);
    line
}

fn truncate_utf8(bytes: &mut Vec<u8>, limit: usize) {
    if bytes.len() <= limit {
        return;
    }
    let mut end = limit;
    while end > 0 && std::str::from_utf8(&bytes[..end]).is_err() {
        end -= 1;
    }
    bytes.truncate(end);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;
    use std::{fs, thread};

    fn log_path(paths: &Paths) -> PathBuf {
        paths.logs.join("CasureaTools.log")
    }

    fn contents(paths: &Paths) -> String {
        fs::read_to_string(log_path(paths)).unwrap()
    }

    fn fill_log(path: &Path, generation: usize) {
        let marker = format!("generation={generation}\n");
        let target = MAX_LOG_BYTES_USIZE - 8;
        fs::write(
            path,
            format!("{marker}{}", "x".repeat(target - marker.len())),
        )
        .unwrap();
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

    #[test]
    fn rotation_keeps_five_bounded_files_and_discards_the_oldest() {
        let (_dir, paths) = fixture();
        let logger = Logger::new(paths.clone(), LogLevel::Info);
        let path = log_path(&paths);

        for generation in 0..6 {
            fill_log(&path, generation);
            logger.write(LogLevel::Info, "test.rotate", &[]).unwrap();
        }

        assert!(contents(&paths).contains("[Info] test.rotate"));
        assert!(
            fs::read_to_string(history_path(&path, 4))
                .unwrap()
                .starts_with("generation=2\n")
        );
        assert!(!history_path(&path, 5).exists());
        let mut total = 0;
        for path in std::iter::once(log_path(&paths))
            .chain((1..=HISTORY_FILES).map(|index| history_path(&log_path(&paths), index)))
        {
            let metadata = fs::metadata(path).unwrap();
            assert!(metadata.len() <= MAX_LOG_BYTES);
            total += metadata.len();
        }
        assert!(total <= MAX_LOG_BYTES * (HISTORY_FILES as u64 + 1));
        assert!(total <= 10 * 1024 * 1024);
    }

    #[test]
    fn oversized_legacy_log_is_trimmed_before_the_next_line() {
        let (_dir, paths) = fixture();
        let logger = Logger::new(paths.clone(), LogLevel::Info);
        let path = log_path(&paths);
        let mut legacy = "legacy\n".repeat(MAX_LOG_BYTES_USIZE / 7 + 200);
        legacy.push_str("legacy-latest\n");
        fs::write(&path, legacy).unwrap();

        logger
            .write(LogLevel::Info, "test.after_legacy", &[])
            .unwrap();

        let current = contents(&paths);
        assert_eq!(current.lines().count(), 1);
        assert!(current.contains("[Info] test.after_legacy"));
        let history = fs::read(history_path(&path, 1)).unwrap();
        assert!(history.len() <= MAX_LOG_BYTES_USIZE);
        assert!(std::str::from_utf8(&history).is_ok());
        assert!(history.ends_with(b"legacy-latest\n"));
        assert!(!history_path(&path, 2).exists());
    }

    #[test]
    fn oversized_lines_are_truncated_on_a_utf8_boundary() {
        let line = format!("header 中{}\n", "中".repeat(MAX_LOG_BYTES_USIZE / 3));
        let limited = limit_line(line);
        assert!(limited.len() <= MAX_LOG_BYTES_USIZE);
        assert!(limited.ends_with(TRUNCATED_SUFFIX));
        assert!(std::str::from_utf8(limited.as_bytes()).is_ok());
    }
}
