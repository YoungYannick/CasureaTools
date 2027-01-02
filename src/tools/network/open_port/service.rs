use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, IpAddr, ServerName, UnixTime},
};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, timeout},
};
use tokio_rustls::TlsConnector;

pub(super) const BUDGET_MS: u64 = 1200;
const BANNER_TIMEOUT_MS: u64 = 200;
const HTTP_TIMEOUT_MS: u64 = 400;
const TLS_TIMEOUT_MS: u64 = 550;
const BANNER_LIMIT: usize = 1024;
const HTTP_LIMIT: usize = 16 * 1024;
const TEXT_LIMIT: usize = 160;
const FEATURE_LIMIT: usize = 240;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Options {
    pub service_type: bool,
    pub port_description: bool,
    pub service_version: bool,
    pub http_status: bool,
    pub server_header: bool,
    pub tls_protocol: bool,
    pub http_features: bool,
    pub response_summary: bool,
}

impl Options {
    pub fn any(self) -> bool {
        self.service_type
            || self.port_description
            || self.service_version
            || self.http_status
            || self.server_header
            || self.tls_protocol
            || self.http_features
            || self.response_summary
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Info {
    pub kind: String,
    pub version: String,
    pub http_status: String,
    pub server: String,
    pub tls_protocol: String,
    pub http_features: String,
    pub summary: String,
}

impl Info {
    pub(super) fn description(&self) -> String {
        let mut parts = Vec::new();
        match self.kind.as_str() {
            "HTTP" | "HTTPS" => {
                if !self.summary.is_empty() {
                    parts.push(self.summary.clone());
                }
                if !self.tls_protocol.is_empty()
                    && !parts
                        .iter()
                        .any(|part| part.contains(self.tls_protocol.as_str()))
                {
                    parts.push(self.tls_protocol.clone());
                }
                if !self.version.is_empty() && !self.summary.contains(self.version.as_str()) {
                    parts.push(self.version.clone());
                }
            }
            "TLS" => {
                if !self.tls_protocol.is_empty() {
                    parts.push(self.tls_protocol.clone());
                } else if !self.summary.is_empty() {
                    parts.push(self.summary.clone());
                }
            }
            "TCP" => {
                if !self.summary.is_empty() {
                    parts.push(self.summary.clone());
                } else if !self.version.is_empty() {
                    parts.push("TCP".into());
                    parts.push(self.version.clone());
                }
            }
            _ => {
                if !self.kind.is_empty() && !self.version.is_empty() {
                    parts.push(self.kind.clone());
                    parts.push(self.version.clone());
                } else if !self.summary.is_empty() {
                    parts.push(self.summary.clone());
                } else if !self.kind.is_empty() {
                    parts.push(self.kind.clone());
                }
            }
        }
        if parts.is_empty() && !self.version.is_empty() {
            parts.push(self.version.clone());
        }
        sanitize(&parts.join(" · "), TEXT_LIMIT)
    }
}

#[derive(Debug)]
struct NoVerifier {
    schemes: Vec<SignatureScheme>,
}

impl ServerCertVerifier for NoVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

pub(super) fn connector() -> Option<TlsConnector> {
    #[expect(deprecated, reason = "沿用工程的 ring TLS 提供者")]
    let provider = rustls::crypto::ring::default_provider();
    let schemes = provider
        .signature_verification_algorithms
        .supported_schemes();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(NoVerifier { schemes }))
        .with_no_client_auth();
    Some(TlsConnector::from(Arc::new(config)))
}

fn step_timeout(deadline: Instant, max_ms: u64) -> Option<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        None
    } else {
        Some(remaining.min(Duration::from_millis(max_ms)))
    }
}

fn sanitize(text: &str, limit: usize) -> String {
    let cleaned = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

fn first_line(text: &str) -> String {
    sanitize(text.lines().next().unwrap_or(""), TEXT_LIMIT)
}

fn looks_textual(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(256)];
    if sample.is_empty() || sample.contains(&0) {
        return false;
    }
    let printable = sample
        .iter()
        .filter(|&&byte| byte.is_ascii_graphic() || matches!(byte, b' ' | b'\r' | b'\n' | b'\t'))
        .count();
    printable * 10 >= sample.len() * 7
}

fn clean_token(token: &str) -> &str {
    token
        .trim_matches(|ch: char| matches!(ch, '(' | ')' | '[' | ']' | ',' | ';' | ':' | '"' | '\''))
}

fn is_version_token(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_digit()
        && (token.contains('.') || chars.any(|ch| ch.is_ascii_alphabetic()))
        && token.parse::<std::net::Ipv4Addr>().is_err()
}

fn name_like(token: &str) -> bool {
    let token = clean_token(token);
    let Some(first) = token.chars().next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && token.chars().any(|ch| ch.is_ascii_lowercase())
        && token.chars().any(|ch| ch.is_ascii_alphabetic())
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+'))
}

fn normalize_software(text: &str) -> String {
    let text = clean_token(text);
    if let Some((name, version)) = text.rsplit_once('_')
        && !name.is_empty()
        && version.chars().next().is_some_and(|ch| ch.is_ascii_digit())
    {
        return sanitize(&format!("{name} {version}"), 80);
    }
    sanitize(text, 80)
}

fn extract_version(text: &str) -> String {
    let tokens = text.split_whitespace().collect::<Vec<_>>();
    for (index, raw) in tokens.iter().enumerate() {
        let token = clean_token(raw);
        if token.is_empty() {
            continue;
        }
        if let Some((name, version)) = token.split_once('/') {
            let name = clean_token(name);
            let version = clean_token(version);
            if !name.is_empty()
                && name.chars().any(|ch| ch.is_ascii_alphabetic())
                && is_version_token(version)
            {
                return sanitize(&format!("{name} {version}"), 80);
            }
        }
        if let Some((name, version)) = token.rsplit_once('_') {
            let name = clean_token(name);
            let version = clean_token(version);
            if !name.is_empty()
                && name.chars().any(|ch| ch.is_ascii_alphabetic())
                && is_version_token(version)
            {
                return sanitize(&format!("{name} {version}"), 80);
            }
        }
        if is_version_token(token) && index > 0 {
            let previous = clean_token(tokens[index - 1]);
            if name_like(previous) {
                return sanitize(&format!("{previous} {token}"), 80);
            }
        }
    }
    String::new()
}

fn banner_identity(line: &str) -> Option<(String, String)> {
    let mut parts = line.splitn(3, '-');
    let kind = parts.next()?;
    let protocol = parts.next()?;
    let rest = parts.next()?;
    if !(2..=16).contains(&kind.len())
        || !kind.bytes().all(|byte| byte.is_ascii_alphabetic())
        || !is_version_token(protocol)
    {
        return None;
    }
    let software = rest.split_whitespace().next()?;
    if !software.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some((kind.to_string(), normalize_software(software)))
}

fn binary_version(bytes: &[u8]) -> Option<String> {
    let sample = &bytes[..bytes.len().min(512)];
    let mut start = None;
    for (index, &byte) in sample.iter().enumerate() {
        if byte.is_ascii_graphic() {
            start.get_or_insert(index);
        } else if let Some(begin) = start.take() {
            if byte != 0 {
                continue;
            }
            let candidate = std::str::from_utf8(&sample[begin..index]).ok()?;
            if candidate.len() <= 40 && is_version_token(candidate) {
                return Some(sanitize(candidate, 40));
            }
        }
    }
    None
}

fn parse_banner(bytes: &[u8]) -> Option<Info> {
    if looks_textual(bytes) {
        let text = String::from_utf8_lossy(bytes);
        let line = first_line(&text);
        if line.is_empty() {
            return None;
        }
        if line.starts_with("HTTP/") {
            return parse_http(bytes);
        }
        let (kind, version) =
            banner_identity(&line).unwrap_or_else(|| ("TCP".into(), extract_version(&line)));
        return Some(Info {
            kind,
            version,
            summary: line,
            ..Default::default()
        });
    }
    let version = binary_version(bytes)?;
    Some(Info {
        kind: "TCP".into(),
        version,
        ..Default::default()
    })
}

fn header_end(bytes: &[u8]) -> Option<usize> {
    let crlf = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4);
    let lf = bytes
        .windows(2)
        .position(|window| window == b"\n\n")
        .map(|index| index + 2);
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn push_feature(parts: &mut Vec<String>, name: &str, value: &str) {
    let name = sanitize(name, 40);
    let value = sanitize(value, 100);
    if name.is_empty() || value.is_empty() {
        return;
    }
    let piece = format!("{name}: {value}");
    if !parts.iter().any(|existing| existing == &piece) {
        parts.push(piece);
    }
}

fn http_features(protocol: &str, headers: &[httparse::Header<'_>]) -> String {
    let mut parts = vec![sanitize(protocol, 20)];
    for header in headers {
        if header
            .name
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("x-"))
        {
            push_feature(
                &mut parts,
                header.name,
                &String::from_utf8_lossy(header.value),
            );
        }
    }
    for header in headers {
        if header
            .name
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("x-"))
        {
            continue;
        }
        let lower = header.name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "date" | "content-length" | "connection" | "keep-alive" | "server"
        ) {
            continue;
        }
        push_feature(
            &mut parts,
            header.name,
            &String::from_utf8_lossy(header.value),
        );
    }
    sanitize(&parts.join("; "), FEATURE_LIMIT)
}

fn parse_http(bytes: &[u8]) -> Option<Info> {
    let end = header_end(bytes)?;
    let head = &bytes[..end];
    let text = String::from_utf8_lossy(head);
    let first = text.lines().next().unwrap_or("");
    if !first.starts_with("HTTP/") {
        return None;
    }
    let mut parts = first.split_whitespace();
    let protocol = parts.next()?;
    let code = parts.next()?.parse::<u16>().ok()?;
    let summary = sanitize(first, TEXT_LIMIT);
    let mut info = Info {
        kind: "HTTP".into(),
        http_status: code.to_string(),
        summary,
        ..Default::default()
    };
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut headers);
    if let Ok(httparse::Status::Complete(_)) = response.parse(head) {
        let parsed = response.headers;
        if let Some(server) = parsed
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case("server"))
        {
            let value = sanitize(&String::from_utf8_lossy(server.value), TEXT_LIMIT);
            info.version = extract_version(&value);
            if info.version.is_empty() {
                info.version = sanitize(&value, 80);
            }
            info.server = value;
        }
        if info.version.is_empty() {
            for header in parsed.iter() {
                let value = String::from_utf8_lossy(header.value);
                let candidate = extract_version(&value);
                if !candidate.is_empty() {
                    info.version = candidate;
                    break;
                }
            }
        }
        info.http_features = http_features(protocol, parsed);
    }
    Some(info)
}

fn protocol_label(version: rustls::ProtocolVersion) -> String {
    match version {
        rustls::ProtocolVersion::TLSv1_3 => "TLS 1.3".into(),
        rustls::ProtocolVersion::TLSv1_2 => "TLS 1.2".into(),
        rustls::ProtocolVersion::TLSv1_1 => "TLS 1.1".into(),
        rustls::ProtocolVersion::TLSv1_0 => "TLS 1.0".into(),
        _ => "TLS".into(),
    }
}

async fn read_once<S: AsyncRead + Unpin>(
    stream: &mut S,
    limit: usize,
    deadline: Instant,
    max_ms: u64,
) -> Option<Vec<u8>> {
    let budget = step_timeout(deadline, max_ms)?;
    let mut output = Vec::new();
    let mut chunk = [0u8; 512];
    let _ = timeout(budget, async {
        while output.len() < limit {
            let room = (limit - output.len()).min(chunk.len());
            match stream.read(&mut chunk[..room]).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    output.extend_from_slice(&chunk[..count]);
                    if output.contains(&b'\n') || !looks_textual(&output) {
                        break;
                    }
                }
            }
        }
    })
    .await;
    (!output.is_empty()).then_some(output)
}

async fn read_http<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    addr: SocketAddr,
    deadline: Instant,
) -> Option<Info> {
    let budget = step_timeout(deadline, HTTP_TIMEOUT_MS)?;
    let request = format!(
        "HEAD / HTTP/1.1\r\nHost: {}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        addr
    );
    timeout(budget, async {
        stream.write_all(request.as_bytes()).await?;
        stream.flush().await
    })
    .await
    .ok()?
    .ok()?;
    let mut output = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Some(budget) = step_timeout(deadline, HTTP_TIMEOUT_MS) {
        match timeout(budget, stream.read(&mut chunk)).await {
            Ok(Ok(0)) | Err(_) | Ok(Err(_)) => break,
            Ok(Ok(count)) => {
                output.extend_from_slice(&chunk[..count]);
                if output.len() >= HTTP_LIMIT {
                    output.truncate(HTTP_LIMIT);
                    break;
                }
                if output.len() >= 5 && !output.starts_with(b"HTTP/") {
                    return None;
                }
                if let Some(info) = parse_http(&output) {
                    return Some(info);
                }
            }
        }
    }
    parse_http(&output)
}

async fn probe_http(addr: SocketAddr, deadline: Instant) -> Option<Info> {
    let budget = step_timeout(deadline, HTTP_TIMEOUT_MS)?;
    let mut stream = timeout(budget, TcpStream::connect(addr)).await.ok()?.ok()?;
    read_http(&mut stream, addr, deadline).await
}

async fn probe_tls(addr: SocketAddr, connector: &TlsConnector, deadline: Instant) -> Option<Info> {
    let budget = step_timeout(deadline, TLS_TIMEOUT_MS)?;
    let stream = timeout(budget, TcpStream::connect(addr)).await.ok()?.ok()?;
    let name = match addr.ip() {
        std::net::IpAddr::V4(ip) => ServerName::IpAddress(IpAddr::V4(ip.into())),
        std::net::IpAddr::V6(ip) => ServerName::IpAddress(IpAddr::V6(ip.into())),
    };
    let mut tls = timeout(budget, connector.connect(name, stream))
        .await
        .ok()?
        .ok()?;
    let protocol = tls
        .get_ref()
        .1
        .protocol_version()
        .map(protocol_label)
        .unwrap_or_default();
    let info = Info {
        kind: "TLS".into(),
        tls_protocol: protocol.clone(),
        summary: protocol,
        ..Default::default()
    };
    if let Some(mut http) = read_http(&mut tls, addr, deadline).await {
        http.kind = "HTTPS".into();
        http.tls_protocol = info.tls_protocol.clone();
        if http.summary.is_empty() {
            http.summary = info.summary;
        }
        return Some(http);
    }
    Some(info)
}

pub(super) async fn identify(
    mut stream: TcpStream,
    addr: SocketAddr,
    tls: Option<TlsConnector>,
) -> Info {
    let deadline = Instant::now() + Duration::from_millis(BUDGET_MS);
    let banner = read_once(&mut stream, BANNER_LIMIT, deadline, BANNER_TIMEOUT_MS).await;
    if let Some(bytes) = banner.as_deref()
        && let Some(info) = parse_banner(bytes)
    {
        return info;
    }
    drop(stream);
    if let Some(connector) = tls.as_ref()
        && let Some(info) = probe_tls(addr, connector, deadline).await
    {
        return info;
    }
    if let Some(info) = probe_http(addr, deadline).await {
        return info;
    }
    Info {
        kind: "TCP".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::net::TcpListener;

    const CERT: &str = "MIIC6jCCAdKgAwIBAgIUTZZZE6NU/LUtoqC5Lyamn/zN/dUwDQYJKoZIhvcNAQELBQAwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI3MDEwMjAzMTI0OFoYDzIxMjYxMjA5MDMxMjQ4WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQCpeHXxsRzd4W1QqmUdO/yMWvyMmUxb71AKN97TVUGUghEkRQAsh8fKMuMFp+0e7qrm7neVe4HooiWTuhnGB+L9v7yVh4irMZsqUrgUyYa5HF+sqY/2gO3WfJauCWwenhgqCMhUUaQG2JJdwSkz1ki2A115FgQw92rAIRvRKNLNshsqPjtx46VyiWBFVYd2z/CNZNN2G1QBXZmIXjbulL3RwFryQ26oS0A0R5CPXj5j77jEhBw1uc4sJtVJcW0DGyZ1dDqJo/DdOWL96UkGmGcBufssoDCUGAOFegaUsRurr+EyxuPox+IE0We0FUxtxD5skNyRt+hLcVEwn+w/0dlxAgMBAAGjMjAwMB0GA1UdDgQWBBQkIquxblRKxB54pGQ1N1oioiaLBjAPBgNVHRMBAf8EBTADAQH/MA0GCSqGSIb3DQEBCwUAA4IBAQCNfKX4wPaGxGbFpPXEDqMbUVyKBmLvhT9SnurzyVuno2iryvmc1MU4kClKqCfcbjTaBy9U6AiG6HcMX/WEfKk2WVBQYBY/qUnWt0R15G6v/xutHUosWStIkDq1iJ95lUfvSkpBdnCN5MUVK8i4pD7YHSkFuPGZJSzKaMUlsuOZb2M7kr4/AmcVOk53aGIDXJKI5LzhTAO789qXYS+LzPWwwH2hlR3JUVdFExAvQrSn1IG07YxTFROR8uJh20R1VZaUJnvNMpRzrLMyUq154m1Odm35T7N9hQryY9IyBtQ9y1Du1F2jT8HN5NMVjG2Hut8bJAqhWafp+pvuSKbtp2X5";
    const KEY: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCpeHXxsRzd4W1QqmUdO/yMWvyMmUxb71AKN97TVUGUghEkRQAsh8fKMuMFp+0e7qrm7neVe4HooiWTuhnGB+L9v7yVh4irMZsqUrgUyYa5HF+sqY/2gO3WfJauCWwenhgqCMhUUaQG2JJdwSkz1ki2A115FgQw92rAIRvRKNLNshsqPjtx46VyiWBFVYd2z/CNZNN2G1QBXZmIXjbulL3RwFryQ26oS0A0R5CPXj5j77jEhBw1uc4sJtVJcW0DGyZ1dDqJo/DdOWL96UkGmGcBufssoDCUGAOFegaUsRurr+EyxuPox+IE0We0FUxtxD5skNyRt+hLcVEwn+w/0dlxAgMBAAECggEAGyHenDnzebCYPFRziNksR1pf2bDHcWagpWopgiNBsyGZ1fk4HGkGuyAniaXHiG7ErOFcAvI5q8GeC4c9jh+AH4kdi8Edx+7SvVVuBGH5cFSTGsUw99HPgkoDI8z9Yu+DxeMPE7TYcoIk+N6ulo6FqKJkSjkUpbRPAoCqf/OtwGGy9o1KkpTpiNktLB9+/EyklsFIyMYBeSgorvbksnLtT65C5vxf7k/L5O/mBlm0+JPxKfT4Vi46AyPcaNgsMxIHvjtDN/aQ2Sb2lNrqMh4b+B1MvxQCgkUuYyiK9wCRidwRnUVMa0gXbL4rNzhTP5JwoeOn5jm3G+ZzmJWkSAN7awKBgQDnl+A8qWyCZbZHHWAdv0bv9wK/v2Pl7s/eQfTml45wklpuUBSllwiUvmlfflUUJDrOKdIVaFDHUrK1bR6Ql4oyEm0hNBvSRjos/vNyHb1ecVrhCRLx9/WPGyhnY2WovmqIDHDu7zdcUq4A3Wb9+rKUmcIZrKtsE9MqNDNiKIx0UwKBgQC7VJWSXBmwM1gw4E8GiuIMAiRDQ8fnscY0muztTG7E7mfsSTHycUlyjsWDfYq8qzVFOOpncNEeJBRDEx7UlRYvwP95xoBgquLd0xq0RnoYuPB+1X680/1zZP1Pa8O+gKist9ZvJdXL4b/bek7APvxuiiFLQpn/9zd/BtYXD5qCqwKBgQCgwGjjcm5hLJyTTC6VN1nT4s7DreN3jIY4reuBy50RQmUGwQszzVwlcu3NXPFNI8C1rY2nUlsPn7Vv/SgEEUvZabTaIUNWd2yWIvl0MnRpg6EjJptB3W1TQfSPnwzHTjS/7nLNRrpUmQcyjnuYu1UNlJSIIbRzNmeSmd04uxCTBQKBgGbL3KQLDEGnez6e6F6jubVzO2j5+enHoQde+KKjLam9VaPQ6qqqxe4qMHKeYpJztPC+ccq/mtFaZRAFnwZypVEhLFArwGjLfWDSpjXE8t08JyTCjSCbh9pZ0bNSZIDWYzkcTHyDm5Wc1MZgkHRoW+dgvzJoYs+WXorDOpo/Ar+vAoGAM3lsqo0bcT6NHDS916PA1oVQoQDcwyxGSRle3zvxUESQlT18mpKKDYJIRq3MRexHnRCBU3Pe+MOhqBCsfR37PYXSgSJFm4tjwPuTDhNEZCIr9AjfYt5jtgyySiM2PMbKUA0KKtrak7roiOg5344ljwSkt+jiSkyvPdqylPPa0mU=";

    #[test]
    fn parses_generic_banners_and_versions() {
        let structured = parse_banner(b"Demo-2.0-Product_1.2 note\r\n").unwrap();
        assert_eq!(
            (structured.kind.as_str(), structured.version.as_str()),
            ("Demo", "Product 1.2")
        );
        assert_eq!(structured.summary, "Demo-2.0-Product_1.2 note");
        let custom = parse_banner(b"CustomService 1.2.3 ready\r\n").unwrap();
        assert_eq!(
            (custom.kind.as_str(), custom.version.as_str()),
            ("TCP", "CustomService 1.2.3")
        );
        let unknown = parse_banner(b"hello world\r\n").unwrap();
        assert_eq!(unknown.kind, "TCP");
        assert!(unknown.version.is_empty());
        assert_eq!(unknown.summary, "hello world");
        let binary = parse_banner(&[0x0a, b'8', b'.', b'0', b'.', b'3', b'6', 0]).unwrap();
        assert_eq!(
            (binary.kind.as_str(), binary.version.as_str()),
            ("TCP", "8.0.36")
        );
        assert!(binary.summary.is_empty());
        assert!(parse_banner(&[0xff, 0xfb, 0x01, 0xff, 0xfd, 0x03]).is_none());
        assert_eq!(protocol_label(rustls::ProtocolVersion::TLSv1_3), "TLS 1.3");
        assert_eq!(protocol_label(rustls::ProtocolVersion::TLSv1_2), "TLS 1.2");
    }

    #[test]
    fn builds_generic_port_descriptions() {
        let banner = parse_banner(b"Demo-2.0-Product_1.2 note\r\n").unwrap();
        assert_eq!(banner.description(), "Demo · Product 1.2");
        let text = parse_banner(b"hello world\r\n").unwrap();
        assert_eq!(text.description(), "hello world");
        let binary = parse_banner(&[0x0a, b'8', b'.', b'0', b'.', b'3', b'6', 0]).unwrap();
        assert_eq!(binary.description(), "TCP · 8.0.36");
        assert_eq!(Info::default().description(), "");
        let http = parse_http(b"HTTP/1.1 200 OK\r\nServer: Product/1.24.0\r\n\r\n").unwrap();
        assert_eq!(http.description(), "HTTP/1.1 200 OK · Product 1.24.0");
        let https = Info {
            kind: "HTTPS".into(),
            version: "Product 1.24.0".into(),
            tls_protocol: "TLS 1.3".into(),
            summary: "HTTP/1.1 200 OK".into(),
            ..Default::default()
        };
        assert_eq!(
            https.description(),
            "HTTP/1.1 200 OK · TLS 1.3 · Product 1.24.0"
        );
        let tls = Info {
            kind: "TLS".into(),
            tls_protocol: "TLS 1.2".into(),
            summary: "TLS 1.2".into(),
            ..Default::default()
        };
        assert_eq!(tls.description(), "TLS 1.2");
    }

    #[test]
    fn parses_http_status_server_and_features() {
        let response = b"HTTP/1.1 200 OK\r\nServer: Product/1.24.0\r\nX-Powered-By: Engine/8.2\r\nLocation: /login\r\nContent-Type: text/html\r\n\r\n";
        let info = parse_http(response).unwrap();
        assert_eq!(info.kind, "HTTP");
        assert_eq!(info.http_status, "200");
        assert_eq!(info.server, "Product/1.24.0");
        assert_eq!(info.version, "Product 1.24.0");
        assert_eq!(info.summary, "HTTP/1.1 200 OK");
        assert!(info.http_features.contains("HTTP/1.1"));
        assert!(info.http_features.contains("X-Powered-By: Engine/8.2"));
        assert!(info.http_features.contains("Location: /login"));
        assert!(info.http_features.contains("Content-Type: text/html"));
        assert!(parse_http(b"HTTP/1.1 200 OK\r\nServer: Product/1.24.0").is_none());
        assert!(parse_http(b"OTHER-1.0\r\n\r\n").is_none());
        for (server, expected) in [
            ("Product/2.4.58 (Ubuntu)", "Product 2.4.58"),
            ("Tool/10.0", "Tool 10.0"),
            ("singleword", "singleword"),
            ("Suite/2.2.3 Runtime/3.10.6", "Suite 2.2.3"),
        ] {
            let response = format!("HTTP/1.1 200 OK\r\nServer: {server}\r\n\r\n");
            let info = parse_http(response.as_bytes()).unwrap();
            assert_eq!(info.version, expected, "{server}");
        }
        let response = b"HTTP/1.1 200 OK\r\nX-Powered-By: Engine/8.2\r\n\r\n";
        let info = parse_http(response).unwrap();
        assert_eq!(info.version, "Engine 8.2");
        assert!(info.server.is_empty());
    }

    #[tokio::test]
    async fn accumulates_split_text_banner() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.write_all(b"SSH-2.0-").await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = stream.write_all(b"OpenSSH_9.6p1\r\n").await;
        });
        let stream = TcpStream::connect(addr).await.unwrap();
        let info = identify(stream, addr, None).await;
        assert_eq!(info.kind, "SSH");
        assert_eq!(info.version, "OpenSSH 9.6p1");
        assert_eq!(info.description(), "SSH · OpenSSH 9.6p1");
    }

    #[tokio::test]
    async fn probes_loopback_http_service() {
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = http.accept().await.unwrap();
            let mut request = [0u8; 256];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\nServer: TestServer/1.0\r\n\r\n")
                .await;
        });
        let info = probe_http(http_addr, Instant::now() + Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(
            (info.kind.as_str(), info.http_status.as_str()),
            ("HTTP", "403")
        );
        assert_eq!(info.server, "TestServer/1.0");
        assert_eq!(info.version, "TestServer 1.0");
    }

    #[tokio::test]
    async fn identifies_tls_before_plain_http_probe() {
        let cert = CertificateDer::from(STANDARD.decode(CERT).unwrap());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(STANDARD.decode(KEY).unwrap()));
        #[expect(deprecated, reason = "沿用工程的 ring TLS 提供者")]
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let mut first = [0u8; 1];
                    let count = stream.peek(&mut first).await.unwrap_or(0);
                    if count > 0 && first[0] == 0x16 {
                        if let Ok(tls) = acceptor.accept(stream).await {
                            drop(tls);
                        }
                    } else {
                        let _ = stream
                            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    }
                });
            }
        });
        let stream = TcpStream::connect(addr).await.unwrap();
        let info = identify(stream, addr, connector()).await;
        assert_eq!(info.kind, "TLS");
        server.abort();
    }

    #[tokio::test]
    async fn probes_loopback_tls_and_https() {
        let cert = CertificateDer::from(STANDARD.decode(CERT).unwrap());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(STANDARD.decode(KEY).unwrap()));
        #[expect(deprecated, reason = "沿用工程的 ring TLS 提供者")]
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = acceptor.accept(stream).await.unwrap();
            let mut request = [0u8; 256];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nServer: Secure/2.0\r\n\r\n")
                .await;
        });
        let connector = connector().unwrap();
        let info = probe_tls(addr, &connector, Instant::now() + Duration::from_secs(3))
            .await
            .unwrap();
        assert_eq!(info.kind, "HTTPS");
        assert!(
            info.tls_protocol.starts_with("TLS 1."),
            "{}",
            info.tls_protocol
        );
        assert_eq!(info.http_status, "200");
        assert_eq!(info.server, "Secure/2.0");
        assert_eq!(info.version, "Secure 2.0");
    }
}
