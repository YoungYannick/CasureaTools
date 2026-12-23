use super::super::Controller;
use super::{
    HEADER_LIMIT, HEADER_TIMEOUT, KEEP_ALIVE_TIMEOUT, NO_PROGRESS_TIMEOUT, TARGET_LIMIT,
    handlers::route,
};
use crate::services::config::LogLevel;
use std::{io, net::SocketAddr};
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
        let request = match stream.read_request(idle).await {
            Ok(ReadRequest::Request(request)) => request,
            Ok(ReadRequest::Malformed) => {
                stream.keep_alive = false;
                let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
                break;
            }
            Ok(ReadRequest::Closed) | Err(_) => break,
        };
        idle = true;
        stream.head = request.method == "HEAD";
        stream.keep_alive = request.allows_keep_alive();
        if request.has_conflicting_content_length() {
            stream.keep_alive = false;
            let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
            break;
        }
        let config = controller.config();
        if !config.allows(peer_ip) {
            controller.log(
                LogLevel::Debug,
                "share.request.denied",
                &[("reason", "source_policy")],
            );
            stream.keep_alive = false;
            let _ = write_headers(&mut stream, 403, "Forbidden", &[], 0).await;
            break;
        }
        if request.target.len() > TARGET_LIMIT || !request.target.starts_with('/') {
            stream.keep_alive = false;
            let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
            break;
        }
        let is_upload = request.method == "POST" && request.target.starts_with("/api/upload/");
        if request.method != "GET" && request.method != "HEAD" && !is_upload {
            stream.keep_alive = false;
            let _ = write_simple(
                &mut stream,
                405,
                "Method Not Allowed",
                b"Method not allowed",
            )
            .await;
            break;
        }
        if request.header("transfer-encoding").is_some() {
            stream.keep_alive = false;
            let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
            break;
        }
        if is_upload {
            stream.keep_alive = false;
            if request.header("content-length").is_none() {
                let _ = write_simple(&mut stream, 411, "Length Required", b"Length required").await;
                break;
            }
        } else if request
            .header("content-length")
            .is_some_and(|value| value.trim() != "0")
        {
            stream.keep_alive = false;
            let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
            break;
        }
        let result = route(
            &mut stream,
            &request,
            peer_ip,
            &controller,
            &config,
            &mut stop,
        )
        .await;
        if result.is_err() {
            controller.log(LogLevel::Debug, "share.request.failed", &[("reason", "io")]);
            break;
        }
        if !stream.keep_alive {
            break;
        }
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
