use super::{assemble, model::*, store::Store, transport};
use crate::services::path_service::Paths;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};

type CheckResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn self_check(work: &Path) -> CheckResult<()> {
    if dunce::canonicalize(work)? != work || fs::symlink_metadata(work)?.file_type().is_symlink() {
        return Err("api.self_check.invalid_work_dir".into());
    }
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/api-self-check", listener.local_addr()?);
    let (seen_tx, seen_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        while !bytes.windows(4).any(|part| part == b"\r\n\r\n") {
            let count = stream.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
            if bytes.len() > 64 * 1024 {
                return Err("api.self_check.request_headers_too_large".into());
            }
        }
        let request = String::from_utf8_lossy(&bytes).into_owned();
        stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 6\r\nConnection: close\r\n\r\napi-ok",
        )?;
        seen_tx.send(request)?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    });

    let directory = tempfile::tempdir_in(work)?;
    let paths = Paths::prepare(directory.path())?;
    let store = Store::open(&paths)?;
    let mut workspace = Workspace::default();
    let folder = super::workspace::create_folder(&mut workspace, "Self check")?;
    let request = Request {
        name: "Local HTTP".into(),
        url,
        auth: Auth::Bearer {
            token: "self-check-token".into(),
        },
        settings: Settings {
            timeout_ms: 5_000,
            ..Settings::default()
        },
        ..Request::default()
    };
    workspace.requests.push(SavedRequest {
        id: id(),
        folder_id: Some(folder),
        request,
    });
    store.save(&workspace)?;
    let loaded = store.load()?;
    if loaded.requests.len() != 1 || loaded.tabs.len() != 1 || !loaded.tabs[0].draft.url.is_empty()
    {
        return Err("api.self_check.workspace_round_trip".into());
    }
    let prepared = assemble::prepare(&loaded.requests[0].request, &|| Ok(()))?;
    let response = transport::execute(prepared, || Ok(()));
    if response.error.is_some()
        || !response.complete
        || response.status != 200
        || response.body != b"api-ok"
    {
        return Err("api.self_check.http_round_trip".into());
    }
    let received = seen_rx.recv_timeout(Duration::from_secs(3))?;
    if !received.starts_with("GET /api-self-check HTTP/1.1")
        || !received.contains("user-agent: CasureaTools/")
        || !received.contains("accept: */*")
        || !received.contains("authorization: Bearer self-check-token")
    {
        return Err("api.self_check.visible_request_mismatch".into());
    }
    server
        .join()
        .map_err(|_| "api.self_check.server_stopped")?
        .map_err(|error| error.to_string())?;
    directory.close()?;
    let report = serde_json::json!({
        "passed": true,
        "single_file_workspace": true,
        "visible_default_headers": true,
        "literal_auth": true,
        "http_round_trip": true,
        "session_only_tabs": true
    });
    crate::tools::save(
        &work.join("api-capabilities.json"),
        &serde_json::to_vec_pretty(&report)?,
    )
    .map_err(|issue| issue.key())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_self_check_does_not_create_a_user_workspace() {
        let (_directory, paths) = crate::services::path_service::fixture();
        self_check(&paths.work).unwrap();
        assert!(!paths.data.join("api").exists());
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.work.join("api-capabilities.json")).unwrap())
                .unwrap();
        assert_eq!(report["passed"], true);
        assert_eq!(fs::read_dir(paths.work).unwrap().count(), 1);
    }
}
