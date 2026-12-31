use super::super::{
    Controller,
    model::{Endpoint, RuntimeConfig},
};
use super::{BoundServer, CONNECTION_LIMIT, CONNECTION_QUEUE, StartError, http::handle_connection};
pub(super) use crate::platform::LocalAddress;
use crate::platform::local_unicast_addresses;
#[cfg(test)]
pub(super) use crate::platform::network::is_temporary_ipv6;
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    task::JoinSet,
};

pub async fn bind(config: &RuntimeConfig) -> Result<BoundServer, StartError> {
    let port = config.port;
    let v4 = bind_v4(port);
    let v6 = bind_v6(port);
    let mut listeners = Vec::new();
    match (v4, v6) {
        (Ok(v4), Ok(v6)) => {
            listeners.extend([v4, v6]);
        }
        (Ok(v4), Err(error)) if family_unavailable(&error) => {
            listeners.push(v4);
        }
        (Err(error), Ok(v6)) if family_unavailable(&error) => {
            listeners.push(v6);
        }
        (Ok(_), Err(error)) => return Err(bind_error(&error)),
        (Err(error), Ok(_)) => return Err(bind_error(&error)),
        (Err(v4), Err(v6)) if family_unavailable(&v4) && family_unavailable(&v6) => {
            return Err(StartError {
                key: "share.error_family_unavailable",
            });
        }
        (Err(v4), Err(v6)) => {
            let error = if family_unavailable(&v4) { &v6 } else { &v4 };
            return Err(bind_error(error));
        }
    }
    let has_ipv4 = listeners
        .iter()
        .any(|listener| listener.local_addr().is_ok_and(|address| address.is_ipv4()));
    let has_ipv6 = listeners
        .iter()
        .any(|listener| listener.local_addr().is_ok_and(|address| address.is_ipv6()));
    let candidate_endpoints = advertised_endpoints(port, has_ipv4, has_ipv6);
    let endpoints = filter_endpoints(config, &candidate_endpoints);
    let notice = match (has_ipv4, has_ipv6) {
        (true, false) => Some("share.notice_ipv4_only"),
        (false, true) => Some("share.notice_ipv6_only"),
        _ => None,
    };
    Ok(BoundServer {
        listeners,
        buffers: Default::default(),
        endpoints,
        candidate_endpoints,
        notice,
        dual_stack: has_ipv4 && has_ipv6,
    })
}

impl BoundServer {
    pub fn endpoints(&self) -> Vec<Endpoint> {
        self.endpoints.clone()
    }

    pub fn candidate_endpoints(&self) -> Vec<Endpoint> {
        self.candidate_endpoints.clone()
    }

    pub fn notice(&self) -> Option<&'static str> {
        self.notice
    }

    pub fn dual_stack(&self) -> bool {
        self.dual_stack
    }

    pub async fn run(self, controller: Controller, stop: watch::Receiver<bool>) {
        let generation = controller.generation();
        let (sender, mut receiver) = mpsc::channel::<(TcpStream, SocketAddr)>(CONNECTION_QUEUE);
        let mut acceptors = JoinSet::new();
        for listener in self.listeners {
            let sender = sender.clone();
            let stop = stop.clone();
            acceptors.spawn(async move { accept(listener, sender, stop).await });
        }
        drop(sender);
        let mut connections = JoinSet::new();
        loop {
            let mut stopping = stop.clone();
            tokio::select! {
                _ = stopping.wait_for(|stopping| *stopping) => break,
                accepted = receiver.recv() => {
                    let Some((stream, peer)) = accepted else { break; };
                    if connections.len() >= CONNECTION_LIMIT {
                        drop(stream);
                        continue;
                    }
                    let controller = controller.clone();
                    let stop = stop.clone();
                    let buffers = self.buffers.clone();
                    connections.spawn(async move {
                        handle_connection(stream, peer, controller, stop, buffers).await;
                    });
                }
                completed = connections.join_next(), if !connections.is_empty() => {
                    let _ = completed;
                }
            }
        }
        acceptors.abort_all();
        while acceptors.join_next().await.is_some() {}
        drop(receiver);
        connections.abort_all();
        while connections.join_next().await.is_some() {}
        // 所有连接已退出，释放本次服务保留的传输缓冲
        drop(self.buffers);
        if controller.generation() == generation {
            controller.ended(generation);
        }
    }
}

async fn accept(
    listener: TcpListener,
    sender: mpsc::Sender<(TcpStream, SocketAddr)>,
    stop: watch::Receiver<bool>,
) {
    loop {
        let mut stopping = stop.clone();
        let accepted = tokio::select! {
            _ = stopping.wait_for(|stopping| *stopping) => break,
            result = listener.accept() => result,
        };
        let (stream, peer) = match accepted {
            Ok(value) => value,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let mut stopping = stop.clone();
        let sent = tokio::select! {
            _ = stopping.wait_for(|stopping| *stopping) => break,
            result = sender.send((stream, peer)) => result,
        };
        if sent.is_err() {
            break;
        }
    }
}

fn bind_v4(port: u16) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port).into())?;
    socket.listen(128)?;
    listener(socket)
}

fn bind_v6(port: u16) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_only_v6(true)?;
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port).into())?;
    socket.listen(128)?;
    listener(socket)
}

fn listener(socket: Socket) -> io::Result<TcpListener> {
    let listener: std::net::TcpListener = socket.into();
    listener.set_nonblocking(true)?;
    TcpListener::from_std(listener)
}

fn family_unavailable(error: &io::Error) -> bool {
    if matches!(
        error.kind(),
        io::ErrorKind::AddrNotAvailable | io::ErrorKind::Unsupported
    ) {
        return true;
    }
    matches!(
        error.raw_os_error(),
        Some(43 | 47 | 93 | 97 | 99 | 10043 | 10047)
    )
}

fn bind_error(error: &io::Error) -> StartError {
    let key = if error.kind() == io::ErrorKind::AddrInUse || error.raw_os_error() == Some(10048) {
        "share.error_port_busy"
    } else if error.kind() == io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(10013)
    {
        "share.error_permission"
    } else if family_unavailable(error) {
        "share.error_family_unavailable"
    } else {
        "share.error_bind"
    };
    StartError { key }
}

fn advertised_endpoints(port: u16, has_ipv4: bool, has_ipv6: bool) -> Vec<Endpoint> {
    let mut addresses = local_unicast_addresses();
    if has_ipv4 {
        addresses.push(LocalAddress {
            address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            scope_id: 0,
        });
    }
    if has_ipv6 {
        addresses.push(LocalAddress {
            address: IpAddr::V6(Ipv6Addr::LOCALHOST),
            scope_id: 0,
        });
    }
    addresses.retain(|candidate| advertise_address(candidate.address, has_ipv4, has_ipv6));
    addresses.sort_by_key(|candidate| {
        (
            u8::from(candidate.address.is_ipv6()),
            address_rank(candidate.address),
            candidate.address,
            candidate.scope_id,
        )
    });
    addresses
        .dedup_by(|left, right| left.address == right.address && left.scope_id == right.scope_id);
    addresses
        .into_iter()
        .map(|address| endpoint_for_address(port, address))
        .collect()
}

pub(super) fn advertise_address(address: IpAddr, has_ipv4: bool, has_ipv6: bool) -> bool {
    match address {
        IpAddr::V4(address) => has_ipv4 && !address.is_unspecified() && !address.is_multicast(),
        IpAddr::V6(address) => {
            has_ipv6
                && !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_unicast_link_local()
        }
    }
}

fn address_rank(address: IpAddr) -> u8 {
    match address {
        IpAddr::V4(address) if address.is_loopback() => 4,
        IpAddr::V4(address) if address.is_private() || address.is_link_local() => 0,
        IpAddr::V4(_) => 2,
        IpAddr::V6(address) if address.is_loopback() => 4,
        IpAddr::V6(address) if (address.segments()[0] & 0xfe00) == 0xfc00 => 0,
        IpAddr::V6(address) if address.is_unicast_link_local() => 1,
        IpAddr::V6(_) => 2,
    }
}

pub(super) fn endpoint_for_address(port: u16, local: LocalAddress) -> Endpoint {
    let host = match local.address {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => format!("[{address}]"),
    };
    Endpoint {
        family: if local.address.is_ipv6() {
            "IPv6"
        } else {
            "IPv4"
        },
        url: format!("http://{host}:{port}/"),
        address: local.address,
    }
}

pub(crate) fn filter_endpoints(config: &RuntimeConfig, candidates: &[Endpoint]) -> Vec<Endpoint> {
    let families = [false, true].map(|ipv6| {
        let mut allowed = candidates
            .iter()
            .filter(|endpoint| {
                endpoint.address.is_ipv6() == ipv6
                    && !endpoint.address.is_loopback()
                    && !matches!(
                        endpoint.address,
                        IpAddr::V6(address) if address.is_unicast_link_local()
                    )
                    && config.allows(endpoint.address)
            })
            .cloned()
            .collect::<Vec<_>>();
        if allowed.is_empty()
            && let Some(loopback) = candidates.iter().find(|endpoint| {
                endpoint.address.is_ipv6() == ipv6 && endpoint.address.is_loopback()
            })
        {
            allowed.push(loopback.clone());
        }
        allowed
    });
    let rows = families[0].len().max(families[1].len());
    let mut endpoints = Vec::with_capacity(families[0].len() + families[1].len());
    for index in 0..rows {
        if let Some(endpoint) = families[0].get(index) {
            endpoints.push(endpoint.clone());
        }
        if let Some(endpoint) = families[1].get(index) {
            endpoints.push(endpoint.clone());
        }
    }
    endpoints
}
