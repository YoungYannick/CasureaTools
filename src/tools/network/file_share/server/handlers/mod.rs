use super::super::{
    Controller,
    activity::Activity,
    model::{RuntimeConfig, Share, TransferState},
};
use super::{
    APP_ICON, APP_MARK, STREAM_BUFFER_POOL_LIMIT, STREAM_BUFFER_SIZE, TARGET_LIMIT,
    http::{Connection, Request, html_headers, write_page, write_simple},
    view::{DirectoryQuery, PageData, SCRIPT, STYLE, WebText, spa_shell},
};
use percent_encoding::percent_decode_str;
use std::{
    io,
    net::IpAddr,
    sync::{LazyLock, Mutex},
};
use tokio::sync::watch;

mod page;
mod stream;
mod upload;

use page::{load_page, write_tracked_page};
use stream::resource;
use upload::{upload, upload_name};

pub(super) static STREAM_BUFFER_POOL: LazyLock<Mutex<Vec<Vec<u8>>>> =
    LazyLock::new(|| Mutex::new(Vec::with_capacity(STREAM_BUFFER_POOL_LIMIT)));

struct StreamBuffer(Option<Vec<u8>>);

impl StreamBuffer {
    fn take() -> Self {
        let buffer = STREAM_BUFFER_POOL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop()
            .unwrap_or_else(|| vec![0; STREAM_BUFFER_SIZE]);
        Self(Some(buffer))
    }

    fn as_mut(&mut self) -> &mut [u8] {
        self.0
            .as_mut()
            .expect("stream buffer is present until drop")
            .as_mut_slice()
    }

    fn filled(&self, len: usize) -> &[u8] {
        &self
            .0
            .as_ref()
            .expect("stream buffer is present until drop")[..len]
    }
}

impl Drop for StreamBuffer {
    fn drop(&mut self) {
        let Some(buffer) = self.0.take() else {
            return;
        };
        let mut pool = STREAM_BUFFER_POOL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pool.len() < STREAM_BUFFER_POOL_LIMIT {
            pool.push(buffer);
        }
    }
}

struct LoadedPage {
    data: PageData,
    tracked: Option<(String, String)>,
}

fn page_json(data: &PageData) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&serde_json::json!({
        "title": data.title,
        "summary": data.summary,
        "content": data.content,
    }))
    .map_err(io::Error::other)
}

fn page_target(query: &str) -> Option<(String, DirectoryQuery)> {
    let value = query
        .split('&')
        .find_map(|part| part.strip_prefix("path="))?;
    let target = percent_decode_str(value).decode_utf8().ok()?;
    if !target.starts_with('/') || target.len() > TARGET_LIMIT {
        return None;
    }
    let (path, query) = target
        .split_once('?')
        .map_or((target.as_ref(), ""), |(path, query)| (path, query));
    Some((path.to_owned(), DirectoryQuery::parse(query)))
}
pub(super) async fn route(
    stream: &mut Connection,
    request: &Request,
    peer: IpAddr,
    controller: &Controller,
    config: &RuntimeConfig,
    stop: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let (raw_path, query) = request
        .target
        .split_once('?')
        .map_or((request.target.as_str(), ""), |(path, query)| (path, query));
    let head = request.method == "HEAD";
    let language = controller.language();
    let text = WebText::from_request(request, &language);
    if request.method == "POST" {
        let Some(suffix) = raw_path.strip_prefix("/api/upload/") else {
            return write_simple(stream, 404, "Not Found", b"Not found").await;
        };
        let (id, relative) = match split_share_path(suffix) {
            Ok(value) => value,
            Err(()) => return write_simple(stream, 400, "Bad Request", b"Bad request").await,
        };
        let Some(name) = upload_name(query) else {
            return write_simple(stream, 400, "Bad Request", b"Bad request").await;
        };
        let Some(length) = request
            .header("content-length")
            .and_then(|value| value.trim().parse::<u64>().ok())
        else {
            return write_simple(stream, 400, "Bad Request", b"Bad request").await;
        };
        let Some(share) = config.enabled_share(&id).cloned() else {
            return write_simple(stream, 404, "Not Found", b"Not found").await;
        };
        return upload(
            stream, request, peer, &share, &relative, &name, length, controller, stop,
        )
        .await;
    }
    if raw_path == "/" || raw_path.starts_with("/view/") {
        return write_page(stream, 200, "OK", spa_shell(text), head, &html_headers()).await;
    }
    if let Some(name) = raw_path.strip_prefix("/assets/") {
        return match name {
            "file-share.css" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    STYLE.as_bytes().to_vec(),
                    head,
                    &[
                        ("Content-Type", "text/css; charset=utf-8".into()),
                        (
                            "Cache-Control",
                            "public, max-age=31536000, immutable".into(),
                        ),
                    ],
                )
                .await
            }
            "file-share.js" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    SCRIPT.as_bytes().to_vec(),
                    head,
                    &[
                        ("Content-Type", "text/javascript; charset=utf-8".into()),
                        (
                            "Cache-Control",
                            "public, max-age=31536000, immutable".into(),
                        ),
                    ],
                )
                .await
            }
            "app-mark.png" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    APP_MARK.to_vec(),
                    head,
                    &[
                        ("Content-Type", "image/png".into()),
                        (
                            "Cache-Control",
                            "public, max-age=31536000, immutable".into(),
                        ),
                    ],
                )
                .await
            }
            "app.ico" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    APP_ICON.to_vec(),
                    head,
                    &[
                        ("Content-Type", "image/x-icon".into()),
                        (
                            "Cache-Control",
                            "public, max-age=31536000, immutable".into(),
                        ),
                    ],
                )
                .await
            }
            _ => write_simple(stream, 404, "Not Found", b"Not found").await,
        };
    }
    if raw_path == "/api/page" {
        let Some((page_path, directory_query)) = page_target(query) else {
            return write_simple(stream, 400, "Bad Request", b"Bad request").await;
        };
        let loaded = match load_page(config, &page_path, directory_query, text, peer).await {
            Ok(loaded) => loaded,
            Err(()) => return write_simple(stream, 404, "Not Found", b"Not found").await,
        };
        let body = page_json(&loaded.data)?;
        let headers = [
            ("Content-Type", "application/json; charset=utf-8".into()),
            ("Cache-Control", "no-store".into()),
        ];
        return if let Some((share_id, name)) = loaded.tracked {
            write_tracked_page(
                stream, head, body, &headers, &share_id, &name, peer, controller, stop,
            )
            .await
        } else {
            write_page(stream, 200, "OK", body, head, &headers).await
        };
    }
    if raw_path == "/api/heartbeat" {
        let valid = heartbeat_id(query).is_some_and(|id| controller.activity.heartbeat(peer, &id));
        let response = if valid {
            b"ok".as_slice()
        } else {
            b"invalid".as_slice()
        };
        return write_page(
            stream,
            if valid { 200 } else { 400 },
            if valid { "OK" } else { "Bad Request" },
            response.to_vec(),
            head,
            &[
                ("Content-Type", "text/plain; charset=utf-8".into()),
                ("Cache-Control", "no-store".into()),
            ],
        )
        .await;
    }
    if raw_path == "/favicon.ico" {
        return write_page(
            stream,
            200,
            "OK",
            APP_ICON.to_vec(),
            head,
            &[
                ("Content-Type", "image/x-icon".into()),
                (
                    "Cache-Control",
                    "public, max-age=31536000, immutable".into(),
                ),
            ],
        )
        .await;
    }
    let route_kind = if raw_path.starts_with("/s/") {
        Some(RouteKind::Resource)
    } else if raw_path.starts_with("/d/") {
        Some(RouteKind::Download)
    } else {
        None
    };
    let Some(route_kind) = route_kind else {
        return write_simple(stream, 404, "Not Found", b"Not found").await;
    };
    let prefix = match route_kind {
        RouteKind::Resource => "/s/",
        RouteKind::Download => "/d/",
    };
    let suffix = &raw_path[prefix.len()..];
    let (id, relative) = match split_share_path(suffix) {
        Ok(value) => value,
        Err(()) => return write_simple(stream, 400, "Bad Request", b"Bad request").await,
    };
    let Some(share) = config.enabled_share(&id).cloned() else {
        return write_simple(stream, 404, "Not Found", b"Not found").await;
    };
    match route_kind {
        RouteKind::Resource => {
            resource(
                stream, request, head, &share, &relative, peer, controller, stop, text, false,
            )
            .await
        }
        RouteKind::Download => {
            resource(
                stream, request, head, &share, &relative, peer, controller, stop, text, true,
            )
            .await
        }
    }
}

#[derive(Clone, Copy)]
enum RouteKind {
    Resource,
    Download,
}

pub(super) fn split_share_path(suffix: &str) -> Result<(String, Vec<String>), ()> {
    let mut pieces = suffix.split('/');
    let id = pieces.next().ok_or(())?;
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(());
    }
    let mut rest = pieces.collect::<Vec<_>>();
    if rest.last() == Some(&"") {
        rest.pop();
    }
    let mut relative = Vec::with_capacity(rest.len());
    for component in rest {
        if component.is_empty() {
            return Err(());
        }
        let decoded = percent_decode_str(component)
            .decode_utf8()
            .map_err(|_| ())?;
        if decoded.contains('%')
            && component.matches('%').count()
                != component
                    .match_indices('%')
                    .filter(|(index, _)| {
                        component
                            .as_bytes()
                            .get(index + 1)
                            .is_some_and(u8::is_ascii_hexdigit)
                            && component
                                .as_bytes()
                                .get(index + 2)
                                .is_some_and(u8::is_ascii_hexdigit)
                    })
                    .count()
        {
            return Err(());
        }
        relative.push(decoded.into_owned());
    }
    Ok((id.to_owned(), relative))
}

fn heartbeat_id(query: &str) -> Option<String> {
    let value = query
        .split('&')
        .find_map(|part| part.strip_prefix("id="))?
        .replace("%2D", "-");
    let id = percent_decode_str(&value).decode_utf8().ok()?;
    ((16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    .then(|| id.into_owned())
}
fn resource_name(share: &Share, relative: &[String]) -> String {
    relative
        .last()
        .cloned()
        .or_else(|| {
            share
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| share.name.clone())
}

pub(super) fn decode_text(bytes: &[u8]) -> Result<String, &'static str> {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return std::str::from_utf8(rest)
            .map(str::to_owned)
            .map_err(|_| "share.web_reason_utf8");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        if !rest.len().is_multiple_of(2) {
            return Err("share.web_reason_utf16_length");
        }
        let words = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&words).map_err(|_| "share.web_reason_utf16_chars");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        if !rest.len().is_multiple_of(2) {
            return Err("share.web_reason_utf16_length");
        }
        let words = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&words).map_err(|_| "share.web_reason_utf16_chars");
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| "share.web_reason_utf8")
}

fn finish_io_error(activity: &Activity, id: u64, error: &io::Error) {
    let state = if matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    ) || matches!(error.raw_os_error(), Some(10053 | 10054))
    {
        TransferState::Disconnected
    } else {
        TransferState::Failed
    };
    activity.finish(id, state);
}
