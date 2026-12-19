use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cidr {
    address: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn parse(text: &str) -> Result<Self, ()> {
        let text = text.trim();
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => {
                if address.is_empty()
                    || prefix.is_empty()
                    || !prefix.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(());
                }
                (address, Some(prefix.parse::<u8>().map_err(|_| ())?))
            }
            None => (text, None),
        };
        let address = address.parse::<IpAddr>().map_err(|_| ())?;
        let prefix = prefix.unwrap_or(if address.is_ipv4() { 32 } else { 128 });
        let (address, prefix) = match address {
            IpAddr::V6(address) => match address.to_ipv4_mapped() {
                Some(address) if prefix >= 96 => (IpAddr::V4(address), prefix - 96),
                _ if prefix <= 128 => (IpAddr::V6(address), prefix),
                _ => return Err(()),
            },
            IpAddr::V4(address) if prefix <= 32 => (IpAddr::V4(address), prefix),
            _ => return Err(()),
        };
        Ok(Self {
            address: mask(address, prefix),
            prefix,
        })
    }

    pub fn contains(self, address: IpAddr) -> bool {
        let address = normalize(address);
        if self.address.is_ipv4() != address.is_ipv4() {
            return false;
        }
        match (self.address, address) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let mask = ipv4_mask(self.prefix);
                u32::from(network) & mask == u32::from(address) & mask
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let mask = ipv6_mask(self.prefix);
                u128::from(network) & mask == u128::from(address) & mask
            }
            _ => false,
        }
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix)
    }
}

pub fn normalize(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(address) => address
            .to_ipv4_mapped()
            .map_or(IpAddr::V6(address), IpAddr::V4),
        address => address,
    }
}

pub fn default_networks() -> impl Iterator<Item = Cidr> {
    [
        "127.0.0.0/8",
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "169.254.0.0/16",
        "::1/128",
        "fc00::/7",
        "fe80::/10",
    ]
    .into_iter()
    .map(|text| Cidr::parse(text).expect("invalid built-in network"))
}

fn mask(address: IpAddr, prefix: u8) -> IpAddr {
    match address {
        IpAddr::V4(address) => IpAddr::V4(Ipv4Addr::from(u32::from(address) & ipv4_mask(prefix))),
        IpAddr::V6(address) => IpAddr::V6(Ipv6Addr::from(u128::from(address) & ipv6_mask(prefix))),
    }
}

fn ipv4_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

fn ipv6_mask(prefix: u8) -> u128 {
    if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_masks_and_normalizes_mapped_ipv4() {
        let network = Cidr::parse("192.168.17.99/20").unwrap();
        assert_eq!(network.to_string(), "192.168.16.0/20");
        assert!(network.contains("192.168.31.255".parse().unwrap()));
        assert!(!network.contains("192.168.32.0".parse().unwrap()));
        let mapped = Cidr::parse("::ffff:10.2.3.4/104").unwrap();
        assert_eq!(mapped.to_string(), "10.0.0.0/8");
        assert!(mapped.contains("10.9.8.7".parse().unwrap()));
        let host_v4 = Cidr::parse("192.168.1.20").unwrap();
        assert_eq!(host_v4.to_string(), "192.168.1.20/32");
        let host_v6 = Cidr::parse("2409:8a04:5f12:39a0:defe:7ce8:203d:5a59").unwrap();
        assert_eq!(
            host_v6.to_string(),
            "2409:8a04:5f12:39a0:defe:7ce8:203d:5a59/128"
        );
        assert!(host_v6.contains("2409:8a04:5f12:39a0:defe:7ce8:203d:5a59".parse().unwrap()));
        assert!(!host_v6.contains("2409:8a04:5f12:39a0:defe:7ce8:203d:5a58".parse().unwrap()));
        let mapped_host = Cidr::parse("::ffff:10.2.3.4").unwrap();
        assert_eq!(mapped_host.to_string(), "10.2.3.4/32");
    }

    #[test]
    fn rejects_incomplete_or_out_of_range_prefixes() {
        for text in [
            "",
            "127.0.0.1/",
            "127.0.0.1/33",
            "::1/129",
            "localhost/32",
            "127.0.0.1/+8",
            "127.0.0.1/ 8",
        ] {
            assert!(Cidr::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn default_policy_is_exact_and_does_not_treat_every_special_range_as_lan() {
        let networks = default_networks().collect::<Vec<_>>();
        assert!(
            networks
                .iter()
                .any(|network| network.contains("127.1.2.3".parse().unwrap()))
        );
        assert!(
            networks
                .iter()
                .any(|network| network.contains("fe80::1".parse().unwrap()))
        );
        assert!(
            !networks
                .iter()
                .any(|network| network.contains("100.64.0.1".parse().unwrap()))
        );
        assert!(
            !networks
                .iter()
                .any(|network| network.contains("8.8.8.8".parse().unwrap()))
        );
    }
}
