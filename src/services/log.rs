use super::{config::LogLevel, path_service::Paths};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::time::SystemTime;

// 只允许固定事件描述，避免记录用户输入或包含敏感信息的错误正文
pub fn write(
    paths: &Paths,
    threshold: LogLevel,
    level: LogLevel,
    event: &'static str,
) -> io::Result<()> {
    if level > threshold {
        return Ok(());
    }
    let path = paths.logs.join(concat!(env!("CARGO_PKG_NAME"), ".log"));
    paths.check_file(&path)?;
    let mut log = OpenOptions::new().append(true).create(true).open(path)?;
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    writeln!(log, "{seconds} [{level:?}] {event}")
}
