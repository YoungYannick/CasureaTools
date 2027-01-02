use super::service::{self, Info, Options};
use crate::{services::config::OpenPortSettings, tools::Issue};
use std::{
    collections::HashSet,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    task::JoinSet,
    time::{Instant, timeout},
};
use tokio_rustls::TlsConnector;

pub(super) const MAX_PROBES: usize = 262_144;
pub(super) const MAX_BUDGET_SECS: u64 = 30 * 60;
pub(super) const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const JOB_TIMEOUT: Duration = Duration::from_secs(32 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RemoteResult {
    pub address: Ipv4Addr,
    pub port: u16,
    pub info: Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Address(Ipv4Addr),
    Cidr { start: u32, count: u32 },
    Domain(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    entries: Vec<Entry>,
}

impl Target {
    pub fn fixed_count(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| match entry {
                Entry::Address(_) => 1,
                Entry::Cidr { count, .. } => u64::from(*count),
                Entry::Domain(_) => 0,
            })
            .sum()
    }

    pub fn has_domains(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry, Entry::Domain(_)))
    }
}

fn valid_domain(text: &str) -> bool {
    let candidate = text.trim().trim_end_matches('.');
    if candidate.is_empty() || candidate.len() > 253 {
        return false;
    }
    if candidate.contains("://")
        || candidate.contains('/')
        || candidate.contains('@')
        || candidate.contains('_')
    {
        return false;
    }
    let labels = candidate.split('.').collect::<Vec<_>>();
    if labels.len() < 2 {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }) && labels
        .iter()
        .any(|label| label.bytes().any(|byte| byte.is_ascii_alphabetic()))
}

fn parse_entry(value: &str) -> Result<Entry, Issue> {
    if value.contains("://") {
        return Err(Issue::new("port.target_invalid"));
    }
    if value.contains(':') {
        return Err(Issue::new("port.ipv4_only"));
    }
    if let Some((address, prefix)) = value.split_once('/') {
        if prefix.is_empty() || !prefix.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Issue::new("port.target_invalid"));
        }
        let address = address
            .parse::<Ipv4Addr>()
            .map_err(|_| Issue::new("port.target_invalid"))?;
        let prefix = prefix
            .parse::<u8>()
            .map_err(|_| Issue::new("port.target_invalid"))?;
        if prefix > 32 {
            return Err(Issue::new("port.target_invalid"));
        }
        let count = 1u64 << (32 - prefix);
        if count > MAX_PROBES as u64 {
            return Err(Issue::new("port.too_many"));
        }
        let base = u32::from(address);
        let mask = if prefix == 0 {
            0
        } else {
            !((1u32 << (32 - prefix)) - 1)
        };
        return Ok(Entry::Cidr {
            start: base & mask,
            count: count as u32,
        });
    }
    if let Ok(address) = value.parse::<Ipv4Addr>() {
        return Ok(Entry::Address(address));
    }
    if valid_domain(value) {
        return Ok(Entry::Domain(value.to_string()));
    }
    Err(Issue::new("port.target_invalid"))
}

pub(super) fn parse_target(text: &str) -> Result<Target, Issue> {
    let value = text.trim();
    if value.is_empty() {
        return Err(Issue::new("port.target_required"));
    }
    if value.len() > OpenPortSettings::MAX_TARGET_LEN {
        return Err(Issue::new("tool.limit"));
    }
    let mut entries = Vec::new();
    let mut fixed = 0u64;
    for item in value.split([',', '，']) {
        let item = item.trim();
        if item.is_empty() {
            return Err(Issue::new("port.target_invalid"));
        }
        let entry = parse_entry(item)?;
        fixed += match &entry {
            Entry::Address(_) => 1,
            Entry::Cidr { count, .. } => u64::from(*count),
            Entry::Domain(_) => 0,
        };
        if fixed > MAX_PROBES as u64 {
            return Err(Issue::new("port.too_many"));
        }
        entries.push(entry);
    }
    Ok(Target { entries })
}

pub(super) fn parse_ports(text: &str) -> Result<Vec<u16>, Issue> {
    if text.len() > OpenPortSettings::MAX_PORTS_LEN {
        return Err(Issue::new("tool.limit"));
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(Issue::new("port.range_required"));
    }
    let mut selected = vec![false; 65536];
    let number = |value: &str| {
        let value = value.trim();
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Issue::new("port.invalid"));
        }
        value
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| Issue::new("port.invalid"))
    };
    for item in text.split([',', '，']) {
        let (low, high) = item.split_once('-').unwrap_or((item, item));
        let (low, high) = (number(low)?, number(high)?);
        if low > high {
            return Err(Issue::new("port.invalid"));
        }
        selected[usize::from(low)..=usize::from(high)].fill(true);
    }
    Ok((1..=u16::MAX)
        .filter(|port| selected[usize::from(*port)])
        .collect())
}

pub(super) fn ipv4_only(addresses: impl IntoIterator<Item = SocketAddr>) -> Vec<Ipv4Addr> {
    let mut output = Vec::new();
    for address in addresses {
        if let SocketAddr::V4(address) = address {
            let ip = *address.ip();
            if !output.contains(&ip) {
                output.push(ip);
            }
        }
    }
    output
}

pub(super) async fn resolve_domain(domain: &str, limit: Duration) -> Result<Vec<Ipv4Addr>, Issue> {
    let resolved = timeout(limit, tokio::net::lookup_host((domain, 80)))
        .await
        .map_err(|_| Issue::new("port.dns_failed"))?
        .map_err(|_| Issue::new("port.dns_failed"))?;
    let addresses = ipv4_only(resolved);
    if addresses.is_empty() {
        return Err(Issue::new("port.dns_empty"));
    }
    if addresses.len() > MAX_PROBES {
        return Err(Issue::new("port.too_many"));
    }
    Ok(addresses)
}

fn push_address(addresses: &mut Vec<Ipv4Addr>, seen: &mut HashSet<Ipv4Addr>, address: Ipv4Addr) {
    if seen.insert(address) {
        addresses.push(address);
    }
}

pub(super) async fn resolve_target(
    target: &Target,
    limit: Duration,
) -> Result<Vec<Ipv4Addr>, Issue> {
    let deadline = Instant::now() + limit;
    let mut addresses = Vec::new();
    let mut seen = HashSet::new();
    for entry in &target.entries {
        match entry {
            Entry::Address(address) => push_address(&mut addresses, &mut seen, *address),
            Entry::Cidr { start, count } => {
                if addresses.len() + *count as usize > MAX_PROBES {
                    return Err(Issue::new("port.too_many"));
                }
                for offset in 0..*count {
                    push_address(&mut addresses, &mut seen, Ipv4Addr::from(start + offset));
                }
            }
            Entry::Domain(domain) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Issue::new("port.dns_failed"));
                }
                let resolved = resolve_domain(domain, remaining).await?;
                if addresses.len() + resolved.len() > MAX_PROBES {
                    return Err(Issue::new("port.too_many"));
                }
                for address in resolved {
                    push_address(&mut addresses, &mut seen, address);
                }
            }
        }
        if addresses.len() > MAX_PROBES {
            return Err(Issue::new("port.too_many"));
        }
    }
    if addresses.is_empty() {
        return Err(Issue::new("port.target_invalid"));
    }
    Ok(addresses)
}

pub(super) fn total_probes(addresses: usize, ports: usize) -> Result<usize, Issue> {
    if addresses == 0 || ports == 0 {
        return Err(Issue::new("port.target_invalid"));
    }
    let total = addresses
        .checked_mul(ports)
        .ok_or_else(|| Issue::new("port.too_many"))?;
    if total > MAX_PROBES {
        return Err(Issue::new("port.too_many"));
    }
    Ok(total)
}

pub(super) fn check_budget(
    probes: usize,
    concurrency: usize,
    timeout_ms: u16,
    service: bool,
) -> Result<(), Issue> {
    let per_probe_ms = u64::from(timeout_ms) + if service { service::BUDGET_MS } else { 0 };
    let rounds = probes.div_ceil(concurrency.max(1)) as u64;
    let worst_ms = rounds
        .checked_mul(per_probe_ms)
        .and_then(|value| value.checked_add(30_000))
        .ok_or_else(|| Issue::new("port.budget"))?;
    if worst_ms > MAX_BUDGET_SECS * 1000 {
        return Err(Issue::new("port.budget"));
    }
    Ok(())
}

pub(super) struct Request {
    pub addresses: Vec<Ipv4Addr>,
    pub ports: Vec<u16>,
    pub concurrency: usize,
    pub timeout: Duration,
    pub options: Options,
}

async fn probe(
    address: Ipv4Addr,
    port: u16,
    connect_timeout: Duration,
    options: Options,
    tls: Option<TlsConnector>,
) -> Option<RemoteResult> {
    let socket = SocketAddr::from((address, port));
    let stream = timeout(connect_timeout, TcpStream::connect(socket))
        .await
        .ok()?
        .ok()?;
    let info = if options.any() {
        service::identify(stream, socket, tls).await
    } else {
        Info::default()
    };
    Some(RemoteResult {
        address,
        port,
        info,
    })
}

pub(super) async fn scan(
    request: &Request,
    tls: Option<TlsConnector>,
    check: impl Fn() -> Result<(), Issue>,
    mut progress: impl FnMut(&[RemoteResult], usize, usize),
) -> Result<Vec<RemoteResult>, Issue> {
    let ports = request.ports.len();
    let total = request
        .addresses
        .len()
        .checked_mul(ports)
        .ok_or_else(|| Issue::new("port.too_many"))?;
    let mut results = Vec::new();
    let mut completed = 0usize;
    let mut next = 0usize;
    let mut running = JoinSet::new();
    let interval = Duration::from_millis(120);
    let mut refresh = Instant::now();
    let mut reported = 0usize;
    check()?;
    progress(&[], 0, total);
    loop {
        check()?;
        while running.len() < request.concurrency && next < total {
            let address = request.addresses[next / ports];
            let port = request.ports[next % ports];
            next += 1;
            let connect_timeout = request.timeout;
            let options = request.options;
            let tls = tls.clone();
            running.spawn(async move { probe(address, port, connect_timeout, options, tls).await });
        }
        if running.is_empty() {
            break;
        }
        match timeout(interval, running.join_next()).await {
            Ok(Some(Ok(result))) => {
                completed += 1;
                if let Some(result) = result {
                    results.push(result);
                }
            }
            Ok(Some(Err(_))) => return Err(Issue::new("tool.failed")),
            Ok(None) => {}
            Err(_) => {}
        }
        if completed != reported && refresh.elapsed() >= interval {
            results.sort_unstable_by_key(|result| (u32::from(result.address), result.port));
            progress(&results, completed, total);
            refresh = Instant::now();
            reported = completed;
        }
    }
    results.sort_unstable_by_key(|result| (u32::from(result.address), result.port));
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_cidr_multiple_and_domain_targets() {
        let single = parse_target(" 127.0.0.1 ").unwrap();
        assert_eq!(
            single.entries,
            vec![Entry::Address(Ipv4Addr::new(127, 0, 0, 1))]
        );
        let cidr = parse_target("192.168.1.5/24").unwrap();
        assert_eq!(
            cidr.entries,
            vec![Entry::Cidr {
                start: u32::from(Ipv4Addr::new(192, 168, 1, 0)),
                count: 256
            }]
        );
        let wide = parse_target("10.0.0.0/16").unwrap();
        assert_eq!(wide.fixed_count(), 65_536);
        let single_cidr = parse_target("10.0.0.9/32").unwrap();
        assert_eq!(
            single_cidr.entries,
            vec![Entry::Cidr {
                start: u32::from(Ipv4Addr::new(10, 0, 0, 9)),
                count: 1
            }]
        );
        let multiple = parse_target("192.168.1.2, 10.0.0.0/24，Example.COM").unwrap();
        assert_eq!(multiple.entries.len(), 3);
        assert_eq!(multiple.fixed_count(), 257);
        assert!(multiple.has_domains());
        assert_eq!(
            parse_target("Example.COM").unwrap(),
            Target {
                entries: vec![Entry::Domain("Example.COM".into())]
            }
        );
        for (text, key) in [
            ("", "port.target_required"),
            (",", "port.target_invalid"),
            ("192.168.1.2,", "port.target_invalid"),
            ("::1", "port.ipv4_only"),
            ("[::1]", "port.ipv4_only"),
            ("2001:db8::/64", "port.ipv4_only"),
            ("192.168.1.2,::1", "port.ipv4_only"),
            ("192.168.1.0/33", "port.target_invalid"),
            ("192.168.1.0/abc", "port.target_invalid"),
            ("192.168.1.0/", "port.target_invalid"),
            ("192.168.1.0/13", "port.too_many"),
            ("192.168.1.0/0", "port.too_many"),
            ("192.168.1", "port.target_invalid"),
            ("999.1.1.1", "port.target_invalid"),
            ("localhost", "port.target_invalid"),
            ("https://example.com", "port.target_invalid"),
            ("bad_domain.com", "port.target_invalid"),
            ("-bad.com", "port.target_invalid"),
        ] {
            assert_eq!(parse_target(text).unwrap_err().key(), key, "{text}");
        }
    }

    #[tokio::test]
    async fn resolves_fixed_targets_and_deduplicates() {
        let target = parse_target("127.0.0.1, 127.0.0.1/32, 127.0.0.0/30").unwrap();
        let addresses = resolve_target(&target, Duration::from_secs(1))
            .await
            .unwrap();
        assert_eq!(
            addresses,
            vec![
                Ipv4Addr::new(127, 0, 0, 1),
                Ipv4Addr::new(127, 0, 0, 0),
                Ipv4Addr::new(127, 0, 0, 2),
                Ipv4Addr::new(127, 0, 0, 3),
            ]
        );
    }

    #[test]
    fn parses_port_lists_and_enforces_probe_limits() {
        assert_eq!(
            parse_ports("80,443，8000-8002,443").unwrap(),
            vec![80, 443, 8000, 8001, 8002]
        );
        assert_eq!(parse_ports("65535").unwrap(), vec![65535]);
        assert_eq!(parse_ports("").unwrap_err().key(), "port.range_required");
        for bad in ["0", "65536", "5-2", "1,,2", "abc", "80-", "-80", "+80"] {
            assert_eq!(parse_ports(bad).unwrap_err().key(), "port.invalid", "{bad}");
        }
        assert_eq!(
            parse_ports(&"1,".repeat(5000)).unwrap_err().key(),
            "tool.limit"
        );
        assert_eq!(total_probes(262_144, 1).unwrap(), 262_144);
        assert_eq!(total_probes(262_145, 1).unwrap_err().key(), "port.too_many");
        assert_eq!(total_probes(256, 1024).unwrap(), 262_144);
        assert_eq!(total_probes(256, 1025).unwrap_err().key(), "port.too_many");
        assert_eq!(total_probes(1, 65535).unwrap(), 65535);
        assert_eq!(total_probes(0, 1).unwrap_err().key(), "port.target_invalid");
    }

    #[test]
    fn filters_ipv4_addresses_and_checks_budget() {
        let addresses = ipv4_only([
            "[::1]:80".parse().unwrap(),
            "192.0.2.2:80".parse().unwrap(),
            "192.0.2.1:80".parse().unwrap(),
            "192.0.2.2:443".parse().unwrap(),
        ]);
        assert_eq!(
            addresses,
            vec![Ipv4Addr::new(192, 0, 2, 2), Ipv4Addr::new(192, 0, 2, 1)]
        );
        assert!(check_budget(65_535, 200, 350, false).is_ok());
        assert_eq!(
            check_budget(65_535, 1, 350, false).unwrap_err().key(),
            "port.budget"
        );
        assert!(check_budget(262_144, 1024, 350, true).is_ok());
        assert_eq!(
            check_budget(262_144, 200, 350, true).unwrap_err().key(),
            "port.budget"
        );
    }

    #[tokio::test]
    async fn scans_open_and_closed_loopback_ports() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_port = listener.local_addr().unwrap().port();
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        let request = Request {
            addresses: vec![Ipv4Addr::LOCALHOST],
            ports: vec![open_port, closed_port],
            concurrency: 4,
            timeout: Duration::from_millis(300),
            options: Options::default(),
        };
        let results = scan(&request, None, || Ok(()), |_, _, _| {}).await.unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].port, open_port);
        assert_eq!(results[0].address, Ipv4Addr::LOCALHOST);
        assert_eq!(
            scan(
                &request,
                None,
                || Err(Issue::new("tool.cancelled")),
                |_, _, _| {}
            )
            .await
            .unwrap_err()
            .key(),
            "tool.cancelled"
        );
    }
}
