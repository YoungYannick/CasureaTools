use super::super::{
    Controller,
    model::{Endpoint, RuntimeConfig},
};
use super::{BoundServer, CONNECTION_LIMIT, CONNECTION_QUEUE, StartError, http::handle_connection};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalAddress {
    pub(super) address: IpAddr,
    pub(super) scope_id: u32,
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

#[cfg(windows)]
fn local_unicast_addresses() -> Vec<LocalAddress> {
    use std::{mem, ptr::NonNull};
    use windows::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS},
        NetworkManagement::{
            IpHelper::{
                GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
                GetAdaptersAddresses, GetIfEntry2, IP_ADAPTER_ADDRESSES_LH,
                IP_ADAPTER_UNICAST_ADDRESS_LH, MIB_IF_ROW2,
            },
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::{
            AF_INET, AF_INET6, AF_UNSPEC, IpDadStatePreferred, IpSuffixOriginRandom, SOCKADDR_IN,
            SOCKADDR_IN6, SOCKET_ADDRESS,
        },
    };

    unsafe fn socket_address(address: SOCKET_ADDRESS) -> Option<LocalAddress> {
        let pointer = NonNull::new(address.lpSockaddr)?;
        // SAFETY: 地址由 GetAdaptersAddresses 返回，NonNull 检查已排除空指针，族字段可读
        let family = unsafe { pointer.as_ref().sa_family };
        if family == AF_INET {
            // SAFETY: 地址族已核对为 AF_INET，系统套接字地址布局与 SOCKADDR_IN 一致
            let value = unsafe { &*pointer.as_ptr().cast::<SOCKADDR_IN>() };
            // SAFETY: SOCKADDR_IN 的地址联合体在 AF_INET 分支中有效
            let octets = unsafe { value.sin_addr.S_un.S_addr }.to_ne_bytes();
            return Some(LocalAddress {
                address: IpAddr::V4(Ipv4Addr::from(octets)),
                scope_id: 0,
            });
        }
        if family == AF_INET6 {
            // SAFETY: 地址族已核对为 AF_INET6，系统套接字地址布局与 SOCKADDR_IN6 一致
            let value = unsafe { &*pointer.as_ptr().cast::<SOCKADDR_IN6>() };
            // SAFETY: SOCKADDR_IN6 的地址联合体在 AF_INET6 分支中有效
            let octets = unsafe { value.sin6_addr.u.Byte };
            return Some(LocalAddress {
                address: IpAddr::V6(Ipv6Addr::from(octets)),
                // SAFETY: SOCKADDR_IN6 的 scope_id 联合体字段在 AF_INET6 分支中有效
                scope_id: unsafe { value.Anonymous.sin6_scope_id },
            });
        }
        None
    }

    unsafe fn collect(buffer: &[u64]) -> Vec<LocalAddress> {
        let mut addresses = Vec::new();
        let mut adapter = buffer.as_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        while !adapter.is_null() {
            // SAFETY: buffer 由成功的 GetAdaptersAddresses 填充，适配器节点在调用期间有效
            let current = unsafe { &*adapter };
            if current.OperStatus == IfOperStatusUp
                // SAFETY: current 来自系统返回的有效适配器节点，其 Luid 可直接查询
                && unsafe { hardware_interface(current.Luid) }
            {
                let mut unicast = current.FirstUnicastAddress;
                while !unicast.is_null() {
                    // SAFETY: unicast 指向同一系统缓冲区中的下一个有效单播节点
                    let item: &IP_ADAPTER_UNICAST_ADDRESS_LH = unsafe { &*unicast };
                    if item.DadState == IpDadStatePreferred
                        // SAFETY: item 来自有效适配器链表，其 SOCKET_ADDRESS 指向系统持有的套接字地址
                        && let Some(address) = unsafe { socket_address(item.Address) }
                        && !is_temporary_ipv6(
                            address.address,
                            item.SuffixOrigin == IpSuffixOriginRandom,
                        )
                    {
                        addresses.push(address);
                    }
                    unicast = item.Next;
                }
            }
            adapter = current.Next;
        }
        addresses
    }

    unsafe fn hardware_interface(
        luid: windows::Win32::NetworkManagement::Ndis::NET_LUID_LH,
    ) -> bool {
        let mut row = MIB_IF_ROW2 {
            InterfaceLuid: luid,
            ..Default::default()
        };
        // GetIfEntry2 的 InterfaceAndOperStatusFlags 最低位表示硬件接口
        // SAFETY: row 已用有效 Luid 初始化并可写，查询只填充当前接口行
        let queried = unsafe { GetIfEntry2(&mut row) == ERROR_SUCCESS };
        queried && (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0
    }

    let flags = GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 15 * 1024u32;
    for _ in 0..5 {
        let mut buffer = vec![0u64; (size as usize).div_ceil(mem::size_of::<u64>())];
        // SAFETY: buffer 按 u64 对齐且容量与字节大小一致，系统可在缓冲区内写入适配器链表
        let result = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0.into(),
                flags,
                None,
                Some(buffer.as_mut_ptr().cast()),
                &mut size,
            )
        };
        if result == ERROR_SUCCESS.0 {
            // SAFETY: GetAdaptersAddresses 已成功填充 buffer，链表节点在本次调用期间保持有效
            return unsafe { collect(&buffer) };
        }
        if result != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
    }
    Vec::new()
}

pub(super) fn is_temporary_ipv6(address: IpAddr, random_suffix: bool) -> bool {
    address.is_ipv6() && random_suffix
}

#[cfg(not(windows))]
fn local_unicast_addresses() -> Vec<LocalAddress> {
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

#[cfg(not(windows))]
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
