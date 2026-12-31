use std::net::IpAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalAddress {
    pub address: IpAddr,
    pub scope_id: u32,
}

pub(crate) fn is_temporary_ipv6(address: IpAddr, random_suffix: bool) -> bool {
    address.is_ipv6() && random_suffix
}

#[cfg(not(windows))]
pub(crate) fn local_unicast_addresses() -> Vec<LocalAddress> {
    use std::net::SocketAddr;
    fn routed_local(ipv4: bool) -> Option<SocketAddr> {
        let (bind, peer) = if ipv4 {
            ("0.0.0.0:0", "8.8.8.8:80")
        } else {
            ("[::]:0", "[2001:4860:4860::8888]:80")
        };
        let socket = std::net::UdpSocket::bind(bind).ok()?;
        socket.connect(peer).ok()?;
        socket.local_addr().ok()
    }
    [false, true]
        .into_iter()
        .filter_map(|ipv6| {
            let address = routed_local(ipv6)?;
            let (address, scope_id) = match address {
                SocketAddr::V4(address) => (IpAddr::V4(*address.ip()), 0),
                SocketAddr::V6(address) => (IpAddr::V6(*address.ip()), address.scope_id()),
            };
            Some(LocalAddress { address, scope_id })
        })
        .collect()
}
