use num_bigint::BigUint;
use std::net::{Ipv4Addr, Ipv6Addr};

const INPUT_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

impl Family {
    pub fn bits(self) -> u8 {
        match self {
            Self::V4 => 32,
            Self::V6 => 128,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubnetError {
    Empty,
    InvalidAddress,
    InvalidPrefix(u8),
    TooLong,
}

impl SubnetError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Empty => "subnet.empty",
            Self::InvalidAddress => "subnet.invalid_address",
            Self::InvalidPrefix(_) => "subnet.invalid_prefix",
            Self::TooLong => "subnet.too_long",
        }
    }

    pub fn max(self) -> Option<u8> {
        match self {
            Self::InvalidPrefix(max) => Some(max),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubnetInfo {
    pub family: Family,
    pub prefix: u8,
    pub normalized: String,
    pub network: String,
    pub broadcast: Option<String>,
    pub mask: Option<String>,
    pub wildcard: Option<String>,
    pub first: String,
    pub last: String,
    pub usable: String,
    pub usable_note: String,
    pub total: String,
    pub total_note: String,
    pub kind: &'static str,
}

fn scientific(decimal: &str) -> String {
    if decimal.len() <= 9 {
        return String::new();
    }
    let exponent = decimal.len() - 1;
    let value = decimal.parse::<f64>().unwrap_or(0.0);
    let mantissa = value / 10f64.powi(exponent as i32);
    format!("≈ {mantissa:.4} × 10^{exponent}")
}

fn format_v6(address: Ipv6Addr, full: bool) -> String {
    if !full {
        return address.to_string();
    }
    address
        .segments()
        .iter()
        .map(|segment| format!("{segment:04x}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn classify(
    network: u128,
    prefix: u8,
    ranges: &[(u128, u8, &'static str)],
    fallback: &'static str,
) -> &'static str {
    if prefix == 0 {
        return "subnet.kind_any";
    }
    for &(base, bits, kind) in ranges {
        if (network ^ base).leading_zeros() >= u32::from(prefix.min(bits)) {
            return if prefix < bits {
                "subnet.kind_mixed"
            } else {
                kind
            };
        }
    }
    fallback
}

fn classify_v4(network: u32, prefix: u8) -> &'static str {
    let range =
        |address: [u8; 4], bits, key| (u128::from(u32::from_be_bytes(address)) << 96, bits, key);
    classify(
        u128::from(network) << 96,
        prefix,
        &[
            range([0, 0, 0, 0], 8, "subnet.kind_this_network"),
            range([10, 0, 0, 0], 8, "subnet.kind_private"),
            range([100, 64, 0, 0], 10, "subnet.kind_shared"),
            range([127, 0, 0, 0], 8, "subnet.kind_loopback"),
            range([169, 254, 0, 0], 16, "subnet.kind_link_local"),
            range([172, 16, 0, 0], 12, "subnet.kind_private"),
            range([192, 168, 0, 0], 16, "subnet.kind_private"),
            range([192, 0, 2, 0], 24, "subnet.kind_documentation"),
            range([198, 51, 100, 0], 24, "subnet.kind_documentation"),
            range([203, 0, 113, 0], 24, "subnet.kind_documentation"),
            range([198, 18, 0, 0], 15, "subnet.kind_benchmark"),
            range([224, 0, 0, 0], 4, "subnet.kind_multicast"),
            range([240, 0, 0, 0], 4, "subnet.kind_reserved"),
        ],
        "subnet.kind_public",
    )
}

fn classify_v6(network: u128, prefix: u8) -> &'static str {
    classify(
        network,
        prefix,
        &[
            (0, 128, "subnet.kind_unspecified"),
            (1, 128, "subnet.kind_loopback"),
            (0xffff << 32, 96, "subnet.kind_mapped"),
            (0x0064_ff9b << 96, 96, "subnet.kind_nat64"),
            (0x2001_0db8 << 96, 32, "subnet.kind_documentation"),
            (0xfc00 << 112, 7, "subnet.kind_unique_local"),
            (0xfe80 << 112, 10, "subnet.kind_link_local"),
            (0xff00 << 112, 8, "subnet.kind_multicast"),
            (0x2000 << 112, 3, "subnet.kind_global"),
        ],
        "subnet.kind_other",
    )
}

fn parse_prefix(text: Option<&str>, family: Family) -> Result<u8, SubnetError> {
    let Some(text) = text else {
        return Ok(family.bits());
    };
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(SubnetError::InvalidPrefix(family.bits()));
    }
    match text.parse::<u16>() {
        Ok(prefix) if prefix <= u16::from(family.bits()) => Ok(prefix as u8),
        _ => Err(SubnetError::InvalidPrefix(family.bits())),
    }
}

pub fn calculate(input: &str, full_groups: bool) -> Result<SubnetInfo, SubnetError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(SubnetError::Empty);
    }
    if text.len() > INPUT_LIMIT {
        return Err(SubnetError::TooLong);
    }
    let (address_text, prefix_text) = match text.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (text, None),
    };
    if address_text.is_empty() {
        return Err(SubnetError::InvalidAddress);
    }
    let family = if address_text.parse::<Ipv4Addr>().is_ok() {
        Family::V4
    } else if address_text.parse::<Ipv6Addr>().is_ok() {
        Family::V6
    } else {
        return Err(SubnetError::InvalidAddress);
    };
    let prefix = parse_prefix(prefix_text, family)?;
    match family {
        Family::V4 => {
            let address = address_text
                .parse::<Ipv4Addr>()
                .map_err(|_| SubnetError::InvalidAddress)?;
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            let network = u32::from(address) & mask;
            let broadcast = network | !mask;
            let total = 1u64 << (32 - prefix);
            let (first, last, usable) = match prefix {
                32 => (network, network, 1),
                31 => (network, broadcast, 2),
                _ => (network + 1, broadcast - 1, total - 2),
            };
            let total_text = total.to_string();
            let usable_text = usable.to_string();
            Ok(SubnetInfo {
                family,
                prefix,
                normalized: format!("{}/{}", Ipv4Addr::from(network), prefix),
                network: Ipv4Addr::from(network).to_string(),
                broadcast: Some(Ipv4Addr::from(broadcast).to_string()),
                mask: Some(Ipv4Addr::from(mask).to_string()),
                wildcard: Some(Ipv4Addr::from(!mask).to_string()),
                first: Ipv4Addr::from(first).to_string(),
                last: Ipv4Addr::from(last).to_string(),
                usable_note: scientific(&usable_text),
                usable: usable_text,
                total_note: scientific(&total_text),
                total: total_text,
                kind: classify_v4(network, prefix),
            })
        }
        Family::V6 => {
            let address = address_text
                .parse::<Ipv6Addr>()
                .map_err(|_| SubnetError::InvalidAddress)?;
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            let network = u128::from(address) & mask;
            let last = network | !mask;
            let total = BigUint::from(1u8) << usize::from(128 - prefix);
            let total_text = total.to_string();
            let network_address = Ipv6Addr::from(network);
            Ok(SubnetInfo {
                family,
                prefix,
                normalized: format!("{network_address}/{}", prefix),
                network: format_v6(network_address, full_groups),
                broadcast: None,
                mask: None,
                wildcard: None,
                first: format_v6(network_address, full_groups),
                last: format_v6(Ipv6Addr::from(last), full_groups),
                usable_note: scientific(&total_text),
                usable: total_text.clone(),
                total_note: scientific(&total_text),
                total: total_text,
                kind: classify_v6(network, prefix),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(input: &str) -> SubnetInfo {
        calculate(input, false).unwrap()
    }

    fn v6(input: &str) -> SubnetInfo {
        calculate(input, false).unwrap()
    }

    #[test]
    fn ipv4_normalizes_host_bits_and_reports_all_fields() {
        let info = v4("192.168.1.42/24");
        assert_eq!(info.normalized, "192.168.1.0/24");
        assert_eq!(info.network, "192.168.1.0");
        assert_eq!(info.broadcast.as_deref(), Some("192.168.1.255"));
        assert_eq!(info.mask.as_deref(), Some("255.255.255.0"));
        assert_eq!(info.wildcard.as_deref(), Some("0.0.0.255"));
        assert_eq!(
            (info.first.as_str(), info.last.as_str()),
            ("192.168.1.1", "192.168.1.254")
        );
        assert_eq!((info.usable.as_str(), info.total.as_str()), ("254", "256"));
        assert_eq!(info.prefix, 24);
        assert_eq!(info.kind, "subnet.kind_private");
        assert!(info.usable_note.is_empty() && info.total_note.is_empty());
    }

    #[test]
    fn ipv4_handles_point_to_point_host_and_default_prefixes() {
        let host = v4("192.168.1.42");
        assert_eq!(host.normalized, "192.168.1.42/32");
        assert_eq!(host.usable, "1");
        assert_eq!(
            (host.first.as_str(), host.last.as_str()),
            ("192.168.1.42", "192.168.1.42")
        );
        assert_eq!(host.broadcast.as_deref(), Some("192.168.1.42"));
        assert_eq!(host.mask.as_deref(), Some("255.255.255.255"));
        assert_eq!(host.wildcard.as_deref(), Some("0.0.0.0"));

        let link = v4("10.0.0.1/31");
        assert_eq!(link.normalized, "10.0.0.0/31");
        assert_eq!(link.usable, "2");
        assert_eq!(
            (link.first.as_str(), link.last.as_str()),
            ("10.0.0.0", "10.0.0.1")
        );
        assert_eq!(link.broadcast.as_deref(), Some("10.0.0.1"));

        let all = v4("0.0.0.0/0");
        assert_eq!(all.network, "0.0.0.0");
        assert_eq!(all.broadcast.as_deref(), Some("255.255.255.255"));
        assert_eq!(
            (all.first.as_str(), all.last.as_str()),
            ("0.0.0.1", "255.255.255.254")
        );
        assert_eq!(all.usable, "4294967294");
        assert_eq!(all.total, "4294967296");
        assert_eq!(all.usable_note, "≈ 4.2950 × 10^9");
        assert_eq!(all.kind, "subnet.kind_any");
    }

    #[test]
    fn ipv4_classifies_common_ranges() {
        for (input, kind) in [
            ("10.1.2.3/8", "subnet.kind_private"),
            ("10.1.2.3/7", "subnet.kind_mixed"),
            ("172.0.0.0/8", "subnet.kind_mixed"),
            ("172.16.0.1/12", "subnet.kind_private"),
            ("172.32.0.1/12", "subnet.kind_public"),
            ("127.0.0.1/8", "subnet.kind_loopback"),
            ("169.254.1.1/16", "subnet.kind_link_local"),
            ("100.64.0.1/10", "subnet.kind_shared"),
            ("224.0.0.1/4", "subnet.kind_multicast"),
            ("240.0.0.1/4", "subnet.kind_reserved"),
            ("192.0.2.1/24", "subnet.kind_documentation"),
            ("8.8.8.8/32", "subnet.kind_public"),
        ] {
            assert_eq!(v4(input).kind, kind, "{input}");
        }
    }

    #[test]
    fn ipv6_uses_big_integers_and_hides_ipv4_only_fields() {
        let info = v6("2001:db8::1/64");
        assert_eq!(info.normalized, "2001:db8::/64");
        assert_eq!(info.network, "2001:db8::");
        assert_eq!(info.first, "2001:db8::");
        assert_eq!(info.last, "2001:db8::ffff:ffff:ffff:ffff");
        assert_eq!(info.total, "18446744073709551616");
        assert_eq!(info.usable, "18446744073709551616");
        assert_eq!(info.total_note, "≈ 1.8447 × 10^19");
        assert!(info.broadcast.is_none() && info.mask.is_none() && info.wildcard.is_none());
        assert_eq!(info.kind, "subnet.kind_documentation");

        let all = v6("::/0");
        assert_eq!(all.normalized, "::/0");
        assert_eq!(all.total, "340282366920938463463374607431768211456");
        assert_eq!(all.total_note, "≈ 3.4028 × 10^38");
        assert_eq!(all.last, "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff");
        assert_eq!(all.kind, "subnet.kind_any");

        let loopback = v6("::1");
        assert_eq!(loopback.normalized, "::1/128");
        assert_eq!(
            (loopback.total.as_str(), loopback.usable.as_str()),
            ("1", "1")
        );
        assert_eq!(loopback.kind, "subnet.kind_loopback");
    }

    #[test]
    fn ipv6_full_groups_and_classification() {
        let full = calculate("2001:db8::1/64", true).unwrap();
        assert_eq!(full.network, "2001:0db8:0000:0000:0000:0000:0000:0000");
        assert_eq!(full.last, "2001:0db8:0000:0000:ffff:ffff:ffff:ffff");
        assert_eq!(full.normalized, "2001:db8::/64");
        for (input, kind) in [
            ("fe80::1/10", "subnet.kind_link_local"),
            ("fc00::1/7", "subnet.kind_unique_local"),
            ("ff02::1/8", "subnet.kind_multicast"),
            ("2400:cb00::1/32", "subnet.kind_global"),
            ("::ffff:192.168.1.1/120", "subnet.kind_mapped"),
            ("64:ff9b::1/96", "subnet.kind_nat64"),
            ("::/128", "subnet.kind_unspecified"),
            ("::/127", "subnet.kind_mixed"),
            ("::1/128", "subnet.kind_loopback"),
            ("2001:db8::/31", "subnet.kind_mixed"),
        ] {
            assert_eq!(v6(input).kind, kind, "{input}");
        }
    }

    #[test]
    fn rejects_invalid_addresses_and_prefixes() {
        assert_eq!(calculate("  ", false), Err(SubnetError::Empty));
        assert_eq!(
            calculate("192.168.1.1/33", false),
            Err(SubnetError::InvalidPrefix(32))
        );
        assert_eq!(
            calculate("::1/129", false),
            Err(SubnetError::InvalidPrefix(128))
        );
        assert_eq!(
            calculate("192.168.1.1/abc", false),
            Err(SubnetError::InvalidPrefix(32))
        );
        assert_eq!(
            calculate("192.168.1.1/", false),
            Err(SubnetError::InvalidPrefix(32))
        );
        assert_eq!(
            calculate("2001:db8::1/", false),
            Err(SubnetError::InvalidPrefix(128))
        );
        assert_eq!(
            calculate("999.1.1.1/24", false),
            Err(SubnetError::InvalidAddress)
        );
        assert_eq!(
            calculate("2001:db8:::1/64", false),
            Err(SubnetError::InvalidAddress)
        );
        assert_eq!(calculate("/24", false), Err(SubnetError::InvalidAddress));
        assert_eq!(
            calculate(&"a".repeat(INPUT_LIMIT + 1), false),
            Err(SubnetError::TooLong)
        );
    }
}
