use crate::tools::{Issue, TEXT_LIMIT};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use percent_encoding::percent_decode_str;
use reqwest::Url;

pub(super) const PROTOCOLS: [&str; 4] = ["HTTP", "HTTPS", "SOCKS4", "SOCKS5"];
const DEFAULT_CANDIDATES: [&str; 4] = ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"];
const INVALID: &str = "@proxy.format";
const INVALID_AUTH: &str = "@proxy.credentials_format";
const LIMIT: usize = 4096;

// 连接地址只保留协议、主机和端口，用户名与密码作为独立结果列
#[derive(Clone)]
pub(super) struct Endpoint {
    pub protocol: &'static str,
    pub candidates: Vec<&'static str>,
    pub address: String,
    pub username: String,
    pub password: String,
}

impl Endpoint {
    pub(super) fn host(&self) -> &str {
        self.address
            .rsplit_once(':')
            .map_or(self.address.as_str(), |(host, _)| host)
            .trim_matches(['[', ']'])
    }

    pub(super) fn port(&self) -> &str {
        self.address.rsplit_once(':').map_or("", |(_, port)| port)
    }
}

pub(super) struct Entry {
    pub line: usize,
    pub endpoint: Result<Endpoint, &'static str>,
}

pub(super) fn parse(
    text: &str,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Vec<Entry>, Issue> {
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    let mut entries = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i % 64 == 0 {
            check()?;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if entries.len() == LIMIT {
            return Err(Issue::new("proxy.limit"));
        }
        entries.push(Entry {
            line: i + 1,
            endpoint: parse_line(line),
        });
    }
    if entries.is_empty() {
        return Err(Issue::new("proxy.empty"));
    }
    Ok(entries)
}

fn parse_line(line: &str) -> Result<Endpoint, &'static str> {
    if line.len() > 8192 {
        return Err("@proxy.long");
    }
    // 方括号也可能属于 IPv6，仅剥离后接空白的时间戳
    let line = line
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .filter(|(_, rest)| rest.starts_with(char::is_whitespace))
        .map_or(line, |(_, rest)| rest.trim_start());
    if let Some((prefix, rest)) = line.split_once("IP:")
        && (prefix.is_empty() || prefix.ends_with([' ', '\t', '|']))
    {
        let protocol = prefix.trim_end_matches([' ', '\t', '|']);
        let (host, port) = rest.split_once("端口:").ok_or(INVALID)?;
        let (port, tail) = port
            .trim_start()
            .split_once(char::is_whitespace)
            .unwrap_or((port.trim(), ""));
        let (fields, link) = tail
            .rsplit_once("链接")
            .or_else(|| tail.rsplit_once("鏈接"))
            .filter(|(_, value)| value.starts_with([':', '：', ' ']))
            .unwrap_or((tail, ""));
        let scheme = if protocol.is_empty() {
            link.trim_start_matches([':', '：', ' '])
                .split_once("://")
                .map_or("", |(s, _)| s)
        } else {
            protocol
        };
        return endpoint(
            scheme,
            &format!("{}:{port}", host.trim()),
            false,
            named_credentials(fields.trim_start_matches([' ', '\t', '|']))?,
        );
    }
    let (value, tail) = line.split_once('|').unwrap_or((line, ""));
    if !tail.is_empty() && !tail.trim_start().starts_with("用户名:") {
        return Err(INVALID_AUTH);
    }
    let value = value.trim_end();
    let (scheme, address, explicit) = value
        .split_once("://")
        .map_or(("", value, false), |(scheme, address)| {
            (scheme, address, true)
        });
    let address = address.strip_suffix('/').unwrap_or(address);
    let (auth, authority) = address
        .rsplit_once('@')
        .map_or((None, address), |(value, addr)| (Some(value), addr));
    let credentials = match auth {
        Some(value) if explicit => url_credentials(value)?,
        Some(value) => split_credentials(value)?,
        None => named_credentials(tail)?,
    };
    endpoint(scheme, authority, explicit, credentials)
}

fn candidates(scheme: &str) -> (&'static str, Vec<&'static str>) {
    let explicit = PROTOCOLS
        .into_iter()
        .find(|value| value.eq_ignore_ascii_case(scheme));
    let socks = scheme.eq_ignore_ascii_case("socks");
    let mut protocols = Vec::with_capacity(4);
    if let Some(protocol) = explicit {
        protocols.push(protocol);
    }
    if socks {
        protocols.extend(["SOCKS5", "SOCKS4"]);
    }
    let fallback = match explicit {
        Some("HTTP" | "HTTPS") => ["HTTP", "HTTPS", "SOCKS5", "SOCKS4"],
        _ => DEFAULT_CANDIDATES,
    };
    for protocol in fallback {
        if !protocols.contains(&protocol) {
            protocols.push(protocol);
        }
    }
    let label = if socks {
        "SOCKS"
    } else {
        explicit.unwrap_or("UNKNOWN")
    };
    (label, protocols)
}

// 旧版文本中的凭据是原文，链接及竖线后的附加信息不属于密码
fn named_credentials(fields: &str) -> Result<(String, String), &'static str> {
    let fields = fields.split('|').next().unwrap_or_default().trim();
    if !fields.contains("用户名:") && !fields.contains("密码:") {
        return Ok(Default::default());
    }
    let (username, password) = fields
        .strip_prefix("用户名:")
        .and_then(|pair| pair.split_once("密码:"))
        .ok_or(INVALID_AUTH)?;
    Ok((username.trim().to_owned(), password.trim().to_owned()))
}

fn split_credentials(value: &str) -> Result<(String, String), &'static str> {
    let (username, password) = value.split_once(':').ok_or(INVALID_AUTH)?;
    Ok((username.to_owned(), password.to_owned()))
}

fn url_credentials(value: &str) -> Result<(String, String), &'static str> {
    if value.contains(['?', '#', '\\'])
        || value.contains(char::is_whitespace)
        || (value.contains('/') && value.contains(':'))
    {
        return Err(INVALID_AUTH);
    }
    let decode = |part: &str| {
        percent_decode_str(part)
            .decode_utf8()
            .map(|text| text.into_owned())
            .map_err(|_| INVALID_AUTH)
    };
    if let Some((username, password)) = value.split_once(':') {
        return Ok((decode(username)?, decode(password)?));
    }
    let decoded = decode(value)?;
    if decoded.contains(':') {
        return split_credentials(&decoded);
    }
    // 原版还允许把整个“用户名:密码”按 Base64 编码并省略末尾的填充
    let engine = if decoded.ends_with('=') {
        STANDARD
    } else {
        STANDARD_NO_PAD
    };
    let bytes = engine
        .decode(decoded.as_bytes())
        .map_err(|_| INVALID_AUTH)?;
    split_credentials(std::str::from_utf8(&bytes).map_err(|_| INVALID_AUTH)?)
}

fn endpoint(
    scheme: &str,
    address: &str,
    explicit: bool,
    (username, password): (String, String),
) -> Result<Endpoint, &'static str> {
    let (protocol, candidates) = candidates(scheme);
    if username.contains(char::is_control) || password.contains(char::is_control) {
        return Err(INVALID_AUTH);
    }
    let authority = address.rsplit_once(']').map_or(address, |(_, port)| port);
    if address.contains(['@', '/', '?', '#', '\\', '%'])
        || address.contains(char::is_whitespace)
        || address.chars().any(char::is_control)
        || address.starts_with(':')
        || authority.ends_with(':')
        || (!explicit && !authority.contains(':'))
    {
        return Err(INVALID);
    }
    let parse_scheme = if protocol == "HTTPS" { "https" } else { "http" };
    let url = Url::parse(&format!("{parse_scheme}://{address}")).map_err(|_| INVALID)?;
    let host = url.host_str().ok_or(INVALID)?;
    if !host.starts_with('[')
        && (host.len() > 253
            || host.trim_end_matches('.').split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
    {
        return Err(INVALID);
    }
    let has_port = authority
        .rsplit_once(':')
        .is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    let port = if has_port {
        url.port_or_known_default()
    } else {
        match protocol {
            "HTTP" => Some(80),
            "HTTPS" => Some(443),
            _ => None,
        }
    }
    .ok_or(INVALID)?;
    if port == 0 {
        return Err(INVALID);
    }
    Ok(Endpoint {
        protocol,
        candidates,
        address: format!("{host}:{port}"),
        username,
        password,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_separate_from_the_display_address() {
        let rows = parse(
            "[12:00] Socks4 | IP: proxy.test 端口: 1080 用户名: name 密码: key | 出口IP: 192.0.2.1\n\
             \nhttps://name:key@proxy.test/\n[::1]:8080\nHTTP://proxy.test\nsocks5://proxy.test:3128",
            || Ok(()),
        )
        .unwrap();
        assert_eq!(rows[1].line, 3);
        let endpoints = rows
            .iter()
            .map(|row| row.endpoint.as_ref().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(endpoints[0].address, "proxy.test:1080");
        assert_eq!(endpoints[0].protocol, "SOCKS4");
        assert_eq!(endpoints[1].address, "proxy.test:443");
        for ep in &endpoints[..2] {
            assert_eq!(ep.username, "name");
            assert_eq!(ep.password, "key");
        }
        assert_eq!(endpoints[2].address, "[::1]:8080");
        assert_eq!(endpoints[2].protocol, "UNKNOWN");
        assert_eq!(
            endpoints[2].candidates,
            ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"]
        );
        assert!(endpoints[2].username.is_empty() && endpoints[2].password.is_empty());
        assert_eq!(endpoints[3].address, "proxy.test:80");
        assert_eq!(endpoints[4].address, "proxy.test:3128");
    }

    #[test]
    fn url_and_text_credentials_use_the_original_encodings() {
        for (line, user, pass) in [
            (
                "http://u%40mail:p%40ss%2F%25%3A%23+@proxy.test:80",
                "u@mail",
                "p@ss/%:#+",
            ),
            ("https://u%3Ap%3Ass@proxy.test:80", "u", "p:ss"),
            ("socks5://u%3Aa:p%3Ass@proxy.test:80", "u:a", "p:ss"),
            ("socks5://dXNlcjpwYXNz@proxy.test:80", "user", "pass"),
            ("http://dTpwYQ==@proxy.test:80", "u", "pa"),
            ("http://dTpwYQ@proxy.test:80", "u", "pa"),
            ("u:literal%21:p@proxy.test:80", "u", "literal%21:p"),
            (
                "[12:00] HTTPS://proxy.test:80 | 用户名: 用户 密码: 口 令 | 状态: 正常",
                "用户",
                "口 令",
            ),
            (
                "HTTP IP: proxy.test 端口: 80 用户名: u 密码: pass 链接：http://proxy.test:80 | 国家: ??",
                "u",
                "pass",
            ),
        ] {
            let ep = parse_line(line).unwrap_or_else(|error| panic!("{line}: {error}"));
            assert_eq!(ep.address, "proxy.test:80");
            assert_eq!(ep.username, user);
            assert_eq!(ep.password, pass);
        }
    }

    #[test]
    fn legacy_socks_link_keeps_the_explicit_record_version() {
        let line = "socks://dTpwYQ==@proxy.test:80";
        let ep = parse_line(line).unwrap_or_else(|error| panic!("{line}: {error}"));
        assert_eq!(ep.protocol, "SOCKS");
        assert_eq!(ep.candidates, ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"]);
        let line = format!("Socks4 IP: proxy.test 端口: 80 用户名: u 密码: pa 链接: {line}");
        let ep = parse_line(&line).unwrap_or_else(|error| panic!("{line}: {error}"));
        assert_eq!(ep.protocol, "SOCKS4");
        assert_eq!(ep.candidates, ["SOCKS4", "SOCKS5", "HTTP", "HTTPS"]);
        assert_eq!(ep.password, "pa");
    }

    #[test]
    fn unknown_and_unsupported_protocols_use_python_fallback_order() {
        assert_eq!(
            parse_line("proxy.test:1080").unwrap().candidates,
            ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"]
        );
        assert_eq!(
            parse_line("ftp://proxy.test:21").unwrap().candidates,
            ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"]
        );
        assert_eq!(
            parse_line("http://proxy.test:80").unwrap().candidates,
            ["HTTP", "HTTPS", "SOCKS5", "SOCKS4"]
        );
        assert_eq!(
            parse_line("https://proxy.test:443").unwrap().candidates,
            ["HTTPS", "HTTP", "SOCKS5", "SOCKS4"]
        );
        assert_eq!(
            parse_line("socks5://proxy.test:1080").unwrap().candidates,
            ["SOCKS5", "SOCKS4", "HTTP", "HTTPS"]
        );
    }

    #[test]
    fn long_socks5_credentials_can_still_fall_back_to_other_protocols() {
        let max = "字".repeat(85);
        let line = format!("{max}:{max}@[::1]:1080");
        assert!(parse_line(&line).is_ok());
        for line in [
            format!("u:{max}%21@host:1080"),
            format!("{max}a:p@host:1080"),
        ] {
            assert!(parse_line(&format!("socks5://{line}")).is_ok());
            assert!(parse_line(&line).is_ok());
        }
    }

    #[test]
    fn invalid_entries_never_echo_input_or_hide_valid_lines() {
        for line in [
            "secret",
            "secret:0",
            "secret:65536",
            "http://secret:",
            "http://example.org/secret",
            "https://example.org?secret",
            "出口IP: secret 端口: 80",
            "http://user:secret%00@proxy.test",
            "http://user:%FFsecret@proxy.test",
            "http://secret!@proxy.test",
            "https://proxy.test | 用户名: secret",
        ] {
            let rows = parse(&format!("{line}\nlocalhost:1080"), || Ok(())).unwrap();
            assert!(matches!(rows[0].endpoint, Err(INVALID | INVALID_AUTH)));
            assert!(rows[1].endpoint.is_ok());
        }
        assert!(parse(&"a:1\n".repeat(LIMIT + 1), || Ok(())).is_err());
        assert!(parse("a:1", || Err(Issue::new("tool.cancelled"))).is_err());
    }
}
