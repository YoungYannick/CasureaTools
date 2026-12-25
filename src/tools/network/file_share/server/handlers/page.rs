use super::super::super::{
    Controller,
    model::{RuntimeConfig, TransferKind, TransferState},
    path::{self, Opened, SecureFile},
};
use super::super::{
    BUFFER_SIZE, NO_PROGRESS_TIMEOUT, TEXT_PREVIEW_LIMIT,
    http::{Connection, range_headers, select_range, write_headers, write_simple},
    view::{
        DirectoryQuery, PreviewKind, WebText, directory_page, encoded_relative, home_page,
        inline_disposition, media_preview_page, preview_kind, text_preview_page,
        unsupported_preview_page,
    },
};
use super::stream::{Guarded, guarded};
use super::{LoadedPage, decode_text, finish_io_error, resource_name, split_share_path};
use std::{io, net::IpAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
    time::timeout,
};

pub(super) async fn load_page(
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

pub(super) async fn read_text_preview(mut file: SecureFile) -> Result<String, &'static str> {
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

#[allow(clippy::too_many_arguments)]
pub(super) async fn write_tracked_page(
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
pub(super) async fn memory_preview(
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
