use super::config::Endpoint;
use reqwest::{Client, Proxy, StatusCode};
use rustls_platform_verifier::ConfigVerifierExt;
use std::{
    error::Error,
    io,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::Command,
};
use tokio_rustls::TlsConnector;

pub(super) const SITE: &str = "https://example.com/";
#[cfg(test)]
const TIMEOUT: Duration = Duration::from_secs(10);
const PING_TIMEOUT_MS: u64 = 1_500;
type Check<T> = Result<T, &'static str>;

pub(super) struct Outcome {
    pub protocol: Option<&'static str>,
    pub ping_ms: Option<f64>,
    pub tcp_ms: Option<f64>,
    pub reason: String,
}

fn parse_ping_latency(output: &str) -> Option<f64> {
    let lower = output.to_ascii_lowercase();
    let mut from = 0;
    while let Some(relative) = lower[from..].find("ms") {
        let end = from + relative;
        let prefix = output[..end].trim_end();
        let start = prefix
            .char_indices()
            .rev()
            .find(|(_, ch)| !ch.is_ascii_digit() && *ch != '.')
            .map_or(0, |(index, ch)| index + ch.len_utf8());
        if let Ok(value) = prefix[start..].trim().parse() {
            return Some(value);
        }
        from = end + 2;
    }
    None
}

fn ping_command(host: &str) -> Command {
    let mut command = Command::new("ping");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command
            .args(["-n", "1", "-w", &PING_TIMEOUT_MS.to_string(), host])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
            .as_std_mut()
            .creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */);
    }
    #[cfg(not(windows))]
    command
        .args(["-c", "1", "-W", "2", host])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

async fn ping_latency(endpoint: &Endpoint) -> Option<f64> {
    let mut command = ping_command(endpoint.host());
    command.kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(4), command.output())
        .await
        .ok()?
        .ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_ping_latency(&text)
}

async fn tcp_latency(endpoint: &Endpoint, timeout: Duration) -> Option<f64> {
    let start = Instant::now();
    tokio::time::timeout(timeout, TcpStream::connect(&endpoint.address))
        .await
        .ok()?
        .ok()?;
    Some(start.elapsed().as_secs_f64() * 1_000.0)
}

fn response_reason(status: StatusCode) -> String {
    match status {
        StatusCode::PROXY_AUTHENTICATION_REQUIRED => "@proxy.auth".into(),
        code if code.is_success() => String::new(),
        code => format!("HTTP {}", code.as_u16()),
    }
}

// 仅按错误类型给出提示，底层网络错误可能含有敏感的请求上下文
fn request_reason(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        return "@proxy.timeout";
    }
    if error.is_dns() {
        return "@proxy.dns";
    }
    let mut source = error.source();
    while let Some(cause) = source {
        if cause.is::<rustls::Error>() {
            return "@proxy.tls";
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::ConnectionRefused {
                return "@proxy.refused";
            }
            if io.get_ref().is_some_and(|e| e.is::<rustls::Error>()) {
                return "@proxy.tls";
            }
        }
        // HTTPS 隧道建立前的 407 由 hyper-util 包装，未作为 HTTP 响应返回
        if cause.to_string().ends_with("proxy authorization required") {
            return "@proxy.auth";
        }
        source = cause.source();
    }
    if error.is_connect() {
        "@proxy.connect"
    } else {
        "@proxy.request"
    }
}

fn client(endpoint: &Endpoint, protocol: &str, timeout: Duration) -> reqwest::Result<Client> {
    let mut proxy = Proxy::all(format!(
        "{}://{}",
        protocol.to_ascii_lowercase(),
        endpoint.address
    ))?;
    if !endpoint.username.is_empty() || !endpoint.password.is_empty() {
        // reqwest 将凭据存入 URL 后再解码，保留输入中原本的百分号
        proxy = proxy.basic_auth(
            &endpoint.username.replace('%', "%25"),
            &endpoint.password.replace('%', "%25"),
        );
    }
    Client::builder()
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .https_only(true)
        .timeout(timeout)
        .build()
}

async fn socks4(socket: &mut TcpStream, user: &str, host: &str, port: u16) -> Check<()> {
    let ip = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "@proxy.dns")?
        .find_map(|addr| match addr.ip() {
            std::net::IpAddr::V4(ip) => Some(ip),
            _ => None,
        })
        .ok_or("@proxy.dns")?;
    // SOCKS4 的 USERID 只发送用户名，协议没有密码字段
    let mut request = vec![4, 1];
    request.extend(port.to_be_bytes());
    request.extend(ip.octets());
    request.extend(user.as_bytes());
    request.push(0);
    socket.write_all(&request).await.map_err(connection_error)?;
    let mut reply = [0; 8];
    socket
        .read_exact(&mut reply)
        .await
        .map_err(connection_error)?;
    match reply {
        [0, 90, ..] => Ok(()),
        [0, 92 | 93, ..] => Err("@proxy.auth"),
        _ => Err("@proxy.connect"),
    }
}

async fn socks5(socket: &mut TcpStream, endpoint: &Endpoint, host: &str, port: u16) -> Check<()> {
    let auth = !endpoint.username.is_empty() || !endpoint.password.is_empty();
    let methods: &[u8] = if auth { &[5, 2, 0, 2] } else { &[5, 1, 0] };
    socket.write_all(methods).await.map_err(connection_error)?;
    let mut reply = [0; 2];
    socket
        .read_exact(&mut reply)
        .await
        .map_err(connection_error)?;
    match reply {
        [5, 0] => (),
        [5, 2] if auth => {
            let mut credentials = vec![1];
            for value in [&endpoint.username, &endpoint.password] {
                credentials.push(u8::try_from(value.len()).map_err(|_| "@proxy.auth")?);
                credentials.extend(value.as_bytes());
            }
            socket
                .write_all(&credentials)
                .await
                .map_err(connection_error)?;
            socket
                .read_exact(&mut reply)
                .await
                .map_err(connection_error)?;
            if reply != [1, 0] {
                return Err("@proxy.auth");
            }
        }
        [5, _] => return Err("@proxy.auth"),
        _ => return Err("@proxy.connect"),
    }
    let mut request = vec![5, 1, 0, 3, host.len() as u8];
    request.extend(host.as_bytes());
    request.extend(port.to_be_bytes());
    socket.write_all(&request).await.map_err(connection_error)?;
    let mut header = [0; 4];
    socket
        .read_exact(&mut header)
        .await
        .map_err(connection_error)?;
    let size = match header {
        [5, 0, 0, 1] => 4,
        [5, 0, 0, 3] => socket.read_u8().await.map_err(connection_error)? as usize,
        [5, 0, 0, 4] => 16,
        _ => return Err("@proxy.connect"),
    };
    socket
        .read_exact(&mut [0; 257][..size + 2])
        .await
        .map_err(connection_error)?;
    Ok(())
}

fn connection_error(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => "@proxy.refused",
        io::ErrorKind::TimedOut => "@proxy.timeout",
        _ => "@proxy.connect",
    }
}

async fn socks_request(endpoint: &Endpoint, protocol: &str) -> Check<StatusCode> {
    let site = reqwest::Url::parse(SITE).map_err(|_| "@proxy.client")?;
    let host = site.host_str().ok_or("@proxy.client")?;
    let port = site.port_or_known_default().ok_or("@proxy.client")?;
    let mut socket = TcpStream::connect(&endpoint.address)
        .await
        .map_err(connection_error)?;
    if protocol == "SOCKS4" {
        socks4(&mut socket, &endpoint.username, host, port).await?;
    } else {
        socks5(&mut socket, endpoint, host, port).await?;
    }
    // 代理同意转发后，仍需校验检测站点证书和 HTTPS 响应
    let tls = rustls::ClientConfig::with_platform_verifier().map_err(|_| "@proxy.client")?;
    let name = host.to_owned().try_into().map_err(|_| "@proxy.client")?;
    let mut stream = TlsConnector::from(std::sync::Arc::new(tls))
        .connect(name, socket)
        .await
        .map_err(|_| "@proxy.tls")?;
    let head = format!(
        "HEAD {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n",
        site.path()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(connection_error)?;
    stream.flush().await.map_err(connection_error)?;
    let mut buf = vec![0; 32 * 1024];
    let mut bytes = 0;
    while bytes < buf.len() {
        let count = stream
            .read(&mut buf[bytes..])
            .await
            .map_err(|_| "@proxy.request")?;
        if count == 0 {
            break;
        }
        bytes += count;
        let mut headers = [httparse::EMPTY_HEADER; 100];
        let mut response = httparse::Response::new(&mut headers);
        if response
            .parse(&buf[..bytes])
            .map_err(|_| "@proxy.request")?
            .is_complete()
        {
            return response
                .code
                .and_then(|code| StatusCode::from_u16(code).ok())
                .ok_or("@proxy.request");
        }
    }
    Err("@proxy.request")
}

async fn request(endpoint: &Endpoint, protocol: &str, timeout: Duration) -> Check<StatusCode> {
    if matches!(protocol, "SOCKS4" | "SOCKS5") {
        return socks_request(endpoint, protocol).await;
    }
    client(endpoint, protocol, timeout)
        .map_err(|_| "@proxy.client")?
        .head(SITE)
        .send()
        .await
        .map(|response| response.status())
        .map_err(|error| request_reason(&error))
}

async fn probe_candidates(
    endpoint: &Endpoint,
    timeout: Duration,
) -> (Option<&'static str>, String) {
    let mut reason = "@proxy.request".to_owned();
    for protocol in &endpoint.candidates {
        match tokio::time::timeout(timeout, request(endpoint, protocol, timeout)).await {
            Ok(Ok(status)) => {
                return (Some(protocol), response_reason(status));
            }
            Ok(Err("@proxy.auth")) => {
                return (Some(protocol), "@proxy.auth".into());
            }
            Ok(Err(failure)) => reason = failure.into(),
            Err(_) => reason = "@proxy.timeout".into(),
        }
    }
    (None, reason)
}

pub(super) async fn diagnose(endpoint: &Endpoint, timeout: Duration) -> Outcome {
    let (ping_ms, tcp_ms, response) = tokio::join!(
        ping_latency(endpoint),
        tcp_latency(endpoint, timeout),
        probe_candidates(endpoint, timeout)
    );
    Outcome {
        protocol: response.0,
        ping_ms,
        tcp_ms,
        reason: response.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_output_parses_windows_and_unix_latencies() {
        assert_eq!(
            parse_ping_latency("Reply from 127.0.0.1: bytes=32 time<1ms TTL=128"),
            Some(1.0)
        );
        assert_eq!(
            parse_ping_latency("64 bytes from 127.0.0.1: time=12.34 ms"),
            Some(12.34)
        );
        assert_eq!(parse_ping_latency("Request timed out"), None);
    }
    use base64::{Engine, engine::general_purpose::STANDARD};
    use tokio::net::TcpListener;

    // 用本机回环代理校验实际发出的认证内容，不连接外部站点
    fn run_local(test: impl Future<Output = ()>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), test)
                .await
                .unwrap()
        });
    }

    async fn local_proxy(protocol: &'static str) -> (TcpListener, Endpoint) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Endpoint {
            protocol,
            candidates: vec![protocol],
            address: listener.local_addr().unwrap().to_string(),
            username: "user".into(),
            password: "p@ss%40:".into(),
        };
        (listener, endpoint)
    }

    async fn next_payload_connection(listener: &TcpListener) -> TcpStream {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut prefix = [0];
            match tokio::time::timeout(Duration::from_secs(1), stream.peek(&mut prefix)).await {
                Ok(Ok(count)) if count > 0 => return stream,
                _ => {}
            }
        }
    }

    #[test]
    fn http_credentials_are_sent_to_the_proxy_and_407_stays_redacted() {
        run_local(async {
            #[expect(deprecated, reason = "与应用共用 ring 提供程序")]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let (listener, endpoint) = local_proxy("HTTP").await;
            let task = tokio::spawn(async move { diagnose(&endpoint, TIMEOUT).await });
            let mut stream = next_payload_connection(&listener).await;
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            let header = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("proxy-authorization")
                    .then_some(value.trim())
            });
            assert_eq!(
                header.unwrap(),
                format!("Basic {}", STANDARD.encode("user:p@ss%40:"))
            );
            stream
                .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                .await
                .unwrap();
            assert_eq!(task.await.unwrap().reason, "@proxy.auth");
        });
    }

    #[test]
    fn socks5_uses_the_given_credentials_and_reports_rejection() {
        run_local(async {
            let (listener, endpoint) = local_proxy("SOCKS5").await;
            let task = tokio::spawn(async move { diagnose(&endpoint, TIMEOUT).await });
            let mut stream = next_payload_connection(&listener).await;
            let mut hello = [0; 4];
            stream.read_exact(&mut hello).await.unwrap();
            assert_eq!(hello, [5, 2, 0, 2]);
            stream.write_all(&[5, 2]).await.unwrap();
            let expected = b"\x01\x04user\x08p@ss%40:";
            let mut received = vec![0; expected.len()];
            stream.read_exact(&mut received).await.unwrap();
            assert_eq!(received, expected);
            stream.write_all(&[1, 1]).await.unwrap();
            assert_eq!(task.await.unwrap().reason, "@proxy.auth");
        });
    }

    #[test]
    fn socks4_sends_the_user_id_and_accepts_a_success_reply() {
        run_local(async {
            let (listener, endpoint) = local_proxy("SOCKS4").await;
            let task = tokio::spawn(async move {
                let mut stream = TcpStream::connect(&endpoint.address).await.unwrap();
                socks4(&mut stream, &endpoint.username, "127.0.0.1", 443).await
            });
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = [0; 13];
            stream.read_exact(&mut received).await.unwrap();
            assert_eq!(&received, b"\x04\x01\x01\xbb\x7f\x00\x00\x01user\x00");
            stream.write_all(&[0, 90, 0, 0, 0, 0, 0, 0]).await.unwrap();
            task.await.unwrap().unwrap();
        });
    }

    #[test]
    fn a_redirect_or_auth_challenge_is_not_a_success() {
        assert_eq!(response_reason(StatusCode::NO_CONTENT), "");
        assert_eq!(response_reason(StatusCode::FOUND), "HTTP 302");
        assert_eq!(
            response_reason(StatusCode::PROXY_AUTHENTICATION_REQUIRED),
            "@proxy.auth"
        );
    }
}
