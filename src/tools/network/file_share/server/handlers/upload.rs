use super::super::super::{
    Controller,
    activity::Activity,
    model::{Share, TransferState},
    path,
};
use super::super::{
    BUFFER_SIZE, NO_PROGRESS_TIMEOUT, UPLOAD_HEADER,
    http::{Connection, Request, write_page, write_simple},
};
use super::finish_io_error;
use super::stream::{Guarded, guarded_transfer};
use percent_encoding::percent_decode_str;
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
    time::timeout,
};

pub(super) fn upload_name(query: &str) -> Option<String> {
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
pub(super) async fn upload(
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
