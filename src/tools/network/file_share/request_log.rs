use crate::services::path_service::Paths;
use chrono::{Duration, Local, NaiveDate};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

pub const MEMORY_LIMIT: usize = 1000;
const RETENTION_DAYS: i64 = 7;
const REQUEST_ID_MAX: usize = 96;
const TARGET_MAX: usize = 4096;
const HEADER_NAME_MAX: usize = 64;
const HEADER_VALUE_MAX: usize = 1024;
const HEADER_COUNT_MAX: usize = 24;
const PATH_MAX: usize = 2048;
const SHORT_MAX: usize = 256;
const USER_AGENT_MAX: usize = 512;
const ALLOWED_HEADERS: &[&str] = &[
    "accept",
    "accept-encoding",
    "accept-language",
    "cache-control",
    "connection",
    "content-length",
    "content-type",
    "host",
    "if-modified-since",
    "if-none-match",
    "if-range",
    "origin",
    "range",
    "referer",
    "user-agent",
    "x-casurea-upload",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestLogHeader {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestOutcome {
    Completed,
    Aborted,
    TimedOut,
    Failed,
}

impl RequestOutcome {
    pub fn key(self) -> &'static str {
        match self {
            Self::Completed => "share.log_outcome_completed",
            Self::Aborted => "share.log_outcome_aborted",
            Self::TimedOut => "share.log_outcome_timeout",
            Self::Failed => "share.log_outcome_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestLogEntry {
    #[serde(default)]
    pub request_id: String,
    pub started_at: String,
    pub method: String,
    pub protocol: String,
    pub target: String,
    pub status: u16,
    pub outcome: RequestOutcome,
    pub duration_ms: u64,
    pub source_ip: String,
    pub user_agent: String,
    pub host: String,
    pub referer: String,
    pub accept_language: String,
    pub range: String,
    pub request_content_type: String,
    pub request_content_length: Option<u64>,
    pub response_content_type: String,
    pub response_content_length: u64,
    pub share_id: String,
    pub share_path: String,
    pub error: String,
    #[serde(default)]
    pub headers: Vec<RequestLogHeader>,
}

#[derive(Default)]
struct Memory {
    entries: VecDeque<RequestLogEntry>,
    next_id: u64,
}

struct DiskState {
    pruned_for: Option<NaiveDate>,
}

struct DiskLog {
    paths: Paths,
    directory: PathBuf,
    state: Mutex<DiskState>,
}

impl DiskLog {
    fn write(&self, entry: &RequestLogEntry) -> io::Result<()> {
        let mut state = lock_unpoisoned(&self.state);
        let date = Local::now().date_naive();
        if state.pruned_for != Some(date) {
            prune_logs(&self.directory, date)?;
            state.pruned_for = Some(date);
        }
        let path = self.directory.join(log_file_name(date));
        self.paths.check_file(&path)?;
        let mut file = OpenOptions::new().append(true).create(true).open(path)?;
        let mut line = serde_json::to_vec(entry).map_err(io::Error::other)?;
        line.push(b'\n');
        file.write_all(&line)
    }
}

#[derive(Clone)]
pub struct RequestLog {
    memory: Arc<Mutex<Memory>>,
    disk: Option<Arc<DiskLog>>,
}

impl Default for RequestLog {
    fn default() -> Self {
        Self {
            memory: Arc::new(Mutex::new(Memory::default())),
            disk: None,
        }
    }
}

impl RequestLog {
    pub fn new(paths: Paths) -> Self {
        let disk = DiskLog {
            directory: paths.file_share_logs.clone(),
            paths,
            state: Mutex::new(DiskState { pruned_for: None }),
        };
        Self {
            memory: Arc::new(Mutex::new(Memory::default())),
            disk: Some(Arc::new(disk)),
        }
    }

    pub fn record(&self, mut entry: RequestLogEntry) -> io::Result<()> {
        let mut memory = lock_unpoisoned(&self.memory);
        memory.next_id = memory.next_id.wrapping_add(1).max(1);
        if entry.request_id.is_empty() {
            entry.request_id = format!(
                "req-{:x}-{:04x}",
                Local::now().timestamp_millis(),
                memory.next_id & 0xffff
            );
        }
        sanitize(&mut entry);
        if entry.share_id.is_empty()
            && let Some((share_id, share_path)) = matched_resource(&entry.target)
        {
            entry.share_id = share_id;
            entry.share_path = share_path;
        }
        memory.entries.push_back(entry.clone());
        while memory.entries.len() > MEMORY_LIMIT {
            memory.entries.pop_front();
        }
        drop(memory);
        match &self.disk {
            Some(disk) => disk.write(&entry),
            None => Ok(()),
        }
    }

    pub fn snapshot(&self, limit: usize) -> Vec<RequestLogEntry> {
        let memory = lock_unpoisoned(&self.memory);
        let limit = limit.min(MEMORY_LIMIT);
        memory.entries.iter().rev().take(limit).cloned().collect()
    }

    pub fn clear(&self) {
        lock_unpoisoned(&self.memory).entries = VecDeque::new();
    }
}

pub fn allowed_request_header(name: &str) -> bool {
    ALLOWED_HEADERS
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn sanitize(entry: &mut RequestLogEntry) {
    entry.request_id = bounded(&entry.request_id, REQUEST_ID_MAX);
    entry.method = bounded(&entry.method, 32);
    entry.protocol = bounded(&entry.protocol, 32);
    entry.target = bounded(&entry.target, TARGET_MAX);
    entry.source_ip = bounded(&entry.source_ip, 128);
    entry.user_agent = bounded(&entry.user_agent, USER_AGENT_MAX);
    entry.host = bounded(&entry.host, SHORT_MAX);
    entry.referer = bounded(&entry.referer, HEADER_VALUE_MAX);
    entry.accept_language = bounded(&entry.accept_language, SHORT_MAX);
    entry.range = bounded(&entry.range, SHORT_MAX);
    entry.request_content_type = bounded(&entry.request_content_type, SHORT_MAX);
    entry.response_content_type = bounded(&entry.response_content_type, SHORT_MAX);
    entry.share_id = bounded(&entry.share_id, 128);
    entry.share_path = bounded(&entry.share_path, PATH_MAX);
    entry.error = bounded(&entry.error, SHORT_MAX);
    entry
        .headers
        .retain(|header| allowed_request_header(&header.name));
    entry.headers.truncate(HEADER_COUNT_MAX);
    for header in &mut entry.headers {
        header.name = bounded(&header.name, HEADER_NAME_MAX);
        header.value = bounded(&header.value, HEADER_VALUE_MAX);
    }
}

fn bounded(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn matched_resource(target: &str) -> Option<(String, String)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path == "/api/page" {
        let nested = query.split('&').find_map(|part| {
            part.strip_prefix("path=")
                .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
        })?;
        return matched_resource(&nested);
    }
    let suffix = path
        .strip_prefix("/view/")
        .or_else(|| path.strip_prefix("/s/"))
        .or_else(|| path.strip_prefix("/d/"))
        .or_else(|| path.strip_prefix("/api/upload/"))?;
    let decoded = percent_decode_str(suffix).decode_utf8_lossy();
    let mut parts = decoded.split('/');
    let share_id = parts.next()?.trim();
    if share_id.is_empty() {
        return None;
    }
    let mut relative = parts
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    if path.starts_with("/api/upload/")
        && let Some(name) = query.split('&').find_map(|part| {
            part.strip_prefix("name=")
                .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
        })
        && !name.is_empty()
    {
        if !relative.is_empty() {
            relative.push('/');
        }
        relative.push_str(&name);
    }
    Some((bounded(share_id, 128), bounded(&relative, PATH_MAX)))
}

fn log_file_name(date: NaiveDate) -> String {
    format!("{date}.jsonl")
}

fn prune_logs(directory: &Path, today: NaiveDate) -> io::Result<()> {
    let cutoff = today - Duration::days(RETENTION_DAYS - 1);
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(date) = name
            .strip_suffix(".jsonl")
            .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
        else {
            continue;
        };
        if date >= cutoff || name != log_file_name(date) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_file() && dunce::canonicalize(&path)? == path {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;

    fn entry(target: &str) -> RequestLogEntry {
        RequestLogEntry {
            request_id: String::new(),
            started_at: "2026-12-24T12:00:00.000+08:00".into(),
            method: "GET".into(),
            protocol: "HTTP/1.1".into(),
            target: target.into(),
            status: 200,
            outcome: RequestOutcome::Completed,
            duration_ms: 12,
            source_ip: "127.0.0.1".into(),
            user_agent: "fixture".into(),
            host: "127.0.0.1:8080".into(),
            referer: String::new(),
            accept_language: "zh-CN".into(),
            range: String::new(),
            request_content_type: String::new(),
            request_content_length: None,
            response_content_type: "text/html; charset=utf-8".into(),
            response_content_length: 128,
            share_id: String::new(),
            share_path: String::new(),
            error: String::new(),
            headers: vec![RequestLogHeader {
                name: "host".into(),
                value: "127.0.0.1:8080".into(),
            }],
        }
    }

    #[test]
    fn memory_is_bounded_newest_first_and_can_be_cleared_without_loading_history() {
        let (_dir, paths) = fixture();
        let history = paths
            .file_share_logs
            .join(log_file_name(Local::now().date_naive()));
        fs::write(&history, "{\"old\":true}\n").unwrap();
        let log = RequestLog::new(paths);
        assert!(log.snapshot(MEMORY_LIMIT).is_empty());
        for index in 0..=MEMORY_LIMIT {
            let mut value = entry(&format!("/view/docs/{index}"));
            value.started_at = format!("{index}");
            log.record(value).unwrap();
        }
        let values = log.snapshot(200);
        assert_eq!(values.len(), 200);
        assert_eq!(values[0].started_at, MEMORY_LIMIT.to_string());
        assert_eq!(log.snapshot(500).len(), 500);
        let values = log.snapshot(1000);
        assert_eq!(values.len(), 1000);
        assert_eq!(values[0].started_at, MEMORY_LIMIT.to_string());
        assert_eq!(values[999].started_at, "1");
        log.clear();
        assert!(log.snapshot(MEMORY_LIMIT).is_empty());
        assert_eq!(lock_unpoisoned(&log.memory).entries.capacity(), 0);
        assert!(history.is_file());
    }

    #[test]
    fn structured_jsonl_keeps_resource_and_sanitized_headers() {
        let (_dir, paths) = fixture();
        let log = RequestLog::new(paths.clone());
        let mut value = entry("/view/docs/%E8%B5%84%E6%96%99/%E6%8A%A5%E5%91%8A.pdf?q=one");
        value.headers.push(RequestLogHeader {
            name: "cookie".into(),
            value: "secret".into(),
        });
        log.record(value).unwrap();
        let rows = log.snapshot(200);
        assert_eq!(rows[0].share_id, "docs");
        assert_eq!(rows[0].share_path, "资料/报告.pdf");
        let file = fs::read_dir(&paths.file_share_logs)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.extension().and_then(|value| value.to_str()) == Some("jsonl"))
            .unwrap();
        let text = fs::read_to_string(file).unwrap();
        let saved: RequestLogEntry = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(saved.share_path, "资料/报告.pdf");
        assert!(!saved.headers.iter().any(|header| header.name == "cookie"));
    }

    #[test]
    fn rotation_keeps_today_and_previous_six_days_only() {
        let (_dir, paths) = fixture();
        fs::write(paths.file_share_logs.join("2026-12-1.jsonl"), b"other").unwrap();
        for day in 16..=24 {
            fs::write(
                paths
                    .file_share_logs
                    .join(format!("2026-12-{day:02}.jsonl")),
                b"{}\n",
            )
            .unwrap();
        }
        prune_logs(
            &paths.file_share_logs,
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        )
        .unwrap();
        let names = fs::read_dir(&paths.file_share_logs)
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect::<Vec<_>>();
        assert_eq!(names.len(), 8);
        assert!(names.contains(&"2026-12-1.jsonl".to_owned()));
        assert!(!names.contains(&"2026-12-17.jsonl".to_owned()));
        assert!(names.contains(&"2026-12-18.jsonl".to_owned()));
        assert!(names.contains(&"2026-12-24.jsonl".to_owned()));
    }
}
