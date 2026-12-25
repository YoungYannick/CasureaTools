use super::super::super::{
    Controller,
    activity::Activity,
    model::{Share, TransferKind, TransferState},
    path::{self, Opened, SecureFile},
};
use super::super::{
    FILE_CHECK_INTERVAL, NO_PROGRESS_TIMEOUT, STREAM_BUFFER_SIZE,
    http::{
        Connection, RangeSelection, Request, range_headers, select_range, write_headers,
        write_simple,
    },
    view::{
        PreviewKind, WebText, attachment_disposition, inline_disposition, mime_type, preview_kind,
    },
};
use super::page::{memory_preview, read_text_preview};
use super::{StreamBuffer, finish_io_error, resource_name};
use std::{
    io::{self, SeekFrom},
    net::IpAddr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
};

#[allow(clippy::too_many_arguments)]
pub(super) async fn resource(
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

pub(super) enum Guarded<T> {
    Done(T),
    Cancelled,
}

pub(super) async fn guarded<T>(
    future: impl std::future::Future<Output = io::Result<T>>,
    cancel: &AtomicBool,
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

pub(super) async fn guarded_transfer<T>(
    future: impl std::future::Future<Output = io::Result<T>>,
    cancel: &AtomicBool,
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
