use super::buffer::PoolObserver;
use super::handlers::{decode_text, split_share_path};
use super::http::{RangeSelection, select_range};
use super::network::{LocalAddress, advertise_address, endpoint_for_address, is_temporary_ipv6};
use super::view::{SCRIPT, STYLE, URL_COMPONENT, attachment_disposition, fingerprint};
use super::*;
use crate::services::config::SharedPathKind;
use crate::services::locale::{LanguageCatalog, Locale};
use crate::tools::network::file_share::{
    Controller,
    model::{self, Endpoint, RuntimeConfig, Share, TransferKind, TransferState},
    path,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::net::IpAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn exchange(port: u16, request: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8_lossy(&response[..split]).into_owned();
    let status = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, head, response[split + 4..].to_vec())
}

struct TestConnection {
    stream: TcpStream,
    pending: Vec<u8>,
}

impl TestConnection {
    async fn connect(port: u16) -> Self {
        Self {
            stream: TcpStream::connect(("127.0.0.1", port)).await.unwrap(),
            pending: Vec::new(),
        }
    }

    async fn write(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).await.unwrap();
    }

    async fn response(&mut self) -> (u16, String, Vec<u8>) {
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(split) = self
                .pending
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
            {
                let head = std::str::from_utf8(&self.pending[..split]).unwrap();
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                let expected = split + 4 + length;
                while self.pending.len() < expected {
                    let count = self.stream.read(&mut chunk).await.unwrap();
                    assert!(count > 0);
                    self.pending.extend_from_slice(&chunk[..count]);
                }
                let response = self.pending.drain(..expected).collect::<Vec<_>>();
                let head = String::from_utf8_lossy(&response[..split]).into_owned();
                let status = head
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .parse()
                    .unwrap();
                return (status, head, response[split + 4..].to_vec());
            }
            if self.pending.len() >= HEADER_LIMIT {
                panic!("test response did not contain a header terminator");
            }
            let count = self.stream.read(&mut chunk).await.unwrap();
            assert!(count > 0);
            self.pending.extend_from_slice(&chunk[..count]);
        }
    }
}

async fn page(port: u16, target: &str) -> serde_json::Value {
    let encoded = utf8_percent_encode(target, NON_ALPHANUMERIC);
    let (status, _, body) = exchange(
        port,
        &format!(
            "GET /api/page?path={encoded} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 200);
    serde_json::from_slice(&body).unwrap()
}

fn page_content(value: &serde_json::Value) -> &str {
    value["content"].as_str().unwrap()
}

async fn fixture() -> (
    tempfile::TempDir,
    Controller,
    u16,
    tokio::task::JoinHandle<()>,
) {
    let (directory, controller, port, worker, _) = fixture_with_pool().await;
    (directory, controller, port, worker)
}

async fn fixture_with_pool() -> (
    tempfile::TempDir,
    Controller,
    u16,
    tokio::task::JoinHandle<()>,
    PoolObserver,
) {
    let directory = crate::services::path_service::test_dir();
    std::fs::write(directory.path().join("报告 一.txt"), b"hello world").unwrap();
    std::fs::write(
        directory.path().join("page.html"),
        b"<script>alert(1)</script>",
    )
    .unwrap();
    let root = path::canonical_selection(directory.path()).unwrap();
    let config = RuntimeConfig {
        port: free_port(),
        allow_external: false,
        trusted: Vec::new(),
        upload_enabled: false,
        upload_allowed: Vec::new(),
        upload_file_bytes: 1024 * 1024 * 1024,
        upload_concurrency: 3,
        log_limit: 200,
        shares: vec![Share {
            id: "shared".into(),
            name: "项目资料".into(),
            path: root,
            kind: SharedPathKind::Directory,
            upload_enabled: false,
            enabled: true,
        }],
    };
    let port = config.port;
    let controller = Controller::for_test(config);
    let (generation, config, stop) = controller.begin_start().unwrap();
    let bound = bind(&config).await.unwrap();
    let buffers = bound.buffers.observe();
    assert!(controller.mark_running(
        generation,
        bound.endpoints(),
        bound.candidate_endpoints(),
        bound.notice()
    ));
    let worker = controller.clone();
    let handle = tokio::spawn(async move { bound.run(worker, stop).await });
    (directory, controller, port, handle, buffers)
}

#[test]
fn advertised_endpoints_keep_multiple_lan_addresses_and_hide_public_ones_by_policy() {
    let endpoint = |value: &str| {
        let address = value.parse::<IpAddr>().unwrap();
        Endpoint {
            family: if address.is_ipv6() { "IPv6" } else { "IPv4" },
            url: format!("http://{address}/"),
            address,
        }
    };
    let ip = |value: &str| value.parse::<IpAddr>().unwrap();
    let candidates = vec![
        endpoint("127.0.0.1"),
        endpoint("192.168.1.20"),
        endpoint("10.0.0.5"),
        endpoint("203.0.113.4"),
        endpoint("::1"),
        endpoint("fd12::20"),
        endpoint("fe80::20"),
        endpoint("2001:db8::20"),
    ];
    let mut config =
        RuntimeConfig::from_settings(&crate::services::config::FileShareSettings::default());

    let local = filter_endpoints(&config, &candidates);
    assert!(local.iter().any(|item| item.address == ip("192.168.1.20")));
    assert!(local.iter().any(|item| item.address == ip("10.0.0.5")));
    assert!(local.iter().any(|item| item.address == ip("fd12::20")));
    assert!(!local.iter().any(|item| item.address == ip("fe80::20")));
    assert!(!local.iter().any(|item| item.address == ip("203.0.113.4")));
    assert!(!local.iter().any(|item| item.address == ip("2001:db8::20")));
    assert!(!local.iter().any(|item| item.address.is_loopback()));

    config.allow_external = true;
    let all = filter_endpoints(&config, &candidates);
    assert!(all.iter().any(|item| item.address == ip("203.0.113.4")));
    assert!(all.iter().any(|item| item.address == ip("2001:db8::20")));
    assert!(!all.iter().any(|item| item.address == ip("fe80::20")));
    assert_eq!(all.iter().filter(|item| item.address.is_ipv6()).count(), 2);
    assert_eq!(all.iter().filter(|item| item.address.is_ipv4()).count(), 3);
    assert_eq!(
        all.iter()
            .map(|item| item.address.to_string())
            .collect::<Vec<_>>(),
        [
            "192.168.1.20",
            "fd12::20",
            "10.0.0.5",
            "2001:db8::20",
            "203.0.113.4"
        ]
    );

    config.allow_external = false;
    let fallback = filter_endpoints(
        &config,
        &[
            endpoint("127.0.0.1"),
            endpoint("203.0.113.4"),
            endpoint("::1"),
            endpoint("2001:db8::20"),
        ],
    );
    assert_eq!(fallback.len(), 2);
    assert!(fallback.iter().all(|item| item.address.is_loopback()));

    let global = endpoint_for_address(
        8080,
        LocalAddress {
            address: ip("fd12::20"),
            scope_id: 0,
        },
    );
    assert_eq!(global.url, "http://[fd12::20]:8080/");
}

#[test]
fn advertised_addresses_skip_scope_only_ipv6_and_disabled_families() {
    let ip = |value: &str| value.parse::<IpAddr>().unwrap();
    assert!(advertise_address(ip("192.168.1.20"), true, true));
    assert!(advertise_address(ip("fd12::20"), true, true));
    assert!(!advertise_address(ip("fe80::20"), true, true));
    assert!(!advertise_address(ip("203.0.113.4"), false, true));
    assert!(!advertise_address(ip("fd12::20"), true, false));
    assert!(!advertise_address(ip("0.0.0.0"), true, true));
    assert!(!advertise_address(ip("ff02::1"), true, true));
}

#[test]
fn temporary_random_suffix_addresses_are_excluded_only_for_ipv6() {
    let ip = |value: &str| value.parse::<IpAddr>().unwrap();
    assert!(is_temporary_ipv6(
        ip("2409:8a04:5f12:39a0:b9d5:8b07:a628:dd23"),
        true
    ));
    assert!(!is_temporary_ipv6(
        ip("2409:8a04:5f12:39a0:defe:7ce8:203d:5a59"),
        false
    ));
    assert!(!is_temporary_ipv6(ip("192.168.1.20"), true));
}

#[test]
fn range_semantics_cover_open_suffix_empty_and_multiple_ranges() {
    assert!(matches!(select_range(None, 10), RangeSelection::Full));
    assert!(matches!(
        select_range(Some("bytes=2-5"), 10),
        RangeSelection::Partial(2, 5)
    ));
    assert!(matches!(
        select_range(Some("bytes=8-"), 10),
        RangeSelection::Partial(8, 9)
    ));
    assert!(matches!(
        select_range(Some("bytes=-3"), 10),
        RangeSelection::Partial(7, 9)
    ));
    assert!(matches!(
        select_range(Some("bytes=0-0"), 0),
        RangeSelection::Unsatisfiable
    ));
    assert!(matches!(
        select_range(Some("bytes=0-1,3-4"), 10),
        RangeSelection::Full
    ));
    assert!(matches!(
        select_range(Some("bytes=10-"), 10),
        RangeSelection::Unsatisfiable
    ));
}

#[test]
fn disposition_has_safe_ascii_and_rfc5987_unicode_values() {
    let value = attachment_disposition("报告 \"最终\"\r\n.txt");
    assert!(!value.contains('\r'));
    assert!(!value.contains('\n'));
    assert!(value.contains("filename=\""));
    assert!(value.contains("filename*=UTF-8''"));
    assert!(value.contains("%E6%8A%A5%E5%91%8A"));
}

#[test]
fn text_decoder_rejects_bad_encoding_and_accepts_utf16_bom() {
    assert_eq!(decode_text(b"hello").unwrap(), "hello");
    assert!(decode_text(&[0xc3, 0x28]).is_err());
    assert_eq!(decode_text(&[0xff, 0xfe, b'A', 0, b'B', 0]).unwrap(), "AB");
}

#[test]
fn path_segments_decode_once_and_reject_encoded_separators() {
    let (_, path) = split_share_path("id/a%20b").unwrap();
    assert_eq!(path, ["a b"]);
    let (_, path) = split_share_path("id/a%2520b").unwrap();
    assert_eq!(path, ["a%20b"]);
    assert!(split_share_path("id/a%2Fb").is_ok());
    assert!(
        path::resolve(
            std::path::Path::new("."),
            SharedPathKind::Directory,
            &split_share_path("id/a%2Fb").unwrap().1
        )
        .is_err()
    );
}

#[tokio::test]
async fn real_http_round_trip_serves_preview_head_and_single_ranges() {
    let (_directory, controller, port, worker) = fixture().await;
    let name = utf8_percent_encode("报告 一.txt", URL_COMPONENT).to_string();
    let (status, head, body) = exchange(
        port,
        &format!("GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains("Content-Disposition: inline;"));
    assert_eq!(body, b"hello world");
    let log = controller.request_log.snapshot(1);
    assert_eq!(log[0].share_id, "shared");
    assert_eq!(log[0].share_path, "报告 一.txt");

    let (status, head, body) = exchange(
        port,
        &format!(
            "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-4\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 206);
    assert!(head.contains("Content-Range: bytes 1-4/11"));
    assert_eq!(body, b"ello");

    let (status, head, body) = exchange(
        port,
        &format!(
            "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-4\r\nIf-Range: \"unverified\"\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 200);
    assert!(!head.contains("Content-Range:"));
    assert_eq!(body, b"hello world");

    let (status, head, body) = exchange(
        port,
        &format!("HEAD /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains("Content-Length: 11"));
    assert!(body.is_empty());

    let (status, head, body) = exchange(
        port,
        "HEAD /missing HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 404);
    assert!(head.contains("Content-Length: 9"));
    assert!(body.is_empty());

    let (status, head, _) = exchange(
        port,
        &format!(
            "GET /d/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=99-\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 416);
    assert!(head.contains("Content-Range: bytes */11"));

    let (status, _, _) = exchange(
        port,
        "GET /assets/app.ico HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nContent-Length: 1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 400);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn uploads_enforce_policy_headers_limits_and_allocate_names() {
    let (directory, controller, port, worker) = fixture().await;
    let origin = format!("http://127.0.0.1:{port}");
    let request = |name: &str, header: bool, request_origin: &str, body: &str| {
        format!(
            "POST /api/upload/shared/?name={name} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {request_origin}\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            if header {
                "X-Casurea-Upload: 1\r\n"
            } else {
                ""
            },
            body.len()
        )
    };

    let (status, _, _) = exchange(port, &request("report.txt", true, &origin, "hello")).await;
    assert_eq!(status, 403);
    assert!(!directory.path().join("report.txt").exists());

    assert!(controller.mutate(|config| {
        config.upload_enabled = true;
        config.upload_allowed = model::parse_upload_allowed("127.0.0.1").unwrap();
        config.upload_file_bytes = 5;
        config.shares[0].upload_enabled = true;
    }));
    let (status, _, body) = exchange(port, &request("report.txt", true, &origin, "hello")).await;
    assert_eq!(status, 201);
    let created: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(created["name"], "report.txt");
    assert_eq!(
        std::fs::read(directory.path().join("report.txt")).unwrap(),
        b"hello"
    );

    let (status, _, body) = exchange(port, &request("report.txt", true, &origin, "world")).await;
    assert_eq!(status, 201);
    let created: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let renamed = created["name"].as_str().unwrap();
    assert!(renamed.starts_with("report-"));
    assert!(renamed.ends_with(".txt"));
    assert_eq!(
        std::fs::read(directory.path().join("report.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(
        std::fs::read(directory.path().join(renamed)).unwrap(),
        b"world"
    );

    let child = directory.path().join("子目录");
    std::fs::create_dir(&child).unwrap();
    let child_request = format!(
        "POST /api/upload/shared/%E5%AD%90%E7%9B%AE%E5%BD%95/?name=child.txt HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Casurea-Upload: 1\r\nContent-Length: 5\r\nConnection: close\r\n\r\nchild"
    );
    let (status, _, body) = exchange(port, &child_request).await;
    assert_eq!(status, 201);
    let created: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(created["name"], "child.txt");
    assert_eq!(std::fs::read(child.join("child.txt")).unwrap(), b"child");

    let (status, _, _) = exchange(
        port,
        &request(
            "..%2Fcasurea-upload-escape-check.txt",
            true,
            &origin,
            "hello",
        ),
    )
    .await;
    assert_eq!(status, 400);
    let escaped_path = format!(
        "POST /api/upload/shared/..%2Fcasurea-upload-escape-check/?name=escape.txt HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Casurea-Upload: 1\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
    );
    let (status, _, _) = exchange(port, &escaped_path).await;
    assert_eq!(status, 400);
    assert!(
        !directory
            .path()
            .parent()
            .unwrap()
            .join("casurea-upload-escape-check")
            .exists()
    );
    assert!(
        !directory
            .path()
            .parent()
            .unwrap()
            .join("casurea-upload-escape-check.txt")
            .exists()
    );

    let (status, _, _) = exchange(port, &request("missing.txt", false, &origin, "x")).await;
    assert_eq!(status, 403);
    let (status, _, _) = exchange(
        port,
        &request("missing.txt", true, "http://example.invalid", "x"),
    )
    .await;
    assert_eq!(status, 403);
    let (status, _, _) = exchange(port, &request("large.txt", true, &origin, "123456")).await;
    assert_eq!(status, 413);

    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let partial = request("partial.txt", true, &origin, "12345");
    client
        .write_all(partial.trim_end_matches("45").as_bytes())
        .await
        .unwrap();
    client.shutdown().await.unwrap();
    let mut response = Vec::new();
    timeout(Duration::from_secs(3), client.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert!(response.is_empty());
    assert!(!directory.path().join("partial.txt").exists());
    assert_eq!(controller.activity.reserved_upload_bytes(), 0);
    assert_eq!(
        controller.request_log.snapshot(1)[0].outcome,
        super::super::request_log::RequestOutcome::Aborted
    );
    assert!(controller.activity.snapshot().0.iter().any(|transfer| {
        transfer.kind == TransferKind::Upload && transfer.state == TransferState::Disconnected
    }));

    assert!(controller.mutate(|config| {
        config.upload_allowed = model::parse_upload_allowed("10.0.0.0/8").unwrap();
    }));
    let (status, _, _) = exchange(port, &request("remote.txt", true, &origin, "x")).await;
    assert_eq!(status, 403);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn upload_concurrency_and_dynamic_revocation_clean_partial_files() {
    let (directory, controller, port, worker) = fixture().await;
    assert!(controller.mutate(|config| {
        config.upload_enabled = true;
        config.upload_allowed = model::parse_upload_allowed("127.0.0.1").unwrap();
        config.upload_concurrency = 1;
        config.upload_file_bytes = 1024;
        config.shares[0].upload_enabled = true;
    }));
    let origin = format!("http://127.0.0.1:{port}");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(
            format!(
                "POST /api/upload/shared/?name=slow.bin HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nX-Casurea-Upload: 1\r\nContent-Length: 100\r\n\r\npartial"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    timeout(Duration::from_secs(2), async {
        loop {
            if controller
                .activity
                .snapshot()
                .0
                .iter()
                .any(|transfer| transfer.kind == TransferKind::Upload)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();

    let busy = format!(
        "POST /api/upload/shared/?name=busy.txt HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nX-Casurea-Upload: 1\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
    );
    let (status, _, _) = exchange(port, &busy).await;
    assert_eq!(status, 503);

    assert!(controller.mutate(|config| config.upload_enabled = false));
    let mut tail = Vec::new();
    timeout(Duration::from_secs(2), stream.read_to_end(&mut tail))
        .await
        .unwrap()
        .unwrap();
    assert!(!directory.path().join("slow.bin").exists());
    let log = controller.request_log.snapshot(1);
    assert_eq!(log[0].share_path, "slow.bin");
    assert_eq!(
        log[0].outcome,
        super::super::request_log::RequestOutcome::Aborted
    );
    assert_eq!(controller.activity.reserved_upload_bytes(), 0);
    assert!(std::fs::read_dir(directory.path()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".casurea-upload-")
    }));
    assert!(controller.activity.snapshot().0.iter().any(|transfer| {
        transfer.kind == TransferKind::Upload && transfer.state == TransferState::Revoked
    }));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn large_files_pipeline_chunks_and_ranges_with_pooled_buffers() {
    let (directory, controller, port, worker, buffers) = fixture_with_pool().await;
    let length = STREAM_BUFFER_SIZE * 3 + 12_345;
    let data = (0..length)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(directory.path().join("large.bin"), &data).unwrap();

    let (status, head, body) = exchange(
        port,
        "GET /d/shared/large.bin HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains(&format!("Content-Length: {length}")));
    assert_eq!(body, data);

    let start = STREAM_BUFFER_SIZE - 128;
    let end = STREAM_BUFFER_SIZE * 2 + 4096;
    let (status, head, body) = exchange(
        port,
        &format!(
            "GET /d/shared/large.bin HTTP/1.1\r\nHost: localhost\r\nRange: bytes={start}-{end}\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 206);
    assert!(head.contains(&format!("Content-Range: bytes {start}-{end}/{length}")));
    assert_eq!(body, data[start..=end]);
    assert!(matches!(
        buffers.retained_buffers(),
        Some(1..=STREAM_BUFFER_POOL_LIMIT)
    ));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buffers.retained_buffers(), None);
}

#[tokio::test]
async fn keep_alive_reuses_a_pipelined_connection_until_close() {
    let (_directory, controller, port, worker) = fixture().await;
    let mut connection = TestConnection::connect(port).await;
    connection
        .write(
            b"GET /assets/file-share.css HTTP/1.1\r\nHost: localhost\r\n\r\n\
              GET /assets/app.ico HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;

    let (status, head, body) = connection.response().await;
    assert_eq!(status, 200);
    assert!(head.contains("Connection: keep-alive"));
    assert!(!body.is_empty());

    let (status, head, body) = connection.response().await;
    assert_eq!(status, 200);
    assert!(head.contains("Connection: close"));
    assert!(!body.is_empty());

    let mut byte = [0u8; 1];
    assert_eq!(connection.stream.read(&mut byte).await.unwrap(), 0);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn browser_pages_escape_names_and_active_content_only_downloads() {
    let (directory, controller, port, worker) = fixture().await;
    std::fs::write(directory.path().join("song.mp3"), b"mp3").unwrap();
    std::fs::write(directory.path().join("album.flac"), b"flac").unwrap();
    std::fs::write(directory.path().join("clip.mp4"), b"mp4").unwrap();
    let directory_data = page(port, "/view/shared/?size=200").await;
    let content = page_content(&directory_data);
    assert!(content.contains("%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt"));
    assert!(!content.contains("<script>alert(1)</script>"));

    let (status, head, body) = exchange(
        port,
        "GET /view/shared/ HTTP/1.1\r\nHost: localhost\r\nAccept-Language: en-US\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains("Cache-Control: no-cache"));
    let shell = String::from_utf8(body).unwrap();
    assert!(shell.contains("<html lang=\"en-US\" data-theme=\"light\">"));
    assert!(shell.contains("File sharing"));
    let version = env!("CTS_VERSION");
    assert!(shell.contains(&format!(
        "/assets/file-share.css?v={version}-{}",
        fingerprint(STYLE.as_bytes())
    )));
    assert!(shell.contains(&format!(
        "/assets/file-share.js?v={version}-{}",
        fingerprint(SCRIPT.as_bytes())
    )));
    assert!(shell.contains(&format!(
        "/assets/app-mark.png?v={version}-{}",
        fingerprint(APP_MARK)
    )));
    assert!(shell.contains(&format!(
        "/assets/app.ico?v={version}-{}",
        fingerprint(APP_ICON)
    )));
    assert!(shell.contains("id=\"theme-select\""));
    assert!(shell.contains("class=\"select-control\""));
    assert!(shell.contains("class=\"select-chevron\""));
    assert!(shell.contains(
        "id=\"pure-black\" class=\"switch-input\" type=\"checkbox\" role=\"switch\" checked"
    ));
    assert!(!shell.contains("class=\"top-title\""));
    assert!(shell.contains(&format!("<span class=\"version\">v{version}</span>")));
    assert_eq!(shell.matches("<script").count(), 1);
    assert_eq!(shell.matches("<link rel=\"stylesheet\"").count(), 1);
    assert!(!shell.contains("fonts.googleapis"));

    for (name, mime) in [("song.mp3", "audio/mpeg"), ("album.flac", "audio/flac")] {
        let data = page(port, &format!("/view/shared/{name}")).await;
        assert_eq!(data["title"], name);
        let content = page_content(&data);
        assert!(content.contains("<audio controls"));
        assert!(content.contains(&format!("<span aria-current=\"page\">{name}</span>")));
        assert!(!content.contains("Audio preview"));

        let (status, head, _) = exchange(
            port,
            &format!(
                "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains(&format!("Content-Type: {mime}")));
        assert!(head.contains("Content-Disposition: inline;"));
    }
    let video = page(port, "/view/shared/clip.mp4").await;
    let content = page_content(&video);
    assert!(content.contains("<video controls"));
    assert!(content.contains("<span aria-current=\"page\">clip.mp4</span>"));
    assert!(!content.contains("Video preview"));

    let (status, head, body) = exchange(
        port,
        "GET /s/shared/page.html HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains("Content-Disposition: attachment;"));
    assert_eq!(body, b"<script>alert(1)</script>");

    let (status, _, _) = exchange(
        port,
        "GET /s/shared/%2e%2e/page.html HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 404);

    let (status, _, body) = exchange(
        port,
        "GET /api/heartbeat?id=visitor-12345678 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body, b"ok");
    assert_eq!(controller.activity.snapshot().1, 1);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn upload_entry_is_rendered_only_for_the_current_authorized_peer() {
    let (directory, controller, port, worker) = fixture().await;
    let data = page(port, "/view/shared/").await;
    assert!(!page_content(&data).contains("upload-panel"));

    assert!(controller.mutate(|config| {
        config.upload_enabled = true;
        config.upload_allowed = model::parse_upload_allowed("127.0.0.0/8").unwrap();
        config.shares[0].upload_enabled = true;
    }));
    let data = page(port, "/view/shared/").await;
    let content = page_content(&data);
    assert!(content.contains("upload-panel"));
    assert!(content.contains("data-upload-url=\"/api/upload/shared/\""));
    assert!(content.contains("id=\"upload-select\""));
    assert!(content.contains("id=\"upload-cancel\""));
    assert!(content.contains("id=\"upload-status\""));
    let upload = content.find("upload-panel").unwrap();
    let listing = content.find("class=\"listing\"").unwrap();
    assert!(upload < listing, "上传区域应位于文件列表上方");

    std::fs::create_dir(directory.path().join("empty")).unwrap();
    let data = page(port, "/view/shared/empty/").await;
    let content = page_content(&data);
    let upload = content.find("upload-panel").unwrap();
    let empty = content.find("class=\"empty\"").unwrap();
    assert!(upload < empty, "空目录的上传区域应位于空状态上方");
    assert!(content.contains("<a class=\"file-name\" href=\"/view/shared/\">上一级</a>"));
    assert!(
        content.find(">上一级</a>").unwrap() < empty,
        "空目录仍应显示上一级入口"
    );

    assert!(controller.mutate(|config| {
        config.upload_allowed = model::parse_upload_allowed("10.0.0.0/8").unwrap();
    }));
    let data = page(port, "/view/shared/").await;
    assert!(!page_content(&data).contains("upload-panel"));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn web_pages_use_external_packs_loaded_by_the_application() {
    let (_directory, controller, port, worker) = fixture().await;
    let (_locale_directory, paths) = crate::services::path_service::fixture();
    std::fs::write(
        paths.locales.join("web.toml"),
        "[meta]\nlocale = 'qaa-x-1'\nname = 'Web custom'\nschema_version = 1\naliases = ['qaa-x-web']\n[share]\nweb_home_title = 'External file sharing'\n",
    )
    .unwrap();
    let (locale, warnings) = Locale::load(&paths, "qaa-x-1");
    assert!(warnings.is_empty(), "{warnings:?}");
    controller.set_language(LanguageCatalog::from_locale(&locale));

    let (status, _, body) = exchange(
        port,
        "GET /view/shared/ HTTP/1.1\r\nHost: localhost\r\nAccept-Language: qaa-x-web\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let shell = String::from_utf8(body).unwrap();
    assert!(shell.contains(&format!(
        "<html lang=\"{}\" data-theme=\"light\">",
        locale.code()
    )));
    assert!(shell.contains("External file sharing"));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn directory_pages_reach_every_entry_with_the_compact_neutral_layout() {
    let (directory, controller, port, worker) = fixture().await;
    for index in 0..205 {
        std::fs::write(directory.path().join(format!("entry-{index:03}.txt")), b"x").unwrap();
    }

    let data = page(port, "/view/shared/").await;
    let first = page_content(&data);
    assert!(first.contains("entry-000.txt"));
    assert!(!first.contains("entry-204.txt"));
    assert!(first.contains("<a class=\"file-name\" href=\"/\">上一级</a>"));
    assert!(first.contains("?page=2"));
    assert!(first.contains("class=\"mobile-meta\""));
    assert!(!first.contains("class=\"lede\""));
    assert!(first.contains("data-page-size"));
    assert!(first.contains("class=\"page-size-control\""));
    assert!(first.contains("<option value=\"50\" selected>50</option>"));
    assert!(first.contains("class=\"page-jump\""));
    assert!(first.contains("type=\"number\" name=\"page\" min=\"1\" max=\"5\" value=\"1\""));

    let data = page(port, "/view/shared/?page=2&size=200").await;
    let second = page_content(&data);
    assert!(second.contains("entry-204.txt"));
    assert!(!second.contains("entry-000.txt"));
    assert!(second.contains("?page=1"));

    let data = page(port, "/view/shared/?page=999&size=200").await;
    assert!(page_content(&data).contains("entry-204.txt"));

    let data = page(port, "/view/shared/?size=20").await;
    let smaller = page_content(&data);
    assert!(smaller.contains("entry-019.txt"));
    assert!(!smaller.contains("entry-020.txt"));
    assert!(smaller.contains("<option value=\"20\" selected>20</option>"));
    assert!(smaller.contains("?page=2&amp;size=20"));

    let (status, _, body) = exchange(
        port,
        "GET /assets/file-share.css HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let style = String::from_utf8(body).unwrap();
    assert!(style.contains("--canvas:#fff"));
    assert!(style.contains("--ink:#202020"));
    assert!(style.contains(":root[data-theme=dark]"));
    assert!(style.contains(":root[data-theme=black]"));
    assert!(style.contains("overflow-wrap:anywhere"));
    assert!(style.contains(".topbar-inner{min-height:50px;width:85%"));
    assert!(style.contains("main{width:85%"));
    assert!(style.contains(".site-footer{width:85%"));
    assert!(style.contains(".topbar-inner,main,.site-footer{width:calc(100% - 24px)}"));
    assert!(style.contains("appearance:none"));
    assert!(style.contains("button{appearance:none"));
    assert!(style.contains(".page-size select{appearance:none"));
    assert!(style.contains(".switch-input:checked+.switch-track"));
    assert!(style.contains(".switch-input:focus-visible+.switch-track"));
    assert!(style.contains(".sort-link"));
    assert!(style.contains(".search-form"));
    assert!(style.contains("@media(max-width:640px){.sort-link{display:none}"));
    assert!(style.contains(".search-form{flex:1 1 100%;max-width:none;order:-1}"));
    assert!(style.contains(
        ".search-control input[type=search]{height:38px;padding:0 42px 0 11px;border-radius:4px;background:var(--canvas);font-size:14px}"
    ));
    assert!(style.contains(".search-control input[type=search]::-webkit-search-cancel-button"));
    assert!(style.contains(".search-submit{width:38px;height:38px}"));
    assert!(style.contains(".search-clear{height:38px;min-width:38px;padding:0 12px}"));
    assert!(style.contains(".listing+.empty{border-top:1px solid var(--divider)}"));
    assert!(style.contains("[hidden]{display:none!important}"));
    assert!(style.contains(".upload-panel{margin-bottom:10px}"));
    assert!(style.contains(".upload-status:empty{display:none}"));
    assert!(style.contains(".upload-actions .button{height:30px;padding:0 10px}"));
    assert!(style.contains(
        ".upload-row{display:grid;grid-template-columns:minmax(0,1fr) 140px minmax(84px,160px)"
    ));
    assert!(style.contains(
        ".upload-row-state{color:var(--secondary);white-space:normal;text-align:right;overflow-wrap:anywhere}"
    ));
    assert!(
        style.contains(
            ".upload-row-state{white-space:normal;text-align:right;overflow-wrap:anywhere}"
        )
    );
    assert!(style.contains("prefers-reduced-motion"));
    assert!(!style.contains(".select-control::after"));
    assert!(!style.contains("#146c4c"));
    assert!(!style.contains("#65c59a"));
    assert!(!style.contains("fonts.googleapis"));

    let (status, head, body) = exchange(
        port,
        "GET /assets/file-share.js HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert!(head.contains("immutable"));
    let script = String::from_utf8(body).unwrap();
    assert!(script.contains("casurea.file-share.theme"));
    assert!(script.contains("prefers-color-scheme: dark"));
    assert!(script.contains("\"/api/page?path=\""));
    assert!(script.contains("localStorage.setItem"));
    assert!(!script.contains("pureBlack.disabled"));
    assert!(script.contains("popstate"));
    assert!(script.contains("item.name.textContent=name"));
    assert!(script.contains("uploadStatus(item,panel.dataset.completed,100)"));

    for asset in ["app-mark.png", "app.ico"] {
        let (status, head, body) = exchange(
            port,
            &format!(
                "GET /assets/{asset} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains("immutable"));
        assert!(!body.is_empty());
    }

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn request_log_captures_business_requests_and_clear_only_resets_current_memory() {
    let (_directory, controller, port, worker) = fixture().await;
    let (status, _, _) = exchange(
        port,
        "GET /view/shared/?q=hello HTTP/1.1\r\nHost: localhost\r\nUser-Agent: fixture-agent\r\nReferer: http://example.test/\r\nAccept-Language: zh-CN\r\nCookie: secret=1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let rows = controller.request_log.snapshot(200);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.method, "GET");
    assert_eq!(row.target, "/view/shared/?q=hello");
    assert_eq!(row.status, 200);
    assert_eq!(row.source_ip, "127.0.0.1");
    assert_eq!(row.user_agent, "fixture-agent");
    assert_eq!(row.share_id, "shared");
    assert_eq!(row.response_content_type, "text/html; charset=utf-8");
    assert!(row.response_content_length > 0);
    assert!(row.headers.iter().any(|header| header.name == "user-agent"));
    assert!(!row.headers.iter().any(|header| header.name == "cookie"));

    let (status, _, _) = exchange(
        port,
        "GET /api/heartbeat?id=test-visitor-1234 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let (status, _, _) = exchange(
        port,
        "GET /assets/file-share.css HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(controller.request_log.snapshot(200).len(), 1);

    let (status, _, _) = exchange(
        port,
        "DELETE /view/shared/ HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 405);
    let rows = controller.request_log.snapshot(200);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].method, "DELETE");
    assert_eq!(rows[0].status, 405);
    assert_eq!(rows[0].error, "method_not_allowed");

    let (status, _, _) = exchange(port, "BROKEN\r\n\r\n").await;
    assert_eq!(status, 400);
    let rows = controller.request_log.snapshot(200);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].method, "");
    assert_eq!(rows[0].status, 400);
    assert_eq!(rows[0].error, "malformed_request");

    controller.request_log.clear();
    assert!(controller.request_log.snapshot(1000).is_empty());
    let (status, _, _) = exchange(
        port,
        "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(controller.request_log.snapshot(1000).len(), 1);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn directory_pages_sort_by_name_size_and_modified_in_both_directions() {
    let (directory, controller, port, worker) = fixture().await;
    let file = |name: &str, bytes: &[u8], modified: u64| {
        let path = directory.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(modified))
            .unwrap();
    };
    file("sort-a.txt", b"1", 1_700_000_300);
    file("sort-b.txt", b"123", 1_700_000_100);
    file("sort-c.txt", b"12", 1_700_000_200);
    std::fs::create_dir(directory.path().join("z-folder")).unwrap();
    let position = |content: &str, name: &str| {
        content
            .find(&format!(">{name}</a>"))
            .unwrap_or_else(|| panic!("页面应包含 {name}"))
    };
    let assert_order = |content: &str, names: &[&str]| {
        let positions = names
            .iter()
            .map(|name| position(content, name))
            .collect::<Vec<_>>();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "排序结果不符合预期: {names:?}"
        );
    };

    let data = page(port, "/view/shared/?sort=name&dir=asc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-a.txt", "sort-b.txt", "sort-c.txt"],
    );
    let data = page(port, "/view/shared/?sort=name&dir=desc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-c.txt", "sort-b.txt", "sort-a.txt"],
    );

    let data = page(port, "/view/shared/?sort=size&dir=asc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-a.txt", "sort-c.txt", "sort-b.txt"],
    );
    let data = page(port, "/view/shared/?sort=size&dir=desc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-b.txt", "sort-c.txt", "sort-a.txt"],
    );

    let data = page(port, "/view/shared/?sort=modified&dir=asc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-b.txt", "sort-c.txt", "sort-a.txt"],
    );
    let data = page(port, "/view/shared/?sort=modified&dir=desc&size=20").await;
    let content = page_content(&data);
    assert_order(
        content,
        &["z-folder", "sort-a.txt", "sort-c.txt", "sort-b.txt"],
    );
    assert!(content.contains("aria-sort=\"descending\""));
    assert!(content.contains("sort-mobile"));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn directory_search_filters_the_current_folder_and_keeps_sort_and_paging_state() {
    let (directory, controller, port, worker) = fixture().await;
    std::fs::write(directory.path().join("alpha report.txt"), b"a").unwrap();
    std::fs::write(directory.path().join("beta.txt"), b"bb").unwrap();
    for index in 0..41 {
        std::fs::write(
            directory.path().join(format!("match-{index:02}.txt")),
            vec![b'x'; index + 1],
        )
        .unwrap();
    }

    let data = page(
        port,
        "/view/shared/?q=alpha+report&sort=size&dir=desc&size=20",
    )
    .await;
    let content = page_content(&data);
    assert!(content.contains("alpha report.txt"));
    assert!(!content.contains(">beta.txt</a>"));
    assert!(content.contains("value=\"alpha report\""));
    assert!(content.contains("name=\"sort\" value=\"size\""));
    assert!(content.contains("name=\"dir\" value=\"desc\""));
    assert!(content.contains("sort=size&amp;dir=desc&amp;q=alpha%20report"));
    assert!(content.contains("search-clear"));

    let data = page(
        port,
        "/view/shared/?q=match-&sort=size&dir=desc&size=20&page=2",
    )
    .await;
    let content = page_content(&data);
    assert!(content.contains("match-20.txt"));
    assert!(!content.contains("match-40.txt"));
    assert!(content.contains("?page=1&amp;size=20&amp;sort=size&amp;dir=desc&amp;q=match-"));
    assert!(content.contains("?page=3&amp;size=20&amp;sort=size&amp;dir=desc&amp;q=match-"));

    let data = page(port, "/view/shared/?q=MISSING").await;
    let content = page_content(&data);
    assert!(content.contains("当前文件夹没有匹配项"));
    assert!(content.contains("value=\"MISSING\""));
    assert!(content.contains("search-clear"));
    assert!(content.contains("<a class=\"file-name\" href=\"/\">上一级</a>"));
    assert!(!content.contains(">beta.txt</a>"));

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn directory_pages_keep_parent_entry_at_share_root_and_in_empty_or_unmatched_folders() {
    let (directory, controller, port, worker) = fixture().await;
    std::fs::create_dir_all(directory.path().join("nested/empty")).unwrap();

    let root = page(port, "/view/shared/").await;
    let content = page_content(&root);
    assert!(content.contains("<a class=\"file-name\" href=\"/\">上一级</a>"));

    let nested = page(port, "/view/shared/nested/").await;
    let content = page_content(&nested);
    assert!(content.contains("<a class=\"file-name\" href=\"/view/shared/\">上一级</a>"));

    let empty = page(port, "/view/shared/nested/empty/").await;
    let content = page_content(&empty);
    assert!(content.contains("<a class=\"file-name\" href=\"/view/shared/nested/\">上一级</a>"));
    assert!(content.contains("此文件夹为空"));
    assert!(content.contains("</tbody></table><div class=\"empty\">"));
    assert!(content.find(">上一级</a>").unwrap() < content.find("此文件夹为空").unwrap());

    let unmatched = page(port, "/view/shared/nested/?q=missing").await;
    let content = page_content(&unmatched);
    assert!(content.contains("<a class=\"file-name\" href=\"/view/shared/\">上一级</a>"));
    assert!(content.contains("当前文件夹没有匹配项"));
    assert!(content.find(">上一级</a>").unwrap() < content.find("当前文件夹没有匹配项").unwrap());

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn disabled_share_disappears_from_web_and_rejects_existing_routes() {
    let (directory, controller, port, worker) = fixture().await;
    assert!(page_content(&page(port, "/").await).contains("项目资料"));

    assert!(controller.mutate(|config| config.shares[0].enabled = false));
    let home = page(port, "/").await;
    let content = page_content(&home);
    assert!(!content.contains("项目资料"));
    assert!(content.contains("暂无可访问的共享项"));

    let encoded = utf8_percent_encode("/view/shared/", NON_ALPHANUMERIC);
    let (status, _, _) = exchange(
        port,
        &format!(
            "GET /api/page?path={encoded} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert_eq!(status, 404);
    for target in [
        "/s/shared/%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt",
        "/d/shared/%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt",
    ] {
        let (status, _, _) = exchange(
            port,
            &format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert_eq!(status, 404);
    }

    assert!(controller.mutate(|config| config.shares[0].enabled = true));
    let data = page(port, "/view/shared/").await;
    assert!(page_content(&data).contains("报告 一.txt"));
    assert!(directory.path().is_dir());

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn spa_data_routes_keep_long_names_and_reject_invalid_paths() {
    let (directory, controller, port, worker) = fixture().await;
    let folder = "长".repeat(24);
    let name = format!("{}.txt", "long-name-".repeat(14));
    std::fs::create_dir(directory.path().join(&folder)).unwrap();
    std::fs::write(directory.path().join(&folder).join(&name), b"long path").unwrap();

    let target = format!("/view/shared/{folder}/{name}");
    let data = page(port, &target).await;
    assert_eq!(data["title"].as_str(), Some(name.as_str()));
    let content = page_content(&data);
    assert!(content.contains(&folder));
    assert!(content.contains(&name));
    assert!(content.contains(&format!("<span aria-current=\"page\">{name}</span>")));
    assert_eq!(page(port, "/").await["title"].as_str(), Some("文件共享"));

    let (status, _, _) = exchange(
        port,
        "GET /api/page HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 400);
    let (status, _, _) = exchange(
        port,
        "GET /api/page?path=%2Foutside HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 404);
    let (status, _, _) = exchange(
        port,
        "GET /api/page?path=%2Fview%2Fshared%2F%252e%252e%2Fx HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert_eq!(status, 404);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn stop_cancels_a_blocked_download_and_releases_the_port() {
    let (directory, controller, port, worker, buffers) = fixture_with_pool().await;
    std::fs::File::create(directory.path().join("large.bin"))
        .unwrap()
        .set_len(16 * 1024 * 1024)
        .unwrap();
    let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    client
        .write_all(
            b"GET /d/shared/large.bin HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    let mut response = Vec::with_capacity(512);
    while !response.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8; 1];
        client.read_exact(&mut byte).await.unwrap();
        response.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&response).contains("Content-Length: 16777216"));
    assert_eq!(controller.activity.active_transfers(), 1);

    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
    drop(client);
    assert_eq!(controller.activity.active_transfers(), 0);
    assert_eq!(controller.activity.snapshot().1, 0);
    assert_eq!(buffers.retained_buffers(), None);
    std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
}

#[tokio::test]
async fn busy_port_and_ipv6_loopback_release_both_listeners() {
    let (_directory, controller, port, worker) = fixture().await;
    let config = controller.config();
    let error = bind(&config).await.err().unwrap();
    assert!(matches!(
        error.key,
        "share.error_port_busy" | "share.error_permission"
    ));
    if controller.lock().notice.is_none() {
        println!("file_share_ipv6_loopback port={port}");
        let mut stream = TcpStream::connect(("::1", port)).await.unwrap();
        stream
            .write_all(
                b"HEAD /d/shared/page.html HTTP/1.1\r\nHost: [::1]\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = String::new();
        timeout(Duration::from_secs(3), stream.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(response.ends_with("\r\n\r\n"));
        assert_eq!(controller.request_log.snapshot(1)[0].source_ip, "::1");
    }
    controller.stop();
    timeout(Duration::from_secs(3), worker)
        .await
        .unwrap()
        .unwrap();
    drop(bind(&config).await.unwrap());
}

#[tokio::test]
#[ignore = "单独观测当前进程内存，使用 --ignored --nocapture --test-threads=1 运行"]
async fn observe_memory_across_repeated_range_downloads_and_stops() {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, get_current_pid};

    fn sample(system: &mut System, pid: sysinfo::Pid, cycle: usize, phase: &str) {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let process = system.process(pid).unwrap();
        // sysinfo 0.40.5 的 Windows 实现分别读取 WorkingSetSize 和 PrivateUsage
        #[cfg(windows)]
        let (memory_name, virtual_name) = ("working_set_bytes", "private_bytes");
        #[cfg(not(windows))]
        let (memory_name, virtual_name) = ("resident_bytes", "virtual_memory_bytes");
        println!(
            "file_share_memory cycle={cycle} phase={phase} {memory_name}={} {virtual_name}={}",
            process.memory(),
            process.virtual_memory()
        );
    }

    let mut system = System::new().unwrap();
    let pid = get_current_pid().unwrap();
    let (_directory, paths) = crate::services::path_service::fixture();
    let shared = paths.work.join("shared");
    std::fs::create_dir(&shared).unwrap();
    let root = path::canonical_selection(&shared).unwrap();
    let file = std::fs::File::create(root.join("clip.mp4")).unwrap();
    file.set_len(32 * 1024 * 1024).unwrap();
    drop(file);
    let port = free_port();
    let mut config =
        RuntimeConfig::from_settings(&crate::services::config::FileShareSettings::default());
    config.port = port;
    config.shares.push(Share {
        id: "shared".into(),
        name: "内存观测".into(),
        path: root.clone(),
        kind: SharedPathKind::Directory,
        upload_enabled: false,
        enabled: true,
    });
    let mut controller = Controller::for_test(config);
    controller.request_log = super::super::request_log::RequestLog::new(paths.clone());
    let mut recorded_ids = Vec::new();
    for cycle in 1..=3 {
        sample(&mut system, pid, cycle, "before_start");
        let (generation, config, stop) = controller.begin_start().unwrap();
        let bound = bind(&config).await.unwrap();
        let buffers = bound.buffers.observe();
        assert!(controller.mark_running(
            generation,
            bound.endpoints(),
            bound.candidate_endpoints(),
            bound.notice()
        ));
        let worker = controller.clone();
        let worker = tokio::spawn(async move { bound.run(worker, stop).await });

        // 按视频拖动进度的方式跨缓冲边界请求一段内容，无需解码媒体
        let start = STREAM_BUFFER_SIZE - 128;
        let end = STREAM_BUFFER_SIZE + 64 * 1024;
        let (status, head, body) = exchange(
            port,
            &format!(
                "GET /s/shared/clip.mp4 HTTP/1.1\r\nHost: localhost\r\nRange: bytes={start}-{end}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 206);
        assert!(head.contains("Content-Type: video/mp4"));
        assert_eq!(body.len(), end - start + 1);
        assert!(body.iter().all(|byte| *byte == 0));
        drop(body);
        recorded_ids.push(controller.request_log.snapshot(1)[0].request_id.clone());

        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(
                b"GET /d/shared/clip.mp4 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut received = [0u8; 1024];
        timeout(Duration::from_secs(3), client.read_exact(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(controller.activity.active_transfers(), 1);
        assert!(buffers.retained_buffers().is_some());
        sample(&mut system, pid, cycle, "streaming");

        controller.stop();
        timeout(Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap();
        drop(client);
        assert_eq!(buffers.retained_buffers(), None);
        assert_eq!(controller.activity.active_transfers(), 0);
        assert_eq!(controller.lock().status, model::ServiceStatus::Stopped);
        assert_eq!(controller.config().shares[0].path, root);
        let logs = controller.request_log.snapshot(1000);
        for id in &recorded_ids {
            assert!(logs.iter().any(|entry| &entry.request_id == id));
        }
        let persisted = std::fs::read_dir(&paths.file_share_logs)
            .unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect::<String>();
        for id in &recorded_ids {
            assert!(persisted.contains(id));
        }
        drop(logs);
        drop(persisted);
        // 重新绑定同一端口，同时验证 IPv4 / IPv6 监听器均已交还
        drop(bind(&controller.config()).await.unwrap());
        tokio::time::sleep(Duration::from_millis(100)).await;
        sample(&mut system, pid, cycle, "after_stop");
    }
}
