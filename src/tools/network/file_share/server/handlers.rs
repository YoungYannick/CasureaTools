use super::super::{
    Controller,
    activity::Activity,
    model::{RuntimeConfig, Share, TransferKind, TransferState},
    path::{self, Opened, SecureFile},
};
use super::{
    APP_ICON, APP_MARK, BUFFER_SIZE, FILE_CHECK_INTERVAL, NO_PROGRESS_TIMEOUT,
    STREAM_BUFFER_POOL_LIMIT, STREAM_BUFFER_SIZE, TARGET_LIMIT, TEXT_PREVIEW_LIMIT, UPLOAD_HEADER,
    http::{
        Connection, RangeSelection, Request, html_headers, range_headers, select_range,
        write_headers, write_page, write_simple,
    },
    view::{
        DirectoryQuery, PageData, PreviewKind, SCRIPT, STYLE, WebText, attachment_disposition,
        directory_page, encoded_relative, home_page, inline_disposition, media_preview_page,
        mime_type, preview_kind, spa_shell, text_preview_page, unsupported_preview_page,
    },
};
use percent_encoding::percent_decode_str;
use std::{
    io::{self, SeekFrom},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
    time::timeout,
};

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

fn upload_name(query: &str) -> Option<String> {
    let value = query
        .split('&')
        .find_map(|part| part.strip_prefix("name="))?;
    let name = percent_decode_str(value).decode_utf8().ok()?.into_owned();
    (!name.is_empty() && name.len() <= 255).then_some(name)
}

fn upload_request_headers(request: &Request) -> bool {
    if request.header(UPLOAD_HEADER) != Some("1") {
        return false;
    }
    let Some(host) = request.header("host") else {
        return false;
    };
    if !local_host(host) {
        return false;
    }
    match request.header("origin") {
        Some(origin) => origin
            .strip_prefix("http://")
            .is_some_and(|origin_host| origin_host.eq_ignore_ascii_case(host)),
        None => true,
    }
}

fn local_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host.starts_with("localhost:") {
        return host
            .strip_prefix("localhost")
            .is_none_or(|rest| rest.is_empty() || rest.strip_prefix(':').is_some_and(valid_port));
    }
    if let Some(rest) = host.strip_prefix('[') {
        let Some((address, tail)) = rest.split_once(']') else {
            return false;
        };
        return address.parse::<Ipv6Addr>().is_ok()
            && (tail.is_empty() || tail.strip_prefix(':').is_some_and(valid_port));
    }
    let (address, port) = host
        .rsplit_once(':')
        .map_or((host, None), |(a, p)| (a, Some(p)));
    address.parse::<Ipv4Addr>().is_ok() && port.is_none_or(valid_port)
}

fn valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
}

#[allow(clippy::too_many_arguments)]
async fn upload(
    stream: &mut Connection,
    request: &Request,
    peer: IpAddr,
    share: &Share,
    relative: &[String],
    name: &str,
    length: u64,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let config = controller.config();
    if !upload_request_headers(request) || !config.allows_upload(peer, &share.id) {
        return write_simple(stream, 403, "Forbidden", b"Forbidden").await;
    }
    if length > config.upload_file_bytes {
        return write_simple(stream, 413, "Payload Too Large", b"File too large").await;
    }
    let mut target = match path::begin_upload(&share.path, relative, name) {
        Ok(target) => target,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return write_simple(stream, 404, "Not Found", b"Not found").await;
        }
        Err(_) => return write_simple(stream, 400, "Bad Request", b"Bad request").await,
    };
    let Some(handle) = controller.activity.register_upload(
        controller.generation(),
        &share.id,
        name,
        peer,
        length,
        config.upload_concurrency,
    ) else {
        return write_simple(stream, 503, "Service Unavailable", b"Busy").await;
    };
    let current = controller.config();
    if !current.allows_upload(peer, &share.id) {
        controller
            .activity
            .finish(handle.id, TransferState::Revoked);
        return write_simple(stream, 403, "Forbidden", b"Forbidden").await;
    }
    if length > current.upload_file_bytes {
        controller
            .activity
            .finish(handle.id, TransferState::Revoked);
        return write_simple(stream, 413, "Payload Too Large", b"File too large").await;
    }
    let directory = target.directory().to_path_buf();
    let reserved = controller.activity.reserved_upload_bytes();
    let enough_space = tokio::task::spawn_blocking(move || available_space(&directory))
        .await
        .ok()
        .flatten()
        .is_none_or(|available| available >= reserved);
    if !enough_space {
        controller.activity.finish(handle.id, TransferState::Failed);
        return write_simple(stream, 507, "Insufficient Storage", b"Insufficient storage").await;
    }
    let progress = AtomicU64::new(0);
    let result = guarded_transfer(
        write_upload_body(
            stream,
            &mut target,
            length,
            &controller.activity,
            handle.id,
            &progress,
        ),
        &handle.cancel,
        stop,
        &progress,
    )
    .await;
    match result {
        Guarded::Done(Ok(())) => {
            let now = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_millis() as u64);
            let name = match target.finish(now) {
                Ok(name) => name,
                Err(_) => {
                    controller.activity.finish(handle.id, TransferState::Failed);
                    return write_simple(stream, 500, "Internal Server Error", b"Upload failed")
                        .await;
                }
            };
            controller
                .activity
                .finish(handle.id, TransferState::Completed);
            let body = serde_json::to_vec(&serde_json::json!({ "name": name }))
                .map_err(io::Error::other)?;
            write_page(
                stream,
                201,
                "Created",
                body,
                false,
                &[
                    ("Content-Type", "application/json; charset=utf-8".into()),
                    ("Cache-Control", "no-store".into()),
                ],
            )
            .await
        }
        Guarded::Done(Err(error)) => {
            finish_io_error(&controller.activity, handle.id, &error);
            Err(error)
        }
        Guarded::Cancelled => {
            controller.activity.finish(
                handle.id,
                if controller.is_stopping() {
                    TransferState::Stopped
                } else {
                    TransferState::Revoked
                },
            );
            Ok(())
        }
    }
}

async fn write_upload_body(
    stream: &mut Connection,
    target: &mut path::UploadTarget,
    length: u64,
    activity: &Activity,
    id: u64,
    progress: &AtomicU64,
) -> io::Result<()> {
    let mut buffer = [0u8; BUFFER_SIZE];
    let mut written = 0u64;
    while written < length {
        let wanted =
            usize::try_from((length - written).min(BUFFER_SIZE as u64)).unwrap_or(BUFFER_SIZE);
        let count = if stream.incoming.is_empty() {
            timeout(
                NO_PROGRESS_TIMEOUT,
                stream.stream.read(&mut buffer[..wanted]),
            )
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "upload timeout"))??
        } else {
            let count = wanted.min(stream.incoming.len());
            buffer[..count].copy_from_slice(&stream.incoming[..count]);
            stream.incoming.drain(..count);
            count
        };
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "upload ended early",
            ));
        }
        target.file.write_all(&buffer[..count]).await?;
        written += count as u64;
        progress.store(written, Ordering::Relaxed);
        activity.update(id, written);
    }
    target.file.flush().await?;
    target.file.sync_data().await?;
    Ok(())
}

fn available_space(directory: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    let target = directory.to_string_lossy().to_ascii_lowercase();
    disks
        .iter()
        .filter_map(|disk| {
            let mount = disk.mount_point().to_string_lossy().to_ascii_lowercase();
            target
                .starts_with(&mount)
                .then_some((mount.len(), disk.available_space()))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, available)| available)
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
async fn load_page(
    config: &RuntimeConfig,
    raw_path: &str,
    query: DirectoryQuery,
    text: WebText<'_>,
    peer: IpAddr,
) -> Result<LoadedPage, ()> {
    if raw_path == "/" {
        return Ok(LoadedPage {
            data: home_page(config, text),
            tracked: None,
        });
    }
    let suffix = raw_path.strip_prefix("/view/").ok_or(())?;
    let (id, relative) = split_share_path(suffix)?;
    let share = config.enabled_share(&id).ok_or(())?;
    let opened = path::resolve(&share.path, share.kind, &relative)?;
    let data = match opened {
        Opened::Directory(entries) => {
            return Ok(LoadedPage {
                data: directory_page(
                    share,
                    &relative,
                    entries,
                    query,
                    text,
                    config.allows_upload(peer, &share.id),
                ),
                tracked: None,
            });
        }
        Opened::File(file) => {
            let name = resource_name(share, &relative);
            let encoded = encoded_relative(&relative);
            let download = format!("/d/{}/{}", share.id, encoded);
            let raw = format!("/s/{}/{}", share.id, encoded);
            let size = file.len;
            match preview_kind(&name) {
                PreviewKind::Text => match read_text_preview(file).await {
                    Ok(content) => {
                        let data = text_preview_page(
                            share, &relative, &name, &content, size, &download, text,
                        );
                        return Ok(LoadedPage {
                            data,
                            tracked: Some((share.id.clone(), name)),
                        });
                    }
                    Err(reason) => unsupported_preview_page(
                        share,
                        &relative,
                        &name,
                        text.get(reason),
                        &download,
                        text,
                    ),
                },
                PreviewKind::Image(mime) => media_preview_page(
                    share, &relative, &name, &raw, size, &download, "img", mime, text,
                ),
                PreviewKind::Video(mime) => media_preview_page(
                    share, &relative, &name, &raw, size, &download, "video", mime, text,
                ),
                PreviewKind::Audio(mime) => media_preview_page(
                    share, &relative, &name, &raw, size, &download, "audio", mime, text,
                ),
                PreviewKind::Unsupported(reason) => unsupported_preview_page(
                    share,
                    &relative,
                    &name,
                    text.get(reason),
                    &download,
                    text,
                ),
            }
        }
    };
    Ok(LoadedPage {
        data,
        tracked: None,
    })
}

async fn read_text_preview(mut file: SecureFile) -> Result<String, &'static str> {
    if file.len > TEXT_PREVIEW_LIMIT {
        return Err("share.web_reason_too_large");
    }
    let mut bytes = Vec::with_capacity(file.len as usize);
    timeout(NO_PROGRESS_TIMEOUT, file.file.read_to_end(&mut bytes))
        .await
        .map_err(|_| "share.web_reason_timeout")?
        .map_err(|_| "share.web_reason_read")?;
    if bytes.len() as u64 != file.len {
        return Err("share.web_reason_changed");
    }
    decode_text(&bytes)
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

#[allow(clippy::too_many_arguments)]
async fn resource(
    stream: &mut Connection,
    request: &Request,
    head: bool,
    share: &Share,
    relative: &[String],
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    text: WebText<'_>,
    force_download: bool,
) -> io::Result<()> {
    let opened = match path::resolve(&share.path, share.kind, relative) {
        Ok(opened) => opened,
        Err(()) => return write_simple(stream, 404, "Not Found", b"Not found").await,
    };
    let file = match opened {
        Opened::File(file) => file,
        Opened::Directory(_) => {
            return write_simple(stream, 404, "Not Found", b"Not found").await;
        }
    };
    let name = resource_name(share, relative);
    let preview = !force_download && !matches!(preview_kind(&name), PreviewKind::Unsupported(_));
    let kind = if preview {
        TransferKind::Preview
    } else {
        TransferKind::Download
    };
    if preview && matches!(preview_kind(&name), PreviewKind::Text) {
        let text = match read_text_preview(file).await {
            Ok(text) => text,
            Err(_) => {
                return write_simple(
                    stream,
                    415,
                    "Unsupported Media Type",
                    text.get("share.web_preview_unavailable").as_bytes(),
                )
                .await;
            }
        };
        let bytes = text.as_bytes();
        return memory_preview(
            stream,
            head,
            bytes,
            &share.id,
            &name,
            peer,
            controller,
            stop,
            if request.header("if-range").is_some() {
                None
            } else {
                request.header("range")
            },
        )
        .await;
    }
    let disposition = if preview { "inline" } else { "attachment" };
    stream_file(
        stream,
        head,
        file,
        &name,
        mime_type(&name),
        disposition,
        request.header("range"),
        request.header("if-range").is_some(),
        peer,
        &share.id,
        controller,
        stop,
        kind,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn write_tracked_page(
    stream: &mut Connection,
    head: bool,
    body: Vec<u8>,
    headers: &[(&'static str, String)],
    share_id: &str,
    name: &str,
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let length = body.len() as u64;
    if head {
        return write_headers(stream, 200, "OK", headers, length).await;
    }
    let Some(handle) = controller.activity.register(
        controller.generation(),
        share_id,
        name,
        peer,
        length,
        TransferKind::Preview,
    ) else {
        return write_simple(stream, 503, "Service Unavailable", b"Busy").await;
    };
    if let Err(error) = write_headers(stream, 200, "OK", headers, length).await {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    let mut sent = 0u64;
    for chunk in body.chunks(BUFFER_SIZE) {
        match guarded(stream.stream.write_all(chunk), &handle.cancel, stop).await {
            Guarded::Done(Ok(())) => {
                sent += chunk.len() as u64;
                controller.activity.update(handle.id, sent);
            }
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
    }
    controller
        .activity
        .finish(handle.id, TransferState::Completed);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn memory_preview(
    stream: &mut Connection,
    head: bool,
    bytes: &[u8],
    share_id: &str,
    name: &str,
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    range: Option<&str>,
) -> io::Result<()> {
    let selection = select_range(range, bytes.len() as u64);
    let (status, reason, start, end, mut headers) = range_headers(selection, bytes.len() as u64);
    headers.extend([
        ("Content-Type", "text/plain; charset=utf-8".into()),
        ("Content-Disposition", inline_disposition(name)),
        ("Cache-Control", "no-store".into()),
    ]);
    if status == 416 {
        return write_headers(stream, status, reason, &headers, 0).await;
    }
    if head {
        return write_headers(stream, status, reason, &headers, end.saturating_sub(start)).await;
    }
    let handle = match controller.activity.register(
        controller.generation(),
        share_id,
        name,
        peer,
        end.saturating_sub(start),
        TransferKind::Preview,
    ) {
        Some(handle) => handle,
        None => return write_simple(stream, 503, "Service Unavailable", b"Busy").await,
    };
    if let Err(error) =
        write_headers(stream, status, reason, &headers, end.saturating_sub(start)).await
    {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    let Some(body) = bytes.get(start as usize..end as usize) else {
        controller.activity.finish(handle.id, TransferState::Failed);
        return Err(io::Error::other("range"));
    };
    let mut sent = 0usize;
    for chunk in body.chunks(BUFFER_SIZE) {
        match guarded(stream.stream.write_all(chunk), &handle.cancel, stop).await {
            Guarded::Done(Ok(())) => {
                sent += chunk.len();
                controller.activity.update(handle.id, sent as u64);
            }
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
    }
    controller
        .activity
        .finish(handle.id, TransferState::Completed);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn stream_file(
    stream: &mut Connection,
    head: bool,
    mut file: SecureFile,
    name: &str,
    mime: &'static str,
    disposition: &'static str,
    range: Option<&str>,
    if_range: bool,
    peer: IpAddr,
    share_id: &str,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    kind: TransferKind,
) -> io::Result<()> {
    let selection = if if_range {
        RangeSelection::Full
    } else {
        select_range(range, file.len)
    };
    let (status, reason, start, end, mut headers) = range_headers(selection, file.len);
    let length = end.saturating_sub(start);
    headers.extend([
        ("Content-Type", mime.into()),
        (
            "Content-Disposition",
            if disposition == "inline" {
                inline_disposition(name)
            } else {
                attachment_disposition(name)
            },
        ),
        ("Accept-Ranges", "bytes".into()),
        ("Cache-Control", "no-store".into()),
    ]);
    if status == 416 {
        return write_headers(stream, status, reason, &headers, 0).await;
    }
    if head {
        return write_headers(stream, status, reason, &headers, length).await;
    }
    let Some(handle) =
        controller
            .activity
            .register(controller.generation(), share_id, name, peer, length, kind)
    else {
        return write_simple(stream, 503, "Service Unavailable", b"Busy").await;
    };
    if let Err(error) = write_headers(stream, status, reason, &headers, length).await {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    let progress = AtomicU64::new(0);
    let result = guarded_transfer(
        stream_file_body(
            &mut stream.stream,
            &mut file,
            start,
            length,
            &controller.activity,
            handle.id,
            &progress,
        ),
        &handle.cancel,
        stop,
        &progress,
    )
    .await;
    match result {
        Guarded::Done(Ok(())) => {
            controller
                .activity
                .finish(handle.id, TransferState::Completed);
            Ok(())
        }
        Guarded::Done(Err(error)) => {
            finish_io_error(&controller.activity, handle.id, &error);
            Err(error)
        }
        Guarded::Cancelled => {
            controller.activity.finish(
                handle.id,
                if controller.is_stopping() {
                    TransferState::Stopped
                } else {
                    TransferState::Revoked
                },
            );
            Ok(())
        }
    }
}

async fn stream_file_body(
    stream: &mut TcpStream,
    file: &mut SecureFile,
    start: u64,
    length: u64,
    activity: &Activity,
    id: u64,
    progress: &AtomicU64,
) -> io::Result<()> {
    if length == 0 {
        return Ok(());
    }
    if start != 0 {
        file.file.seek(SeekFrom::Start(start)).await?;
        progress.fetch_add(1, Ordering::Relaxed);
    }

    let mut sent = 0u64;
    let mut checked_at = 0u64;
    let mut current = StreamBuffer::take();
    let first_wanted =
        usize::try_from(length.min(STREAM_BUFFER_SIZE as u64)).unwrap_or(STREAM_BUFFER_SIZE);
    let mut current_len = file
        .file
        .read(&mut current.as_mut()[..first_wanted])
        .await?;
    if current_len == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "file ended before its declared length",
        ));
    }
    progress.fetch_add(1, Ordering::Relaxed);

    loop {
        let remaining = length.saturating_sub(sent + current_len as u64);
        if remaining == 0 {
            stream.write_all(current.filled(current_len)).await?;
            sent += current_len as u64;
            progress.fetch_add(1, Ordering::Relaxed);
            activity.update(id, sent);
        } else {
            let mut next = StreamBuffer::take();
            let wanted = usize::try_from(remaining.min(STREAM_BUFFER_SIZE as u64))
                .unwrap_or(STREAM_BUFFER_SIZE);
            let (write_result, read_result) = tokio::join!(
                stream.write_all(current.filled(current_len)),
                file.file.read(&mut next.as_mut()[..wanted]),
            );
            write_result?;
            sent += current_len as u64;
            progress.fetch_add(1, Ordering::Relaxed);
            activity.update(id, sent);
            let read = read_result?;
            progress.fetch_add(1, Ordering::Relaxed);
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "file ended before its declared length",
                ));
            }
            current = next;
            current_len = read;
        }

        // 大文件无需每块查询元数据，周期性确认传输期间文件未被替换或改写
        if sent >= checked_at + FILE_CHECK_INTERVAL || sent == length {
            let metadata = file.file.metadata().await?;
            if metadata.len() != file.len || metadata.modified().ok() != file.modified {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "file changed during transfer",
                ));
            }
            progress.fetch_add(1, Ordering::Relaxed);
            checked_at = sent;
        }
        if sent == length {
            break;
        }
    }
    Ok(())
}
enum Guarded<T> {
    Done(T),
    Cancelled,
}

async fn guarded<T>(
    future: impl std::future::Future<Output = io::Result<T>>,
    cancel: &std::sync::atomic::AtomicBool,
    stop: &mut watch::Receiver<bool>,
) -> Guarded<io::Result<T>> {
    tokio::pin!(future);
    let deadline = tokio::time::sleep(NO_PROGRESS_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        if cancel.load(Ordering::Acquire) || *stop.borrow() {
            return Guarded::Cancelled;
        }
        tokio::select! {
            result = &mut future => return Guarded::Done(result),
            _ = &mut deadline => {
                return Guarded::Done(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no-progress timeout",
                )));
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
}

async fn guarded_transfer<T>(
    future: impl std::future::Future<Output = io::Result<T>>,
    cancel: &std::sync::atomic::AtomicBool,
    stop: &mut watch::Receiver<bool>,
    progress: &AtomicU64,
) -> Guarded<io::Result<T>> {
    tokio::pin!(future);
    let mut ticker = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(100),
        Duration::from_millis(100),
    );
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut observed = progress.load(Ordering::Relaxed);
    let mut changed_at = std::time::Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) || *stop.borrow() {
            return Guarded::Cancelled;
        }
        tokio::select! {
            biased;
            result = &mut future => return Guarded::Done(result),
            _ = ticker.tick() => {
                let current = progress.load(Ordering::Relaxed);
                if current != observed {
                    observed = current;
                    changed_at = std::time::Instant::now();
                } else if changed_at.elapsed() >= NO_PROGRESS_TIMEOUT {
                    return Guarded::Done(Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "no-progress timeout",
                    )));
                }
            }
        }
    }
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
