use super::super::{
    Controller,
    request_log::{RequestLogEntry, RequestLogHeader, RequestOutcome, allowed_request_header},
};
use super::{
    HEADER_LIMIT, HEADER_TIMEOUT, KEEP_ALIVE_TIMEOUT, NO_PROGRESS_TIMEOUT, TARGET_LIMIT,
    handlers::route,
};
use crate::services::config::LogLevel;
use chrono::Local;
use std::{io, net::SocketAddr, time::Instant};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
    time::timeout,
};

pub(super) struct Request {
    pub(super) method: String,
    pub(super) target: String,
    headers: Vec<(String, String)>,
}

impl Request {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn allows_keep_alive(&self) -> bool {
        !self
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("connection"))
            .flat_map(|(_, value)| value.split(','))
            .any(|token| token.trim().eq_ignore_ascii_case("close"))
    }

    fn has_conflicting_content_length(&self) -> bool {
        let mut values = self
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map(|(_, value)| value.as_str());
        let Some(first) = values.next() else {
            return false;
        };
        values.any(|value| value != first)
    }
}

pub(super) struct Connection {
    pub(super) stream: TcpStream,
    pub(super) incoming: Vec<u8>,
    pub(super) keep_alive: bool,
    pub(super) head: bool,
    response: ResponseTrace,
}

#[derive(Default)]
struct ResponseTrace {
    status: u16,
    content_type: String,
    content_length: u64,
}

struct RequestAttempt {
    keep_alive: bool,
    error: Option<&'static str>,
    transport: Option<&'static str>,
}

enum ReadRequest {
    Request(Request),
    Malformed,
    Closed,
}

impl Connection {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            incoming: Vec::with_capacity(4096),
            keep_alive: false,
            head: false,
            response: ResponseTrace::default(),
        }
    }

    async fn read_request(&mut self, idle: bool) -> io::Result<ReadRequest> {
        loop {
            if let Some(position) = self
                .incoming
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
            {
                let end = position + 4;
                if end > HEADER_LIMIT {
                    return Ok(ReadRequest::Malformed);
                }
                let request = parse_request(&self.incoming[..end]);
                if request.is_some() {
                    self.incoming.drain(..end);
                }
                return Ok(request.map_or(ReadRequest::Malformed, ReadRequest::Request));
            }
            if self.incoming.len() >= HEADER_LIMIT {
                return Ok(ReadRequest::Malformed);
            }
            let mut chunk = [0u8; 4096];
            let wait = if idle && self.incoming.is_empty() {
                KEEP_ALIVE_TIMEOUT
            } else {
                HEADER_TIMEOUT
            };
            let length = timeout(wait, self.stream.read(&mut chunk))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "header timeout"))??;
            if length == 0 {
                return Ok(ReadRequest::Closed);
            }
            self.incoming.extend_from_slice(&chunk[..length]);
        }
    }
}

fn parse_request(bytes: &[u8]) -> Option<Request> {
    let mut headers = [httparse::EMPTY_HEADER; 96];
    let mut parsed = httparse::Request::new(&mut headers);
    if !matches!(parsed.parse(bytes), Ok(httparse::Status::Complete(_)))
        || parsed.method.is_none()
        || parsed.path.is_none()
        || parsed.version != Some(1)
    {
        return None;
    }
    let method = parsed.method.unwrap_or_default().to_owned();
    let target = parsed.path.unwrap_or_default().to_owned();
    let headers = parsed
        .headers
        .iter()
        .filter_map(|header| {
            std::str::from_utf8(header.value)
                .ok()
                .map(|value| (header.name.to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect::<Vec<_>>();
    (headers.len() == parsed.headers.len()).then_some(Request {
        method,
        target,
        headers,
    })
}

pub(super) async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    controller: Controller,
    mut stop: watch::Receiver<bool>,
) {
    let mut stream = Connection::new(stream);
    let _ = stream.stream.set_nodelay(true);
    let peer_ip = crate::services::cidr::normalize(peer.ip());
    let mut idle = false;
    loop {
        if *stop.borrow() {
            break;
        }
        stream.head = false;
        stream.response = ResponseTrace::default();
        let request = match stream.read_request(idle).await {
            Ok(ReadRequest::Request(request)) => request,
            Ok(ReadRequest::Malformed) => {
                stream.keep_alive = false;
                let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
                let entry = empty_request_entry(
                    peer_ip,
                    Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
                    "malformed_request",
                    &stream.response,
                );
                if controller.config().allows(peer_ip)
                    && controller.request_log.record(entry).is_err()
                {
                    controller.log(
                        LogLevel::Debug,
                        "share.request_log.failed",
                        &[("reason", "storage")],
                    );
                }
                break;
            }
            Ok(ReadRequest::Closed) | Err(_) => break,
        };
        idle = true;
        stream.head = request.method == "HEAD";
        stream.keep_alive = request.allows_keep_alive();
        let started_at = Local::now();
        let started = Instant::now();
        let attempt = async {
            if request.has_conflicting_content_length() {
                stream.keep_alive = false;
                return closed(
                    write_simple(&mut stream, 400, "Bad Request", b"Bad request").await,
                    "conflicting_content_length",
                );
            }
            let config = controller.config();
            if !config.allows(peer_ip) {
                controller.log(
                    LogLevel::Debug,
                    "share.request.denied",
                    &[("reason", "source_policy")],
                );
                stream.keep_alive = false;
                return closed(
                    write_headers(&mut stream, 403, "Forbidden", &[], 0).await,
                    "source_policy",
                );
            }
            if request.target.len() > TARGET_LIMIT || !request.target.starts_with('/') {
                stream.keep_alive = false;
                return closed(
                    write_simple(&mut stream, 400, "Bad Request", b"Bad request").await,
                    "invalid_target",
                );
            }
            let is_upload = request.method == "POST" && request.target.starts_with("/api/upload/");
            if request.method != "GET" && request.method != "HEAD" && !is_upload {
                stream.keep_alive = false;
                return closed(
                    write_simple(
                        &mut stream,
                        405,
                        "Method Not Allowed",
                        b"Method not allowed",
                    )
                    .await,
                    "method_not_allowed",
                );
            }
            if request.header("transfer-encoding").is_some() {
                stream.keep_alive = false;
                return closed(
                    write_simple(&mut stream, 400, "Bad Request", b"Bad request").await,
                    "transfer_encoding",
                );
            }
            if is_upload {
                stream.keep_alive = false;
                if request.header("content-length").is_none() {
                    return closed(
                        write_simple(&mut stream, 411, "Length Required", b"Length required").await,
                        "missing_content_length",
                    );
                }
            } else if request
                .header("content-length")
                .is_some_and(|value| value.trim() != "0")
            {
                stream.keep_alive = false;
                return closed(
                    write_simple(&mut stream, 400, "Bad Request", b"Bad request").await,
                    "unsupported_content_length",
                );
            }
            match route(
                &mut stream,
                &request,
                peer_ip,
                &controller,
                &config,
                &mut stop,
            )
            .await
            {
                Ok(()) => RequestAttempt {
                    keep_alive: stream.keep_alive,
                    error: None,
                    transport: None,
                },
                Err(error) => {
                    let reason = io_reason(&error);
                    RequestAttempt {
                        keep_alive: false,
                        error: Some(reason),
                        transport: Some(reason),
                    }
                }
            }
        }
        .await;
        let outcome = if attempt.transport.is_some_and(|reason| reason == "timeout") {
            RequestOutcome::TimedOut
        } else if attempt.transport.is_some() {
            if stream.response.status == 0 {
                RequestOutcome::Failed
            } else {
                RequestOutcome::Aborted
            }
        } else {
            RequestOutcome::Completed
        };
        if should_log_target(&request.target) {
            let entry = request_entry(
                &request,
                peer_ip,
                started_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
                started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                outcome,
                attempt.error.unwrap_or_default(),
                &stream.response,
            );
            if controller.request_log.record(entry).is_err() {
                controller.log(
                    LogLevel::Debug,
                    "share.request_log.failed",
                    &[("reason", "storage")],
                );
            }
        }
        if let Some(reason) = attempt.transport {
            controller.log(
                LogLevel::Debug,
                "share.request.failed",
                &[("reason", reason)],
            );
        }
        if !attempt.keep_alive {
            break;
        }
    }
}

fn closed(result: io::Result<()>, reason: &'static str) -> RequestAttempt {
    match result {
        Ok(()) => RequestAttempt {
            keep_alive: false,
            error: Some(reason),
            transport: None,
        },
        Err(error) => {
            let reason = io_reason(&error);
            RequestAttempt {
                keep_alive: false,
                error: Some(reason),
                transport: Some(reason),
            }
        }
    }
}

fn io_reason(error: &io::Error) -> &'static str {
    if error.kind() == io::ErrorKind::TimedOut {
        "timeout"
    } else if matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    ) {
        "connection_aborted"
    } else {
        "io"
    }
}

fn should_log_target(target: &str) -> bool {
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    path != "/api/heartbeat" && path != "/favicon.ico" && !path.starts_with("/assets/")
}

fn empty_request_entry(
    peer: std::net::IpAddr,
    started_at: String,
    error: &'static str,
    response: &ResponseTrace,
) -> RequestLogEntry {
    RequestLogEntry {
        request_id: String::new(),
        started_at,
        method: String::new(),
        protocol: "HTTP/1.1".into(),
        target: String::new(),
        status: response.status,
        outcome: RequestOutcome::Failed,
        duration_ms: 0,
        source_ip: peer.to_string(),
        user_agent: String::new(),
        host: String::new(),
        referer: String::new(),
        accept_language: String::new(),
        range: String::new(),
        request_content_type: String::new(),
        request_content_length: None,
        response_content_type: response.content_type.clone(),
        response_content_length: response.content_length,
        share_id: String::new(),
        share_path: String::new(),
        error: error.into(),
        headers: Vec::new(),
    }
}

fn request_entry(
    request: &Request,
    peer: std::net::IpAddr,
    started_at: String,
    duration_ms: u64,
    outcome: RequestOutcome,
    error: &'static str,
    response: &ResponseTrace,
) -> RequestLogEntry {
    let header = |name| request.header(name).unwrap_or_default().to_owned();
    let headers = request
        .headers
        .iter()
        .filter(|(name, _)| allowed_request_header(name))
        .map(|(name, value)| RequestLogHeader {
            name: name.clone(),
            value: value.clone(),
        })
        .collect();
    RequestLogEntry {
        request_id: String::new(),
        started_at,
        method: request.method.clone(),
        protocol: "HTTP/1.1".into(),
        target: request.target.clone(),
        status: response.status,
        outcome,
        duration_ms,
        source_ip: peer.to_string(),
        user_agent: header("user-agent"),
        host: header("host"),
        referer: header("referer"),
        accept_language: header("accept-language"),
        range: header("range"),
        request_content_type: header("content-type"),
        request_content_length: request
            .header("content-length")
            .and_then(|value| value.trim().parse().ok()),
        response_content_type: response.content_type.clone(),
        response_content_length: response.content_length,
        share_id: String::new(),
        share_path: String::new(),
        error: error.into(),
        headers,
    }
}
#[derive(Clone, Copy)]
pub(super) enum RangeSelection {
    Full,
    Partial(u64, u64),
    Unsatisfiable,
}

pub(super) fn select_range(header: Option<&str>, length: u64) -> RangeSelection {
    let Some(header) = header else {
        return RangeSelection::Full;
    };
    let Some(value) = header.strip_prefix("bytes=") else {
        return RangeSelection::Full;
    };
    if value.contains(',') {
        return RangeSelection::Full;
    }
    let Some((start, end)) = value.split_once('-') else {
        return RangeSelection::Full;
    };
    if start.is_empty() {
        let Ok(suffix) = end.parse::<u64>() else {
            return RangeSelection::Full;
        };
        if suffix == 0 || length == 0 {
            return RangeSelection::Unsatisfiable;
        }
        return RangeSelection::Partial(length.saturating_sub(suffix), length - 1);
    }
    let Ok(start) = start.parse::<u64>() else {
        return RangeSelection::Full;
    };
    if end.is_empty() {
        return if start < length {
            RangeSelection::Partial(start, length - 1)
        } else {
            RangeSelection::Unsatisfiable
        };
    }
    let Ok(end) = end.parse::<u64>() else {
        return RangeSelection::Full;
    };
    if start > end {
        return RangeSelection::Full;
    }
    if start >= length || length == 0 {
        return RangeSelection::Unsatisfiable;
    }
    RangeSelection::Partial(start, end.min(length - 1))
}

pub(super) fn range_headers(
    selection: RangeSelection,
    length: u64,
) -> (u16, &'static str, u64, u64, Vec<(&'static str, String)>) {
    match selection {
        RangeSelection::Full => (200, "OK", 0, length, Vec::new()),
        RangeSelection::Partial(start, end) => (
            206,
            "Partial Content",
            start,
            end + 1,
            vec![("Content-Range", format!("bytes {start}-{end}/{length}"))],
        ),
        RangeSelection::Unsatisfiable => (
            416,
            "Range Not Satisfiable",
            0,
            0,
            vec![("Content-Range", format!("bytes */{length}"))],
        ),
    }
}
pub(super) fn html_headers() -> Vec<(&'static str, String)> {
    vec![
        ("Content-Type", "text/html; charset=utf-8".into()),
        (
            "Content-Security-Policy",
            "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self' data:; media-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'".into(),
        ),
        ("X-Content-Type-Options", "nosniff".into()),
        ("Referrer-Policy", "no-referrer".into()),
        ("Cache-Control", "no-cache".into()),
    ]
}

pub(super) async fn write_page(
    stream: &mut Connection,
    status: u16,
    reason: &'static str,
    body: Vec<u8>,
    head: bool,
    headers: &[(&'static str, String)],
) -> io::Result<()> {
    let length = body.len() as u64;
    write_headers(stream, status, reason, headers, length).await?;
    if !head {
        stream.stream.write_all(&body).await?;
    }
    Ok(())
}

pub(super) async fn write_simple(
    stream: &mut Connection,
    status: u16,
    reason: &'static str,
    body: &[u8],
) -> io::Result<()> {
    write_page(
        stream,
        status,
        reason,
        body.to_vec(),
        stream.head,
        &[
            ("Content-Type", "text/plain; charset=utf-8".into()),
            ("X-Content-Type-Options", "nosniff".into()),
            ("Cache-Control", "no-store".into()),
        ],
    )
    .await
}

pub(super) async fn write_headers(
    stream: &mut Connection,
    status: u16,
    reason: &'static str,
    headers: &[(&'static str, String)],
    length: u64,
) -> io::Result<()> {
    stream.response.status = status;
    stream.response.content_length = length;
    stream.response.content_type = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let mut output = format!("HTTP/1.1 {status} {reason}\r\n");
    output.push_str(if stream.keep_alive {
        "Connection: keep-alive\r\n"
    } else {
        "Connection: close\r\n"
    });
    output.push_str("X-Content-Type-Options: nosniff\r\n");
    output.push_str(&format!("Content-Length: {length}\r\n"));
    for (name, value) in headers {
        if value
            .bytes()
            .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        {
            continue;
        }
        output.push_str(name);
        output.push_str(": ");
        output.push_str(value);
        output.push_str("\r\n");
    }
    output.push_str("\r\n");
    timeout(
        NO_PROGRESS_TIMEOUT,
        stream.stream.write_all(output.as_bytes()),
    )
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "write timeout"))?
}
