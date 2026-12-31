use super::{assemble::validate_url, model::*};
use bytes::Bytes;
use flate2::read::{MultiGzDecoder, ZlibDecoder};
use reqwest::{
    Client, Method, Url,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use std::{
    future::Future,
    io::{Cursor, Read},
    time::{Duration, Instant},
};

fn failure(field: &str, detail: &str) -> ApiError {
    ApiError::new("network", field, detail)
}

fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn client(timeout_ms: u64) -> Result<Client> {
    #[expect(deprecated, reason = "沿用工程的 ring TLS 提供者")]
    let provider = rustls::crypto::ring::default_provider();
    let _ = provider.install_default();
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_millis(timeout_ms))
        .no_proxy()
        .no_gzip()
        .no_deflate()
        .no_brotli()
        .no_zstd()
        .pool_max_idle_per_host(0)
        .tls_sslkeylogfile(false)
        .build()
        .map_err(|_| failure("api.error_client", "api.error_client_create"))
}

async fn checked<F, T>(
    future: F,
    deadline: Instant,
    check: &(impl Fn() -> Result<()> + Sync),
) -> Result<T>
where
    F: Future<Output = std::result::Result<T, reqwest::Error>>,
{
    tokio::pin!(future);
    loop {
        check()?;
        if Instant::now() >= deadline {
            return Err(ApiError::new("timeout", "api.request", "api.error_timeout"));
        }
        tokio::select! {
            value = &mut future => return value.map_err(|error| {
                let code = if error.is_timeout() { "timeout" } else { "network" };
                let detail = if error.is_timeout() {
                    "api.error_timeout"
                } else if error.is_connect() {
                    "api.error_connect_failed"
                } else {
                    "api.error_transport_failed"
                };
                ApiError::new(
                    code,
                    "api.request",
                    detail,
                )
            }),
            _ = tokio::time::sleep(Duration::from_millis(15)) => {}
        }
    }
}

fn response_headers(headers: &HeaderMap) -> Vec<Pair> {
    let mut output = Vec::new();
    for name in headers.keys() {
        for value in headers.get_all(name) {
            output.push(Pair::new(
                name.as_str(),
                String::from_utf8_lossy(value.as_bytes()),
            ));
        }
    }
    output
}

fn strip_body(headers: &mut Vec<EffectiveHeader>, body: &mut Bytes) {
    *body = Bytes::new();
    headers.retain(|header| {
        !matches!(
            header.name.to_ascii_lowercase().as_str(),
            "content-type"
                | "content-length"
                | "content-encoding"
                | "content-language"
                | "content-location"
                | "digest"
                | "transfer-encoding"
        )
    });
}

fn header_map(headers: &[EffectiveHeader]) -> Result<HeaderMap> {
    let mut output = HeaderMap::new();
    for header in headers {
        let name = HeaderName::from_bytes(header.name.as_bytes())
            .map_err(|_| failure("Headers", "api.error_header_name"))?;
        let value = HeaderValue::from_str(&header.value)
            .map_err(|_| failure("Headers", "api.error_header_value_invalid"))?;
        output
            .try_append(name, value)
            .map_err(|_| failure("Headers", "api.error_header_name"))?;
    }
    Ok(output)
}

pub fn execute(prepared: Prepared, check: impl Fn() -> Result<()> + Send + Sync) -> Response {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            return Response {
                error: Some(failure("api.error_runtime", "api.error_runtime_create")),
                ..Response::default()
            };
        }
    };
    let started = Instant::now();
    let deadline = started + Duration::from_millis(prepared.settings.timeout_ms);
    let mut response = runtime.block_on(async { run(prepared, deadline, &check).await });
    response.elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    response
}

async fn run(
    prepared: Prepared,
    deadline: Instant,
    check: &(impl Fn() -> Result<()> + Sync),
) -> Response {
    let mut response = Response::default();
    let method = match Method::from_bytes(prepared.method.as_bytes()) {
        Ok(method) => method,
        Err(_) => {
            response.error = Some(failure("api.method", "api.error_method_invalid"));
            return response;
        }
    };
    let client = match client(prepared.settings.timeout_ms) {
        Ok(client) => client,
        Err(error) => {
            response.error = Some(error);
            return response;
        }
    };
    let mut current_method = method;
    let mut current_url = match Url::parse(&prepared.url) {
        Ok(url) => url,
        Err(_) => {
            response.error = Some(failure("URL", "api.error_url_invalid"));
            return response;
        }
    };
    let mut current_headers = prepared.headers;
    let mut current_body = prepared.body;
    let mut hops = 0usize;

    let outcome = async {
        loop {
            check()?;
            let headers = header_map(&current_headers)?;
            let request = client
                .request(current_method.clone(), current_url.clone())
                .headers(headers)
                .body(current_body.clone());
            let mut incoming = checked(request.send(), deadline, check).await?;
            response.status = incoming.status().as_u16();
            response.version = format!("{:?}", incoming.version());
            response.headers = response_headers(incoming.headers());

            if matches!(response.status, 301 | 302 | 303 | 307 | 308)
                && let Some(location) = incoming.headers().get("location")
            {
                let location = location
                    .to_str()
                    .map_err(|_| failure("api.error_redirect", "api.error_location_text"))?;
                let target = current_url
                    .join(location)
                    .map_err(|_| failure("api.error_redirect", "api.error_location_url"))?;
                let target = validate_url(target.as_str(), false)?;
                if hops == 10 {
                    return Err(ApiError::new(
                        "redirect",
                        "api.error_redirect",
                        "api.error_redirect_limit",
                    )
                    .with("max", 10));
                }
                if current_url.scheme() == "https" && target.scheme() == "http" {
                    return Err(ApiError::new(
                        "downgrade",
                        "api.error_redirect",
                        "api.error_downgrade",
                    ));
                }
                if !same_origin(&current_url, &target) {
                    current_headers.retain(|header| !header.sensitive);
                }
                if response.status == 303 && current_method != Method::HEAD
                    || matches!(response.status, 301 | 302) && current_method == Method::POST
                {
                    current_method = Method::GET;
                    strip_body(&mut current_headers, &mut current_body);
                }
                current_url = target;
                hops += 1;
                continue;
            }

            if current_method == Method::HEAD {
                response.complete = true;
                response.decoded_bytes = Some(0);
                return Ok(());
            }

            let mut encoded = Vec::new();
            while let Some(chunk) = match checked(incoming.chunk(), deadline, check).await {
                Ok(chunk) => chunk,
                Err(error) => {
                    response.body = encoded;
                    return Err(error);
                }
            } {
                response.received_bytes =
                    response.received_bytes.saturating_add(chunk.len() as u64);
                let remaining = prepared
                    .settings
                    .response_limit
                    .saturating_sub(encoded.len() as u64);
                let take = chunk.len().min(remaining as usize);
                encoded.extend_from_slice(&chunk[..take]);
                if take < chunk.len() {
                    response.body = encoded;
                    return Err(ApiError::new(
                        "limit",
                        "api.response",
                        "api.error_response_too_large",
                    ));
                }
            }

            let coding = response
                .headers
                .iter()
                .filter(|header| header.name.eq_ignore_ascii_case("content-encoding"))
                .map(|header| header.value.trim().to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join(",");
            if prepared.settings.decompress && !coding.is_empty() && coding != "identity" {
                response.body =
                    match decompress(&encoded, &coding, prepared.settings.response_limit, || {
                        check()?;
                        if Instant::now() >= deadline {
                            return Err(ApiError::new(
                                "timeout",
                                "api.request",
                                "api.error_timeout",
                            ));
                        }
                        Ok(())
                    }) {
                        Ok(decoded) => decoded,
                        Err(error) => {
                            response.body = encoded;
                            return Err(error);
                        }
                    };
                response.decoded_bytes = Some(response.body.len() as u64);
            } else {
                response.body = encoded;
                response.decoded_bytes = (coding.is_empty() || coding == "identity")
                    .then_some(response.body.len() as u64);
            }
            response.complete = true;
            return Ok(());
        }
    }
    .await;

    if let Err(error) = outcome {
        response.complete = false;
        response.error = Some(error);
    }
    response
}

fn decompress(
    encoded: &[u8],
    coding: &str,
    limit: u64,
    check: impl Fn() -> Result<()>,
) -> Result<Vec<u8>> {
    let mut current = std::borrow::Cow::Borrowed(encoded);
    for code in coding.split(',').map(str::trim).rev() {
        check()?;
        if code.is_empty() || code == "identity" {
            continue;
        }
        let reader: Box<dyn Read + '_> = match code {
            "gzip" | "x-gzip" => Box::new(MultiGzDecoder::new(Cursor::new(current))),
            "deflate" => Box::new(ZlibDecoder::new(Cursor::new(current))),
            _ => {
                return Err(ApiError::new(
                    "decode",
                    "api.response",
                    "api.error_decode_unsupported",
                ));
            }
        };
        let mut decoded = Vec::new();
        let mut reader = reader.take(limit + 1);
        let mut buffer = [0; 32 * 1024];
        loop {
            check()?;
            let count = reader
                .read(&mut buffer)
                .map_err(|_| ApiError::new("decode", "api.response", "api.error_decode_failed"))?;
            if count == 0 {
                break;
            }
            decoded.extend_from_slice(&buffer[..count]);
        }
        if decoded.len() as u64 > limit {
            return Err(ApiError::new(
                "limit",
                "api.response",
                "api.error_decoded_limit",
            ));
        }
        current = std::borrow::Cow::Owned(decoded);
    }
    check()?;
    Ok(current.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write as _,
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };

    struct Server {
        url: String,
        stop: Arc<AtomicBool>,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl Server {
        fn start(reply: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
            Self::start_bytes(move |request| reply(request).into_bytes())
        }

        fn start_bytes(reply: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = stop.clone();
            let worker = thread::spawn(move || {
                let reply = Arc::new(reply);
                while !stopping.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            stream.set_nonblocking(false).unwrap();
                            let mut bytes = Vec::new();
                            let mut buffer = [0u8; 4096];
                            while !bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                                let count = stream.read(&mut buffer).unwrap_or(0);
                                if count == 0 {
                                    break;
                                }
                                bytes.extend_from_slice(&buffer[..count]);
                            }
                            let request = String::from_utf8_lossy(&bytes).into_owned();
                            let _ = stream.write_all(&reply(&request));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                url,
                stop,
                worker: Some(worker),
            }
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    fn request(url: String) -> Prepared {
        Prepared {
            method: "GET".into(),
            url,
            headers: Vec::new(),
            body: Bytes::new(),
            settings: Settings::default(),
        }
    }

    #[test]
    fn cloned_prepared_body_shares_bytes_and_strip_body_releases_it() {
        let prepared = Prepared {
            body: Bytes::from(vec![7; 32]),
            ..request("http://example.invalid".into())
        };
        let copy = prepared.clone();
        assert_eq!(prepared.body.as_ptr(), copy.body.as_ptr());
        let mut body = copy.body;
        let mut headers = vec![
            EffectiveHeader {
                name: "Content-Type".into(),
                value: "text/plain".into(),
                sensitive: false,
            },
            EffectiveHeader {
                name: "X-Keep".into(),
                value: "1".into(),
                sensitive: false,
            },
        ];
        strip_body(&mut headers, &mut body);
        assert!(body.is_empty());
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0].name, "X-Keep");
        assert_eq!(prepared.body.len(), 32);
    }

    #[test]
    fn real_round_trip_follows_redirect_and_keeps_duplicate_headers() {
        let server = Server::start(|_| {
            "HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into()
        });
        let response = execute(request(server.url.clone()), || Ok(()));
        assert!(response.complete);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"ok");
        assert_eq!(
            response
                .headers
                .iter()
                .filter(|header| header.name == "set-cookie")
                .count(),
            2
        );
    }

    #[test]
    fn cancellation_stops_a_slow_response_before_completion() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("等待本地 API 连接失败: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = [0u8; 4096];
            let _ = stream.read(&mut bytes);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\npart",
            );
            thread::sleep(Duration::from_millis(350));
        });
        let started = Instant::now();
        let response = execute(request(url), move || {
            if started.elapsed() > Duration::from_millis(150) {
                Err(ApiError::new(
                    "cancelled",
                    "api.request",
                    "api.error_cancelled",
                ))
            } else {
                Ok(())
            }
        });
        worker.join().unwrap();
        assert!(!response.complete);
        assert_eq!(response.error.unwrap().code, "cancelled");
    }

    #[test]
    fn redirect_strips_sensitive_headers_cross_origin() {
        let target = Server::start(|request| {
            let body = request.as_bytes();
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                request
            )
        });
        let location = format!("{}/next", target.url);
        let redirect = Server::start(move |_| {
            format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        });
        let mut prepared = request(redirect.url.clone());
        prepared.headers = vec![
            EffectiveHeader {
                name: "Authorization".into(),
                value: "Bearer secret".into(),
                sensitive: true,
            },
            EffectiveHeader {
                name: "X-Private".into(),
                value: "secret".into(),
                sensitive: true,
            },
            EffectiveHeader {
                name: "Cookie".into(),
                value: "sid=secret".into(),
                sensitive: true,
            },
        ];
        let response = execute(prepared, || Ok(()));
        assert!(response.complete, "{:?}", response.error);
        let received = String::from_utf8(response.body)
            .unwrap()
            .to_ascii_lowercase();
        assert!(received.starts_with("get /next "));
        assert!(!received.contains("authorization:"));
        assert!(!received.contains("x-private:"));
        assert!(!received.contains("cookie:"));
    }

    #[test]
    fn repeated_codings_decode_in_reverse_with_limits_and_cancellation() {
        use flate2::{
            Compression,
            write::{GzEncoder, ZlibEncoder},
        };
        let mut inner = GzEncoder::new(Vec::new(), Compression::default());
        inner.write_all(&vec![42; 100_000]).unwrap();
        let mut outer = ZlibEncoder::new(Vec::new(), Compression::default());
        outer.write_all(&inner.finish().unwrap()).unwrap();
        let body = outer.finish().unwrap();
        let checks = std::cell::Cell::new(0);
        let error = decompress(&body, "gzip,deflate", MIB, || {
            checks.set(checks.get() + 1);
            if checks.get() >= 6 {
                return Err(ApiError::new(
                    "cancelled",
                    "api.request",
                    "api.error_cancelled",
                ));
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.code, "cancelled");
        let server = Server::start_bytes(move |_| {
            let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Encoding: Deflate\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
            reply.extend_from_slice(&body);
            reply
        });
        let mut prepared = request(server.url.clone());
        prepared.settings.response_limit = 100_000;
        assert_eq!(execute(prepared.clone(), || Ok(())).body, vec![42; 100_000]);
        prepared.settings.response_limit -= 1;
        assert_eq!(execute(prepared, || Ok(())).error.unwrap().code, "limit");
    }

    #[test]
    fn decompression_and_response_limit_obey_request_settings() {
        use flate2::{Compression, write::GzEncoder};
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"decoded response").unwrap();
        let compressed = encoder.finish().unwrap();
        let body = compressed.clone();
        let server = Server::start_bytes(move |_| {
            let mut response = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes();
            response.extend_from_slice(&body);
            response
        });
        let mut prepared = request(server.url.clone());
        prepared.settings.decompress = true;
        let response = execute(prepared.clone(), || Ok(()));
        assert!(response.complete, "{:?}", response.error);
        assert_eq!(response.body, b"decoded response");
        assert_eq!(response.decoded_bytes, Some(16));

        prepared.settings.decompress = false;
        let response = execute(prepared.clone(), || Ok(()));
        assert_eq!(response.body, compressed);
        assert_eq!(response.decoded_bytes, None);
        prepared.settings.response_limit = 4;
        let response = execute(prepared, || Ok(()));
        assert!(!response.complete);
        assert_eq!(response.error.unwrap().code, "limit");
        assert_eq!(response.body.len(), 4);
    }
}
