use super::{
    Controller,
    activity::Activity,
    model::{Endpoint, RuntimeConfig, Share, TransferKind, TransferState},
    path::{self, Opened, SecureFile},
};
use crate::services::{
    config::{LogLevel, SharedPathKind},
    locale::public_text,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io::{self, SeekFrom},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::atomic::Ordering,
    time::{Duration, SystemTime},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    task::JoinSet,
    time::timeout,
};

const HEADER_LIMIT: usize = 32 * 1024;
const TARGET_LIMIT: usize = 8192;
const BUFFER_SIZE: usize = 64 * 1024;
const TEXT_PREVIEW_LIMIT: u64 = 2 * 1024 * 1024;
const NO_PROGRESS_TIMEOUT: Duration = Duration::from_secs(60);
const HEADER_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECTION_QUEUE: usize = 128;
const CONNECTION_LIMIT: usize = 256;

#[derive(Debug, Clone, Copy)]
pub struct StartError {
    pub key: &'static str,
}

pub struct BoundServer {
    listeners: Vec<TcpListener>,
    endpoints: Vec<Endpoint>,
    candidate_endpoints: Vec<Endpoint>,
    notice: Option<&'static str>,
    dual_stack: bool,
}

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
                    connections.spawn(async move {
                        handle_connection(stream, peer, controller, stop).await;
                    });
                }
                completed = connections.join_next(), if !connections.is_empty() => {
                    let _ = completed;
                }
            }
        }
        acceptors.abort_all();
        while acceptors.join_next().await.is_some() {}
        connections.abort_all();
        while connections.join_next().await.is_some() {}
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
struct LocalAddress {
    address: IpAddr,
    scope_id: u32,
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

fn advertise_address(address: IpAddr, has_ipv4: bool, has_ipv6: bool) -> bool {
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

fn endpoint_for_address(port: u16, local: LocalAddress) -> Endpoint {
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

pub(super) fn filter_endpoints(config: &RuntimeConfig, candidates: &[Endpoint]) -> Vec<Endpoint> {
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
        let family = unsafe { pointer.as_ref().sa_family };
        if family == AF_INET {
            let value = unsafe { &*pointer.as_ptr().cast::<SOCKADDR_IN>() };
            let octets = unsafe { value.sin_addr.S_un.S_addr }.to_ne_bytes();
            return Some(LocalAddress {
                address: IpAddr::V4(Ipv4Addr::from(octets)),
                scope_id: 0,
            });
        }
        if family == AF_INET6 {
            let value = unsafe { &*pointer.as_ptr().cast::<SOCKADDR_IN6>() };
            let octets = unsafe { value.sin6_addr.u.Byte };
            return Some(LocalAddress {
                address: IpAddr::V6(Ipv6Addr::from(octets)),
                scope_id: unsafe { value.Anonymous.sin6_scope_id },
            });
        }
        None
    }

    unsafe fn collect(buffer: &[u64]) -> Vec<LocalAddress> {
        let mut addresses = Vec::new();
        let mut adapter = buffer.as_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        while !adapter.is_null() {
            let current = unsafe { &*adapter };
            if current.OperStatus == IfOperStatusUp && unsafe { hardware_interface(current.Luid) } {
                let mut unicast = current.FirstUnicastAddress;
                while !unicast.is_null() {
                    let item: &IP_ADAPTER_UNICAST_ADDRESS_LH = unsafe { &*unicast };
                    if item.DadState == IpDadStatePreferred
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
        let queried = unsafe { GetIfEntry2(&mut row) == ERROR_SUCCESS };
        queried && (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0
    }

    let flags = GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 15 * 1024u32;
    for _ in 0..5 {
        let mut buffer = vec![0u64; (size as usize).div_ceil(mem::size_of::<u64>())];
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
            return unsafe { collect(&buffer) };
        }
        if result != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
    }
    Vec::new()
}

fn is_temporary_ipv6(address: IpAddr, random_suffix: bool) -> bool {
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

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Clone, Copy)]
struct WebText(&'static str);

impl WebText {
    fn from_request(request: &Request) -> Self {
        Self(visitor_language(request.header("accept-language")))
    }

    fn get(self, key: &'static str) -> &'static str {
        public_text(self.0, key)
    }

    fn format(self, key: &'static str, name: &str, value: impl ToString) -> String {
        self.get(key)
            .replace(&format!("{{{name}}}"), &value.to_string())
    }
}

fn visitor_language(header: Option<&str>) -> &'static str {
    let mut languages = header
        .unwrap_or_default()
        .split(',')
        .enumerate()
        .map(|(order, item)| {
            let mut parts = item.trim().split(';');
            let tag = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
            let quality = parts
                .find_map(|part| part.trim().strip_prefix("q="))
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(1.0);
            (quality, order, tag)
        })
        .collect::<Vec<_>>();
    languages.sort_by(|left, right| {
        right
            .0
            .total_cmp(&left.0)
            .then_with(|| left.1.cmp(&right.1))
    });
    for (_, _, tag) in languages {
        let tag = tag.as_str();
        if tag.starts_with("zh-tw") || tag.starts_with("zh-hk") || tag.starts_with("zh-hant") {
            return "zh-TW";
        }
        if tag == "zh" || tag.starts_with("zh-cn") || tag.starts_with("zh-hans") {
            return "zh-CN";
        }
        if tag == "en" || tag.starts_with("en-") {
            return "en-US";
        }
    }
    "zh-CN"
}

async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    controller: Controller,
    mut stop: watch::Receiver<bool>,
) {
    let peer_ip = crate::services::cidr::normalize(peer.ip());
    let request = match read_request(stream).await {
        Ok((stream, Some(request))) => (stream, request),
        Ok((mut stream, None)) => {
            let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
            return;
        }
        Err(_) => return,
    };
    let (mut stream, request) = request;
    let config = controller.config();
    if !config.allows(peer_ip) {
        controller.log(
            LogLevel::Debug,
            "share.request.denied",
            &[("reason", "source_policy")],
        );
        let _ = write_headers(&mut stream, 403, "Forbidden", &[], 0).await;
        return;
    }
    if request.target.len() > TARGET_LIMIT || !request.target.starts_with('/') {
        let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
        return;
    }
    if request.method != "GET" && request.method != "HEAD" {
        let _ = write_simple(
            &mut stream,
            405,
            "Method Not Allowed",
            b"Method not allowed",
        )
        .await;
        return;
    }
    if request.header("transfer-encoding").is_some()
        || request
            .header("content-length")
            .is_some_and(|value| value.trim() != "0")
    {
        let _ = write_simple(&mut stream, 400, "Bad Request", b"Bad request").await;
        return;
    }
    let result = route(
        &mut stream,
        &request,
        peer_ip,
        &controller,
        &config,
        &mut stop,
    )
    .await;
    if result.is_err() {
        controller.log(LogLevel::Debug, "share.request.failed", &[("reason", "io")]);
    }
}

async fn read_request(mut stream: TcpStream) -> io::Result<(TcpStream, Option<Request>)> {
    let mut bytes = Vec::with_capacity(4096);
    let header_end = loop {
        if bytes.len() >= HEADER_LIMIT {
            return Ok((stream, None));
        }
        let mut chunk = [0u8; 4096];
        let length = timeout(HEADER_TIMEOUT, stream.read(&mut chunk))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "header timeout"))??;
        if length == 0 {
            return Ok((stream, None));
        }
        bytes.extend_from_slice(&chunk[..length]);
        if let Some(position) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
    };
    let mut headers = [httparse::EMPTY_HEADER; 96];
    let mut parsed = httparse::Request::new(&mut headers);
    if !matches!(
        parsed.parse(&bytes[..header_end + 4]),
        Ok(httparse::Status::Complete(_))
    ) || parsed.method.is_none()
        || parsed.path.is_none()
        || parsed.version != Some(1)
    {
        return Ok((stream, None));
    }
    let method = parsed.method.unwrap_or_default().to_owned();
    let target = parsed.path.unwrap_or_default().to_owned();
    let headers = parsed
        .headers
        .iter()
        .filter_map(|header| {
            std::str::from_utf8(header.value)
                .ok()
                .map(|value| (header.name.to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect::<Vec<_>>();
    if headers.len() != parsed.headers.len() {
        return Ok((stream, None));
    }
    Ok((
        stream,
        Some(Request {
            method,
            target,
            headers,
        }),
    ))
}

async fn route(
    stream: &mut TcpStream,
    request: &Request,
    peer: IpAddr,
    controller: &Controller,
    config: &RuntimeConfig,
    stop: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let (raw_path, query) = request
        .target
        .split_once('?')
        .map_or((request.target.as_str(), ""), |(path, query)| (path, query));
    let directory_query = DirectoryQuery::parse(query);
    let head = request.method == "HEAD";
    let text = WebText::from_request(request);
    if raw_path == "/" {
        return write_page(
            stream,
            200,
            "OK",
            home_page(config, text),
            head,
            &html_headers(),
        )
        .await;
    }
    if let Some(name) = raw_path.strip_prefix("/assets/") {
        return match name {
            "file-share.css" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    STYLE.as_bytes().to_vec(),
                    head,
                    &[
                        ("Content-Type", "text/css; charset=utf-8".into()),
                        ("Cache-Control", "no-store".into()),
                    ],
                )
                .await
            }
            "file-share.js" => {
                write_page(
                    stream,
                    200,
                    "OK",
                    SCRIPT.as_bytes().to_vec(),
                    head,
                    &[
                        ("Content-Type", "text/javascript; charset=utf-8".into()),
                        ("Cache-Control", "no-store".into()),
                    ],
                )
                .await
            }
            _ => write_simple(stream, 404, "Not Found", b"Not found").await,
        };
    }
    if raw_path == "/api/heartbeat" {
        let valid = heartbeat_id(query).is_some_and(|id| controller.activity.heartbeat(peer, &id));
        let response = if valid {
            b"ok".as_slice()
        } else {
            b"invalid".as_slice()
        };
        return write_page(
            stream,
            if valid { 200 } else { 400 },
            if valid { "OK" } else { "Bad Request" },
            response.to_vec(),
            head,
            &[
                ("Content-Type", "text/plain; charset=utf-8".into()),
                ("Cache-Control", "no-store".into()),
            ],
        )
        .await;
    }
    if raw_path == "/favicon.ico" {
        return write_simple(stream, 204, "No Content", &[]).await;
    }
    let route_kind = if raw_path.starts_with("/view/") {
        Some(RouteKind::View)
    } else if raw_path.starts_with("/s/") {
        Some(RouteKind::Resource)
    } else if raw_path.starts_with("/d/") {
        Some(RouteKind::Download)
    } else {
        None
    };
    let Some(route_kind) = route_kind else {
        return write_simple(stream, 404, "Not Found", b"Not found").await;
    };
    let prefix = match route_kind {
        RouteKind::View => "/view/",
        RouteKind::Resource => "/s/",
        RouteKind::Download => "/d/",
    };
    let suffix = &raw_path[prefix.len()..];
    let (id, relative) = match split_share_path(suffix) {
        Ok(value) => value,
        Err(()) => return write_simple(stream, 400, "Bad Request", b"Bad request").await,
    };
    let Some(share) = config.share(&id).cloned() else {
        return write_simple(stream, 404, "Not Found", b"Not found").await;
    };
    match route_kind {
        RouteKind::View => {
            preview_page(
                stream,
                head,
                &share,
                &relative,
                directory_query,
                peer,
                controller,
                stop,
                text,
            )
            .await
        }
        RouteKind::Resource => {
            resource(
                stream, request, head, &share, &relative, peer, controller, stop, text, false,
            )
            .await
        }
        RouteKind::Download => {
            resource(
                stream, request, head, &share, &relative, peer, controller, stop, text, true,
            )
            .await
        }
    }
}

#[derive(Clone, Copy)]
enum RouteKind {
    View,
    Resource,
    Download,
}

fn split_share_path(suffix: &str) -> Result<(String, Vec<String>), ()> {
    let mut pieces = suffix.split('/');
    let id = pieces.next().ok_or(())?;
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(());
    }
    let mut rest = pieces.collect::<Vec<_>>();
    if rest.last() == Some(&"") {
        rest.pop();
    }
    let mut relative = Vec::with_capacity(rest.len());
    for component in rest {
        if component.is_empty() {
            return Err(());
        }
        let decoded = percent_decode_str(component)
            .decode_utf8()
            .map_err(|_| ())?;
        if decoded.contains('%')
            && component.matches('%').count()
                != component
                    .match_indices('%')
                    .filter(|(index, _)| {
                        component
                            .as_bytes()
                            .get(index + 1)
                            .is_some_and(u8::is_ascii_hexdigit)
                            && component
                                .as_bytes()
                                .get(index + 2)
                                .is_some_and(u8::is_ascii_hexdigit)
                    })
                    .count()
        {
            return Err(());
        }
        relative.push(decoded.into_owned());
    }
    Ok((id.to_owned(), relative))
}

fn heartbeat_id(query: &str) -> Option<String> {
    let value = query
        .split('&')
        .find_map(|part| part.strip_prefix("id="))?
        .replace("%2D", "-");
    let id = percent_decode_str(&value).decode_utf8().ok()?;
    ((16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    .then(|| id.into_owned())
}

const DEFAULT_DIRECTORY_PAGE_SIZE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirectoryQuery {
    page: usize,
    size: usize,
}

impl DirectoryQuery {
    const SIZES: [usize; 4] = [20, 50, 100, path::DIRECTORY_PAGE_SIZE];

    fn parse(query: &str) -> Self {
        let value = |key: &str| {
            query.split('&').find_map(|part| {
                part.strip_prefix(key)
                    .and_then(|value| value.strip_prefix('='))
            })
        };
        let page = value("page")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|page| *page > 0)
            .unwrap_or(1);
        let size = value("size")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|size| Self::SIZES.contains(size))
            .unwrap_or(DEFAULT_DIRECTORY_PAGE_SIZE);
        Self { page, size }
    }
}

fn resource_name(share: &Share, relative: &[String]) -> String {
    relative
        .last()
        .cloned()
        .or_else(|| {
            share
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| share.name.clone())
}

#[allow(clippy::too_many_arguments)]
async fn preview_page(
    stream: &mut TcpStream,
    head: bool,
    share: &Share,
    relative: &[String],
    query: DirectoryQuery,
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    text: WebText,
) -> io::Result<()> {
    let opened = match path::resolve(&share.path, share.kind, relative) {
        Ok(opened) => opened,
        Err(()) => return write_simple(stream, 404, "Not Found", b"Not found").await,
    };
    let body = match opened {
        Opened::Directory(entries) => directory_page(share, relative, entries, query, text),
        Opened::File(file) => {
            let name = resource_name(share, relative);
            let encoded = encoded_relative(relative);
            let download = format!("/d/{}/{}", share.id, encoded);
            let raw = format!("/s/{}/{}", share.id, encoded);
            let size = file.len;
            match preview_kind(&name) {
                PreviewKind::Text => match read_text_preview(file).await {
                    Ok(content) => {
                        let body = text_preview_page(
                            share, relative, &name, &content, size, &download, text,
                        );
                        return write_tracked_page(
                            stream, head, body, &share.id, &name, peer, controller, stop,
                        )
                        .await;
                    }
                    Err(reason) => unsupported_preview_page(
                        share,
                        relative,
                        &name,
                        text.get(reason),
                        &download,
                        text,
                    ),
                },
                PreviewKind::Image(mime) => media_preview_page(
                    share, relative, &name, &raw, size, &download, "img", mime, text,
                ),
                PreviewKind::Video(mime) => media_preview_page(
                    share, relative, &name, &raw, size, &download, "video", mime, text,
                ),
                PreviewKind::Audio(mime) => media_preview_page(
                    share, relative, &name, &raw, size, &download, "audio", mime, text,
                ),
                PreviewKind::Unsupported(reason) => unsupported_preview_page(
                    share,
                    relative,
                    &name,
                    text.get(reason),
                    &download,
                    text,
                ),
            }
        }
    };
    write_page(stream, 200, "OK", body, head, &html_headers()).await
}

async fn read_text_preview(mut file: SecureFile) -> Result<String, &'static str> {
    if file.len > TEXT_PREVIEW_LIMIT {
        return Err("share.web_reason_too_large");
    }
    let mut bytes = Vec::with_capacity(file.len as usize);
    timeout(NO_PROGRESS_TIMEOUT, file.file.read_to_end(&mut bytes))
        .await
        .map_err(|_| "share.web_reason_timeout")?
        .map_err(|_| "share.web_reason_read")?;
    if bytes.len() as u64 != file.len {
        return Err("share.web_reason_changed");
    }
    decode_text(&bytes)
}

fn decode_text(bytes: &[u8]) -> Result<String, &'static str> {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return std::str::from_utf8(rest)
            .map(str::to_owned)
            .map_err(|_| "share.web_reason_utf8");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        if !rest.len().is_multiple_of(2) {
            return Err("share.web_reason_utf16_length");
        }
        let words = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&words).map_err(|_| "share.web_reason_utf16_chars");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        if !rest.len().is_multiple_of(2) {
            return Err("share.web_reason_utf16_length");
        }
        let words = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&words).map_err(|_| "share.web_reason_utf16_chars");
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| "share.web_reason_utf8")
}

#[allow(clippy::too_many_arguments)]
async fn resource(
    stream: &mut TcpStream,
    request: &Request,
    head: bool,
    share: &Share,
    relative: &[String],
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    text: WebText,
    force_download: bool,
) -> io::Result<()> {
    let opened = match path::resolve(&share.path, share.kind, relative) {
        Ok(opened) => opened,
        Err(()) => return write_simple(stream, 404, "Not Found", b"Not found").await,
    };
    let file = match opened {
        Opened::File(file) => file,
        Opened::Directory(_) => {
            return write_simple(stream, 404, "Not Found", b"Not found").await;
        }
    };
    let name = resource_name(share, relative);
    let preview = !force_download && !matches!(preview_kind(&name), PreviewKind::Unsupported(_));
    let kind = if preview {
        TransferKind::Preview
    } else {
        TransferKind::Download
    };
    if preview && matches!(preview_kind(&name), PreviewKind::Text) {
        let text = match read_text_preview(file).await {
            Ok(text) => text,
            Err(_) => {
                return write_simple(
                    stream,
                    415,
                    "Unsupported Media Type",
                    text.get("share.web_preview_unavailable").as_bytes(),
                )
                .await;
            }
        };
        let bytes = text.as_bytes();
        return memory_preview(
            stream,
            head,
            bytes,
            &share.id,
            &name,
            peer,
            controller,
            stop,
            if request.header("if-range").is_some() {
                None
            } else {
                request.header("range")
            },
        )
        .await;
    }
    let disposition = if preview { "inline" } else { "attachment" };
    stream_file(
        stream,
        head,
        file,
        &name,
        mime_type(&name),
        disposition,
        request.header("range"),
        request.header("if-range").is_some(),
        peer,
        &share.id,
        controller,
        stop,
        kind,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn write_tracked_page(
    stream: &mut TcpStream,
    head: bool,
    body: Vec<u8>,
    share_id: &str,
    name: &str,
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
) -> io::Result<()> {
    let headers = html_headers();
    let length = body.len() as u64;
    if head {
        return write_headers(stream, 200, "OK", &headers, length).await;
    }
    let Some(handle) = controller.activity.register(
        controller.generation(),
        share_id,
        name,
        peer,
        length,
        TransferKind::Preview,
    ) else {
        return write_simple(stream, 503, "Service Unavailable", b"Busy").await;
    };
    if let Err(error) = write_headers(stream, 200, "OK", &headers, length).await {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    let mut sent = 0u64;
    for chunk in body.chunks(BUFFER_SIZE) {
        match guarded(stream.write_all(chunk), &handle.cancel, stop).await {
            Guarded::Done(Ok(())) => {
                sent += chunk.len() as u64;
                controller.activity.update(handle.id, sent);
            }
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
    }
    controller
        .activity
        .finish(handle.id, TransferState::Completed);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn memory_preview(
    stream: &mut TcpStream,
    head: bool,
    bytes: &[u8],
    share_id: &str,
    name: &str,
    peer: IpAddr,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    range: Option<&str>,
) -> io::Result<()> {
    let selection = select_range(range, bytes.len() as u64);
    let (status, reason, start, end, mut headers) = range_headers(selection, bytes.len() as u64);
    headers.extend([
        ("Content-Type", "text/plain; charset=utf-8".into()),
        ("Content-Disposition", inline_disposition(name)),
        ("Cache-Control", "no-store".into()),
    ]);
    if status == 416 {
        return write_headers(stream, status, reason, &headers, 0).await;
    }
    if head {
        return write_headers(stream, status, reason, &headers, end.saturating_sub(start)).await;
    }
    let handle = match controller.activity.register(
        controller.generation(),
        share_id,
        name,
        peer,
        end.saturating_sub(start),
        TransferKind::Preview,
    ) {
        Some(handle) => handle,
        None => return write_simple(stream, 503, "Service Unavailable", b"Busy").await,
    };
    if let Err(error) =
        write_headers(stream, status, reason, &headers, end.saturating_sub(start)).await
    {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    let Some(body) = bytes.get(start as usize..end as usize) else {
        controller.activity.finish(handle.id, TransferState::Failed);
        return Err(io::Error::other("range"));
    };
    let mut sent = 0usize;
    for chunk in body.chunks(BUFFER_SIZE) {
        match guarded(stream.write_all(chunk), &handle.cancel, stop).await {
            Guarded::Done(Ok(())) => {
                sent += chunk.len();
                controller.activity.update(handle.id, sent as u64);
            }
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
    }
    controller
        .activity
        .finish(handle.id, TransferState::Completed);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn stream_file(
    stream: &mut TcpStream,
    head: bool,
    mut file: SecureFile,
    name: &str,
    mime: &'static str,
    disposition: &'static str,
    range: Option<&str>,
    if_range: bool,
    peer: IpAddr,
    share_id: &str,
    controller: &Controller,
    stop: &mut watch::Receiver<bool>,
    kind: TransferKind,
) -> io::Result<()> {
    let selection = if if_range {
        RangeSelection::Full
    } else {
        select_range(range, file.len)
    };
    let (status, reason, start, end, mut headers) = range_headers(selection, file.len);
    let length = end.saturating_sub(start);
    headers.extend([
        ("Content-Type", mime.into()),
        (
            "Content-Disposition",
            if disposition == "inline" {
                inline_disposition(name)
            } else {
                attachment_disposition(name)
            },
        ),
        ("Accept-Ranges", "bytes".into()),
        ("Cache-Control", "no-store".into()),
    ]);
    if status == 416 {
        return write_headers(stream, status, reason, &headers, 0).await;
    }
    if head {
        return write_headers(stream, status, reason, &headers, length).await;
    }
    let Some(handle) =
        controller
            .activity
            .register(controller.generation(), share_id, name, peer, length, kind)
    else {
        return write_simple(stream, 503, "Service Unavailable", b"Busy").await;
    };
    if let Err(error) = write_headers(stream, status, reason, &headers, length).await {
        finish_io_error(&controller.activity, handle.id, &error);
        return Err(error);
    }
    if start != 0 {
        match guarded(file.file.seek(SeekFrom::Start(start)), &handle.cancel, stop).await {
            Guarded::Done(Ok(_)) => {}
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
    }
    let mut sent = 0u64;
    let mut buffer = vec![0u8; BUFFER_SIZE];
    while sent < length {
        let wanted =
            usize::try_from((length - sent).min(BUFFER_SIZE as u64)).unwrap_or(BUFFER_SIZE);
        let read = match guarded(file.file.read(&mut buffer[..wanted]), &handle.cancel, stop).await
        {
            Guarded::Done(Ok(read)) => read,
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        };
        if read == 0 {
            controller.activity.finish(handle.id, TransferState::Failed);
            return Ok(());
        }
        match guarded(stream.write_all(&buffer[..read]), &handle.cancel, stop).await {
            Guarded::Done(Ok(())) => {
                sent += read as u64;
                controller.activity.update(handle.id, sent);
            }
            Guarded::Done(Err(error)) => {
                finish_io_error(&controller.activity, handle.id, &error);
                return Err(error);
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        }
        let metadata = match guarded(file.file.metadata(), &handle.cancel, stop).await {
            Guarded::Done(Ok(metadata)) => metadata,
            Guarded::Done(Err(_)) => {
                controller.activity.finish(handle.id, TransferState::Failed);
                return Ok(());
            }
            Guarded::Cancelled => {
                controller.activity.finish(
                    handle.id,
                    if controller.is_stopping() {
                        TransferState::Stopped
                    } else {
                        TransferState::Revoked
                    },
                );
                return Ok(());
            }
        };
        if metadata.len() != file.len || metadata.modified().ok() != file.modified {
            controller.activity.finish(handle.id, TransferState::Failed);
            return Ok(());
        }
    }
    controller
        .activity
        .finish(handle.id, TransferState::Completed);
    Ok(())
}

#[derive(Clone, Copy)]
enum RangeSelection {
    Full,
    Partial(u64, u64),
    Unsatisfiable,
}

fn select_range(header: Option<&str>, length: u64) -> RangeSelection {
    let Some(header) = header else {
        return RangeSelection::Full;
    };
    let Some(value) = header.strip_prefix("bytes=") else {
        return RangeSelection::Full;
    };
    if value.contains(',') {
        return RangeSelection::Full;
    }
    let Some((start, end)) = value.split_once('-') else {
        return RangeSelection::Full;
    };
    if start.is_empty() {
        let Ok(suffix) = end.parse::<u64>() else {
            return RangeSelection::Full;
        };
        if suffix == 0 || length == 0 {
            return RangeSelection::Unsatisfiable;
        }
        return RangeSelection::Partial(length.saturating_sub(suffix), length - 1);
    }
    let Ok(start) = start.parse::<u64>() else {
        return RangeSelection::Full;
    };
    if end.is_empty() {
        return if start < length {
            RangeSelection::Partial(start, length - 1)
        } else {
            RangeSelection::Unsatisfiable
        };
    }
    let Ok(end) = end.parse::<u64>() else {
        return RangeSelection::Full;
    };
    if start > end {
        return RangeSelection::Full;
    }
    if start >= length || length == 0 {
        return RangeSelection::Unsatisfiable;
    }
    RangeSelection::Partial(start, end.min(length - 1))
}

fn range_headers(
    selection: RangeSelection,
    length: u64,
) -> (u16, &'static str, u64, u64, Vec<(&'static str, String)>) {
    match selection {
        RangeSelection::Full => (200, "OK", 0, length, Vec::new()),
        RangeSelection::Partial(start, end) => (
            206,
            "Partial Content",
            start,
            end + 1,
            vec![("Content-Range", format!("bytes {start}-{end}/{length}"))],
        ),
        RangeSelection::Unsatisfiable => (
            416,
            "Range Not Satisfiable",
            0,
            0,
            vec![("Content-Range", format!("bytes */{length}"))],
        ),
    }
}

enum Guarded<T> {
    Done(T),
    Cancelled,
}

async fn guarded<T>(
    future: impl std::future::Future<Output = io::Result<T>>,
    cancel: &std::sync::atomic::AtomicBool,
    stop: &mut watch::Receiver<bool>,
) -> Guarded<io::Result<T>> {
    tokio::pin!(future);
    let deadline = tokio::time::sleep(NO_PROGRESS_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        if cancel.load(Ordering::Acquire) || *stop.borrow() {
            return Guarded::Cancelled;
        }
        tokio::select! {
            result = &mut future => return Guarded::Done(result),
            _ = &mut deadline => {
                return Guarded::Done(Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no-progress timeout",
                )));
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
}

fn finish_io_error(activity: &Activity, id: u64, error: &io::Error) {
    let state = if matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::NotConnected
    ) || matches!(error.raw_os_error(), Some(10053 | 10054))
    {
        TransferState::Disconnected
    } else {
        TransferState::Failed
    };
    activity.finish(id, state);
}

fn html_headers() -> Vec<(&'static str, String)> {
    vec![
        ("Content-Type", "text/html; charset=utf-8".into()),
        (
            "Content-Security-Policy",
            "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self' data:; media-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'".into(),
        ),
        ("X-Content-Type-Options", "nosniff".into()),
        ("Referrer-Policy", "no-referrer".into()),
        ("Cache-Control", "no-store".into()),
    ]
}

async fn write_page(
    stream: &mut TcpStream,
    status: u16,
    reason: &'static str,
    body: Vec<u8>,
    head: bool,
    headers: &[(&'static str, String)],
) -> io::Result<()> {
    let length = body.len() as u64;
    write_headers(stream, status, reason, headers, length).await?;
    if !head {
        stream.write_all(&body).await?;
    }
    Ok(())
}

async fn write_simple(
    stream: &mut TcpStream,
    status: u16,
    reason: &'static str,
    body: &[u8],
) -> io::Result<()> {
    write_page(
        stream,
        status,
        reason,
        body.to_vec(),
        false,
        &[
            ("Content-Type", "text/plain; charset=utf-8".into()),
            ("X-Content-Type-Options", "nosniff".into()),
            ("Cache-Control", "no-store".into()),
        ],
    )
    .await
}

async fn write_headers(
    stream: &mut TcpStream,
    status: u16,
    reason: &'static str,
    headers: &[(&'static str, String)],
    length: u64,
) -> io::Result<()> {
    let mut output = format!("HTTP/1.1 {status} {reason}\r\n");
    output.push_str("Connection: close\r\n");
    output.push_str("X-Content-Type-Options: nosniff\r\n");
    output.push_str(&format!("Content-Length: {length}\r\n"));
    for (name, value) in headers {
        if value
            .bytes()
            .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        {
            continue;
        }
        output.push_str(name);
        output.push_str(": ");
        output.push_str(value);
        output.push_str("\r\n");
    }
    output.push_str("\r\n");
    timeout(NO_PROGRESS_TIMEOUT, stream.write_all(output.as_bytes()))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "write timeout"))?
}

fn home_page(config: &RuntimeConfig, text: WebText) -> Vec<u8> {
    let title = text.get("share.web_home_title");
    let directories = config
        .shares
        .iter()
        .filter(|share| share.kind == SharedPathKind::Directory)
        .count();
    let files = config.shares.len() - directories;
    let summary = count_summary(directories, files, text);
    let mut content = format!(
        "<div class=\"page-head\"><h1>{}</h1>{}</div>",
        escape(text.get("share.web_all_shares")),
        action_link("/", text.get("share.web_refresh"), "refresh", "icon-button")
    );
    if config.shares.is_empty() {
        content.push_str(&format!(
            "<section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
            escape(text.get("share.web_no_shares_title"))
        ));
    } else {
        content.push_str(&format!(
            "<section class=\"panel\"><table class=\"listing\"><thead><tr><th>{}</th><th class=\"type\">{}</th><th class=\"actions\"></th></tr></thead><tbody>",
            escape(text.get("share.web_name")),
            escape(text.get("share.web_type"))
        ));
        for share in &config.shares {
            let available = path::recheck(&share.path, share.kind);
            let kind = if share.kind == SharedPathKind::Directory {
                text.get("share.web_kind_directory")
            } else {
                text.get("share.web_kind_file")
            };
            content.push_str("<tr>");
            if available {
                let source_name = share
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&share.name);
                let preview = preview_kind(source_name);
                let previewable = !matches!(preview, PreviewKind::Unsupported(_));
                let view = format!("/view/{}/", share.id);
                let download = format!("/d/{}/", share.id);
                let name_target = if share.kind == SharedPathKind::Directory || previewable {
                    view.as_str()
                } else {
                    download.as_str()
                };
                let file_icon = file_icon(share.kind == SharedPathKind::Directory, source_name);
                let actions = if share.kind == SharedPathKind::Directory {
                    action_link(
                        &view,
                        text.get("share.web_open"),
                        "chevron-right",
                        "row-action",
                    )
                } else if previewable {
                    format!(
                        "{}{}",
                        action_link(&view, text.get("share.web_preview"), "eye", "row-action"),
                        action_link(
                            &download,
                            text.get("share.web_download_file"),
                            "download",
                            "row-action"
                        )
                    )
                } else {
                    action_link(
                        &download,
                        text.get("share.web_download_file"),
                        "download",
                        "row-action",
                    )
                };
                content.push_str(&format!(
                    "<td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"type\">{}</td><td class=\"actions\">{}</td>",
                    icon(file_icon),
                    name_target,
                    escape(&share.name),
                    escape(kind),
                    escape(kind),
                    actions
                ));
            } else {
                content.push_str(&format!(
                    "<td><div class=\"file-cell unavailable\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><span class=\"file-name\">{}</span><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"type\">{}</td><td class=\"actions\"></td>",
                    icon(file_icon(
                        share.kind == SharedPathKind::Directory,
                        &share.name
                    )),
                    escape(&share.name),
                    escape(text.get("share.web_unavailable")),
                    escape(kind)
                ));
            }
            content.push_str("</tr>");
        }
        content.push_str("</tbody></table></section>");
    }
    page_shell(title, &summary, &content, text)
}

fn directory_page(
    share: &Share,
    relative: &[String],
    mut entries: Vec<path::DirectoryEntry>,
    query: DirectoryQuery,
    text: WebText,
) -> Vec<u8> {
    entries.sort_by(|left, right| {
        right
            .directory
            .cmp(&left.directory)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    let directories = entries.iter().filter(|entry| entry.directory).count();
    let files = entries.len() - directories;
    let summary = count_summary(directories, files, text);
    let pages = entries.len().div_ceil(query.size).max(1);
    let page = query.page.clamp(1, pages);
    let start = (page - 1) * query.size;
    let end = (start + query.size).min(entries.len());
    let encoded_current = encoded_relative(relative);
    let current = if encoded_current.is_empty() {
        format!("/view/{}/", share.id)
    } else {
        format!("/view/{}/{}/", share.id, encoded_current)
    };
    let mut content = format!(
        "<div class=\"page-head\"><nav class=\"crumbs\"><a href=\"/\">{}</a>",
        escape(text.get("share.web_all_shares"))
    );
    content.push_str("<span>/</span>");
    let mut path = Vec::new();
    if relative.is_empty() {
        content.push_str(&format!(
            "<span aria-current=\"page\">{}</span>",
            escape(&share.name)
        ));
    } else {
        content.push_str(&format!(
            "<a href=\"/view/{}/\">{}</a>",
            share.id,
            escape(&share.name)
        ));
    }
    for (index, component) in relative.iter().enumerate() {
        path.push(component.clone());
        content.push_str("<span>/</span>");
        if index + 1 == relative.len() {
            content.push_str(&format!(
                "<span aria-current=\"page\">{}</span>",
                escape(component)
            ));
        } else {
            content.push_str(&format!(
                "<a href=\"/view/{}/{}/\">{}</a>",
                share.id,
                encoded_relative(&path),
                escape(component)
            ));
        }
    }
    content.push_str(&format!(
        "</nav>{}</div>",
        action_link(
            &current,
            text.get("share.web_refresh"),
            "refresh",
            "icon-button"
        )
    ));
    if !entries.is_empty() {
        content.push_str("<div class=\"pagination-bar\">");
        content.push_str(&page_size_form(&current, query.size, text));
        if pages > 1 {
            content.push_str(&pagination(&current, page, pages, query.size, text));
        }
        content.push_str("</div>");
    }
    if entries.is_empty() {
        content.push_str(&format!(
            "<section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
            escape(text.get("share.web_empty_directory"))
        ));
    } else {
        content.push_str(&format!(
            "<section class=\"panel\"><table class=\"listing\"><thead><tr><th>{}</th><th class=\"size\">{}</th><th class=\"modified\">{}</th><th class=\"actions\"></th></tr></thead><tbody>",
            escape(text.get("share.web_name")),
            escape(text.get("share.web_size")),
            escape(text.get("share.web_modified"))
        ));
        if !relative.is_empty() {
            let mut parent = relative.to_vec();
            parent.pop();
            let parent_url = if parent.is_empty() {
                format!("/view/{}/", share.id)
            } else {
                format!("/view/{}/{}/", share.id, encoded_relative(&parent))
            };
            content.push_str(&format!(
                "<tr><td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a></div></div></td><td class=\"size\">—</td><td class=\"modified\">—</td><td class=\"actions\">{}</td></tr>",
                icon("corner-up-left"),
                parent_url,
                escape(text.get("share.web_parent_directory")),
                action_link(
                    &parent_url,
                    text.get("share.web_open"),
                    "chevron-right",
                    "row-action"
                )
            ));
        }
        for entry in &entries[start..end] {
            let mut child = relative.to_vec();
            child.push(entry.name.clone());
            let encoded = encoded_relative(&child);
            let view = format!(
                "/view/{}/{}{}",
                share.id,
                encoded,
                if entry.directory { "/" } else { "" }
            );
            let download = format!("/d/{}/{}", share.id, encoded);
            let kind = if entry.directory {
                text.get("share.web_kind_directory")
            } else {
                preview_label(&preview_kind(&entry.name), text)
            };
            let previewable = entry.directory
                || !matches!(preview_kind(&entry.name), PreviewKind::Unsupported(_));
            let name_target = if previewable {
                view.as_str()
            } else {
                download.as_str()
            };
            let actions = if entry.directory {
                action_link(
                    &view,
                    text.get("share.web_open"),
                    "chevron-right",
                    "row-action",
                )
            } else if previewable {
                format!(
                    "{}{}",
                    action_link(&view, text.get("share.web_preview"), "eye", "row-action"),
                    action_link(
                        &download,
                        text.get("share.web_download_file"),
                        "download",
                        "row-action"
                    )
                )
            } else {
                action_link(
                    &download,
                    text.get("share.web_download_file"),
                    "download",
                    "row-action",
                )
            };
            let size = if entry.directory {
                "—".to_owned()
            } else {
                human_size(entry.size)
            };
            let mobile_meta = if entry.directory {
                kind.to_owned()
            } else {
                format!("{kind} · {size}")
            };
            content.push_str(&format!(
                "<tr><td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"size\">{}</td><td class=\"modified\">{}</td><td class=\"actions\">{}</td></tr>",
                icon(file_icon(entry.directory, &entry.name)),
                name_target,
                escape(&entry.name),
                escape(&mobile_meta),
                escape(&size),
                escape(&human_modified(entry.modified)),
                actions
            ));
        }
        content.push_str("</tbody></table></section>");
        if pages > 1 {
            content.push_str(&pagination(&current, page, pages, query.size, text));
        }
    }
    page_shell(&share.name, &summary, &content, text)
}

fn text_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    body: &str,
    size: u64,
    download: &str,
    text: WebText,
) -> Vec<u8> {
    let crumbs = preview_crumbs(share, relative, text.get("share.web_text_preview"), text);
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel\"><div class=\"panel-head\"><h1>{}</h1><span>UTF-8 · {}</span></div><pre class=\"text-preview\">{}</pre></section>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        escape(text.get("share.web_kind_text")),
        escape(&human_size(size)),
        escape(body)
    );
    page_shell(
        name,
        text.get("share.web_read_only_preview"),
        &content,
        text,
    )
}

#[allow(clippy::too_many_arguments)]
fn media_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    raw: &str,
    size: u64,
    download: &str,
    tag: &str,
    mime: &str,
    text: WebText,
) -> Vec<u8> {
    let (label, kind) = match tag {
        "img" => (
            text.get("share.web_image_preview"),
            text.get("share.web_kind_image"),
        ),
        "audio" => (
            text.get("share.web_audio_preview"),
            text.get("share.web_kind_audio"),
        ),
        _ => (
            text.get("share.web_video_preview"),
            text.get("share.web_kind_video"),
        ),
    };
    let crumbs = preview_crumbs(share, relative, label, text);
    let media = match tag {
        "img" => format!("<img src=\"{raw}\" alt=\"{}\">", escape(name)),
        "audio" => format!("<audio controls preload=\"metadata\" src=\"{raw}\"></audio>"),
        _ => format!("<video controls preload=\"metadata\" src=\"{raw}\"></video>"),
    };
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel media\" data-kind=\"{}\">{}</section><p class=\"media-meta\">{} · {}</p>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        mime,
        media,
        escape(kind),
        escape(&human_size(size))
    );
    page_shell(
        name,
        text.get("share.web_read_only_preview"),
        &content,
        text,
    )
}

fn unsupported_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    reason: &str,
    download: &str,
    text: WebText,
) -> Vec<u8> {
    let crumbs = preview_crumbs(share, relative, name, text);
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        escape(reason),
    );
    page_shell(
        name,
        text.get("share.web_read_only_preview"),
        &content,
        text,
    )
}

fn page_shell(title: &str, summary: &str, content: &str, text: WebText) -> Vec<u8> {
    format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>{} · Casurea Tools</title><link rel=\"stylesheet\" href=\"/assets/file-share.css?v=2\"></head><body><header class=\"topbar\"><div class=\"topbar-inner\"><a class=\"brand\" href=\"/\"><span class=\"brand-mark\">cts</span><span>Casurea Tools</span></a><span class=\"top-title\">{}</span></div></header><main>{}<footer class=\"site-footer\"><span>{}</span><span>Casurea Tools</span></footer></main><script src=\"/assets/file-share.js?v=2\"></script></body></html>",
        text.0,
        escape(title),
        escape(text.get("share.web_home_title")),
        content,
        escape(summary)
    )
    .into_bytes()
}

fn count_summary(directories: usize, files: usize, text: WebText) -> String {
    format!(
        "{} · {}",
        text.format("share.web_directory_count", "count", directories),
        text.format("share.web_file_count", "count", files)
    )
}

fn pagination(current: &str, page: usize, pages: usize, size: usize, text: WebText) -> String {
    let previous = if page > 1 {
        action_link(
            &format!("{current}?page={}&size={size}", page - 1),
            text.get("share.web_previous_page"),
            "arrow-left",
            "page-button",
        )
    } else {
        format!(
            "<span class=\"page-button disabled\">{}<span>{}</span></span>",
            icon("arrow-left"),
            escape(text.get("share.web_previous_page"))
        )
    };
    let next = if page < pages {
        action_link(
            &format!("{current}?page={}&size={size}", page + 1),
            text.get("share.web_next_page"),
            "arrow-right",
            "page-button",
        )
    } else {
        format!(
            "<span class=\"page-button disabled\"><span>{}</span>{}</span>",
            escape(text.get("share.web_next_page")),
            icon("arrow-right")
        )
    };
    let jump_label = escape(text.get("share.web_go_to_page"));
    let jump = format!(
        "<form class=\"page-jump\" action=\"{}\" method=\"get\"><input type=\"number\" name=\"page\" min=\"1\" max=\"{pages}\" value=\"{page}\" step=\"1\" inputmode=\"numeric\" required aria-label=\"{}\"><input type=\"hidden\" name=\"size\" value=\"{size}\"><button class=\"page-button\" type=\"submit\" aria-label=\"{jump_label}\" title=\"{jump_label}\">{}</button></form>",
        escape(current),
        escape(text.get("share.web_page_number")),
        icon("arrow-right"),
    );
    format!(
        "<nav class=\"pager\">{}<span class=\"page-status\">{}</span>{jump}{}</nav>",
        previous,
        escape(
            &text
                .format("share.web_page_status", "page", page)
                .replace("{pages}", &pages.to_string())
        ),
        next
    )
}

fn page_size_form(current: &str, size: usize, text: WebText) -> String {
    let mut form = format!(
        "<form class=\"page-size\" action=\"{}\" method=\"get\"><label for=\"page-size\">{}</label><select id=\"page-size\" name=\"size\" data-page-size aria-label=\"{}\">",
        escape(current),
        escape(text.get("share.web_per_page")),
        escape(text.get("share.web_per_page"))
    );
    for option in DirectoryQuery::SIZES {
        form.push_str(&format!(
            "<option value=\"{option}\"{}>{option}</option>",
            if option == size { " selected" } else { "" }
        ));
    }
    form.push_str(&format!(
        "</select><noscript><button class=\"page-size-submit\" type=\"submit\" aria-label=\"{}\">{}</button></noscript></form>",
        escape(text.get("share.web_apply_page_size")),
        icon("refresh")
    ));
    form
}

fn action_link(href: &str, label: &str, icon_name: &str, class: &str) -> String {
    let label = escape(label);
    format!(
        "<a class=\"{class}\" href=\"{}\" aria-label=\"{label}\" title=\"{label}\">{}</a>",
        escape(href),
        icon(icon_name)
    )
}

fn file_icon(directory: bool, name: &str) -> &'static str {
    if directory {
        "folder"
    } else {
        match preview_kind(name) {
            PreviewKind::Text => "file-text",
            PreviewKind::Image(_) => "image",
            PreviewKind::Video(_) => "video",
            PreviewKind::Audio(_) => "audio",
            PreviewKind::Unsupported(_) => "file",
        }
    }
}

fn icon(name: &str) -> &'static str {
    macro_rules! svg {
        ($body:literal) => {
            concat!(
                "<svg class=\"icon\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\" focusable=\"false\">",
                $body,
                "</svg>"
            )
        };
    }
    match name {
        "refresh" => {
            svg!(
                "<path d=\"M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8\"/><path d=\"M21 3v5h-5\"/>"
            )
        }
        "chevron-right" => svg!("<path d=\"m9 18 6-6-6-6\"/>"),
        "eye" => svg!(
            "<path d=\"M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z\"/><circle cx=\"12\" cy=\"12\" r=\"3\"/>"
        ),
        "download" => svg!(
            "<path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><path d=\"m7 10 5 5 5-5\"/><path d=\"M12 15V3\"/>"
        ),
        "arrow-left" => svg!("<path d=\"m12 19-7-7 7-7\"/><path d=\"M19 12H5\"/>"),
        "arrow-right" => svg!("<path d=\"M5 12h14\"/><path d=\"m12 5 7 7-7 7\"/>"),
        "corner-up-left" => {
            svg!("<path d=\"M20 20v-7a4 4 0 0 0-4-4H4\"/><path d=\"m9 14-5-5 5-5\"/>")
        }
        "folder" => svg!(
            "<path d=\"M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2h8.5A1.5 1.5 0 0 1 21 9.5v8A1.5 1.5 0 0 1 19.5 19h-15A1.5 1.5 0 0 1 3 17.5Z\"/>"
        ),
        "file-text" => svg!(
            "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/><path d=\"M10 9H8\"/><path d=\"M16 13H8\"/><path d=\"M16 17H8\"/>"
        ),
        "image" => svg!(
            "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><circle cx=\"9\" cy=\"9\" r=\"2\"/><path d=\"m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21\"/>"
        ),
        "video" => svg!(
            "<path d=\"m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5\"/><rect x=\"2\" y=\"6\" width=\"14\" height=\"12\" rx=\"2\"/>"
        ),
        "audio" => svg!(
            "<path d=\"M9 18V5l12-2v13\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><circle cx=\"18\" cy=\"16\" r=\"3\"/>"
        ),
        _ => svg!(
            "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/>"
        ),
    }
}

fn preview_label(kind: &PreviewKind, text: WebText) -> &'static str {
    match kind {
        PreviewKind::Text => text.get("share.web_kind_text"),
        PreviewKind::Image(_) => text.get("share.web_kind_image"),
        PreviewKind::Video(_) => text.get("share.web_kind_video"),
        PreviewKind::Audio(_) => text.get("share.web_kind_audio"),
        PreviewKind::Unsupported(_) => text.get("share.web_kind_download"),
    }
}

fn preview_crumbs(share: &Share, relative: &[String], current: &str, text: WebText) -> String {
    let mut crumbs = format!(
        "<nav class=\"crumbs\"><a href=\"/\">{}</a>",
        escape(text.get("share.web_all_shares"))
    );
    crumbs.push_str("<span>/</span>");
    if share.kind == SharedPathKind::Directory {
        crumbs.push_str(&format!(
            "<a href=\"/view/{}/\">{}</a>",
            share.id,
            escape(&share.name)
        ));
        let mut path = Vec::new();
        for component in &relative[..relative.len().saturating_sub(1)] {
            path.push(component.clone());
            crumbs.push_str("<span>/</span>");
            crumbs.push_str(&format!(
                "<a href=\"/view/{}/{}/\">{}</a>",
                share.id,
                encoded_relative(&path),
                escape(component)
            ));
        }
    } else {
        crumbs.push_str(&format!("<span>{}</span>", escape(&share.name)));
    }
    crumbs.push_str(&format!(
        "<span>/</span><span aria-current=\"page\">{}</span></nav>",
        escape(current)
    ));
    crumbs
}

fn human_modified(modified: Option<SystemTime>) -> String {
    modified.map_or_else(
        || "—".to_owned(),
        |value| {
            chrono::DateTime::<chrono::Local>::from(value)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
    output
}

fn encoded_relative(components: &[String]) -> String {
    components
        .iter()
        .map(|component| utf8_percent_encode(component, URL_COMPONENT).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

const URL_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

enum PreviewKind {
    Text,
    Image(&'static str),
    Video(&'static str),
    Audio(&'static str),
    Unsupported(&'static str),
}

fn preview_kind(name: &str) -> PreviewKind {
    let extension = name
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension)
        .to_ascii_lowercase();
    match extension.as_str() {
        "txt" | "log" | "json" | "yaml" | "yml" | "toml" | "xml" | "csv" | "md" | "rs" | "py"
        | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cc" | "cpp" | "hpp"
        | "java" | "go" | "cs" | "rb" | "php" | "sh" | "bash" | "zsh" | "bat" | "cmd" | "ps1"
        | "ini" | "cfg" | "conf" | "properties" | "sql" | "css" | "scss" | "less" | "vue"
        | "svelte" => PreviewKind::Text,
        "jpg" | "jpeg" => PreviewKind::Image("image/jpeg"),
        "png" => PreviewKind::Image("image/png"),
        "gif" => PreviewKind::Image("image/gif"),
        "webp" => PreviewKind::Image("image/webp"),
        "bmp" => PreviewKind::Image("image/bmp"),
        "ico" => PreviewKind::Image("image/x-icon"),
        "mp4" | "m4v" => PreviewKind::Video("video/mp4"),
        "webm" => PreviewKind::Video("video/webm"),
        "ogv" => PreviewKind::Video("video/ogg"),
        "mp3" => PreviewKind::Audio("audio/mpeg"),
        "flac" => PreviewKind::Audio("audio/flac"),
        "wav" => PreviewKind::Audio("audio/wav"),
        "m4a" => PreviewKind::Audio("audio/mp4"),
        "ogg" | "oga" | "opus" => PreviewKind::Audio("audio/ogg"),
        "html" | "htm" | "xhtml" | "svg" | "mhtml" => {
            PreviewKind::Unsupported("share.web_reason_active_content")
        }
        _ => PreviewKind::Unsupported("share.web_reason_unsupported_type"),
    }
}

fn mime_type(name: &str) -> &'static str {
    match preview_kind(name) {
        PreviewKind::Text => "text/plain; charset=utf-8",
        PreviewKind::Image(mime) | PreviewKind::Video(mime) | PreviewKind::Audio(mime) => mime,
        PreviewKind::Unsupported(_) => "application/octet-stream",
    }
}

fn inline_disposition(name: &str) -> String {
    format!("inline; {}", disposition_value(name))
}

fn attachment_disposition(name: &str) -> String {
    format!("attachment; {}", disposition_value(name))
}

fn disposition_value(name: &str) -> String {
    let name = name
        .chars()
        .filter(|character| !character.is_control() && *character != '\0')
        .collect::<String>();
    let safe = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, ' ' | '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let fallback = if safe.trim().is_empty() {
        "download".to_owned()
    } else {
        safe.trim().to_owned()
    };
    format!(
        "filename=\"{}\"; filename*=UTF-8''{}",
        fallback.replace(['"', '\\'], "_"),
        utf8_percent_encode(&name, RFC5987)
    )
}

const RFC5987: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

const STYLE: &str = r#"
:root{color-scheme:light dark;--canvas:#fff;--sidebar:#f8f8f8;--card:#fcfcfc;--hover:#f0f0f0;--selected:#e7e7e7;--ink:#202020;--body:#353535;--secondary:#626262;--muted:#686868;--disabled:#858585;--divider:#eaeaea;--outline:#dcdcdc;--ring:#5c5c5c}
@media(prefers-color-scheme:dark){:root{--canvas:#000;--sidebar:#060606;--card:#090909;--hover:#151515;--selected:#242424;--ink:#ededed;--body:#d6d6d6;--secondary:#b3b3b3;--muted:#acacac;--disabled:#757575;--divider:#202020;--outline:#343434;--ring:#acacac}}
*{box-sizing:border-box}html{min-height:100%}body{margin:0;min-height:100vh;display:flex;flex-direction:column;background:var(--canvas);color:var(--body);font:13px/1.5 "Microsoft YaHei UI","Segoe UI",sans-serif}a{color:inherit}
.topbar{background:var(--sidebar);border-bottom:1px solid var(--divider)}.topbar-inner{height:50px;width:min(1010px,calc(100% - 40px));margin:0 auto;display:flex;align-items:center;justify-content:space-between;gap:16px}.brand{display:flex;align-items:center;gap:10px;color:var(--ink);font-size:13px;font-weight:600;text-decoration:none;white-space:nowrap}.brand-mark{font:600 11px/1 Consolas,"SFMono-Regular",monospace}.top-title{color:var(--secondary);font-size:13px;white-space:nowrap}
main{width:min(1010px,calc(100% - 40px));margin:0 auto;padding-top:28px;flex:1;display:flex;flex-direction:column}.page-head{min-height:36px;display:flex;align-items:center;justify-content:space-between;gap:16px;margin-bottom:10px}.page-head h1{margin:0;color:var(--ink);font-size:16px;line-height:1.35;font-weight:600;overflow-wrap:anywhere}.crumbs{display:flex;align-items:center;flex-wrap:wrap;gap:8px;min-width:0;color:var(--secondary);font-size:13px}.crumbs a{color:var(--body);text-decoration:none}.crumbs a:hover{color:var(--ink);text-decoration:underline;text-underline-offset:3px}.crumbs [aria-current]{color:var(--ink)}
.icon{display:block;width:16px;height:16px;flex:none}.icon-button,.row-action{display:inline-flex;align-items:center;justify-content:center;width:32px;height:32px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);text-decoration:none}.row-action{width:30px;height:30px;border-color:transparent;background:transparent}.icon-button:hover,.row-action:hover{background:var(--hover);color:var(--ink)}
.icon-button:focus-visible,.row-action:focus-visible,.button:focus-visible,.page-button:focus-visible,.page-jump input:focus-visible,.page-size select:focus-visible,.page-size-submit:focus-visible,.crumbs a:focus-visible,.file-name:focus-visible{outline:2px solid var(--ring);outline-offset:2px}
.panel{background:var(--card);border:1px solid var(--outline);border-radius:4px;overflow:hidden}.listing{width:100%;border-collapse:collapse;table-layout:fixed}.listing th{height:36px;padding:0 14px;background:var(--sidebar);color:var(--secondary);font-size:12px;font-weight:400;text-align:left;border-bottom:1px solid var(--divider)}.listing td{height:54px;padding:8px 14px;vertical-align:middle;border-bottom:1px solid var(--divider)}.listing tbody tr:last-child td{border-bottom:0}.listing tbody tr:hover{background:var(--hover)}.listing .type{width:180px}.listing .size{width:120px}.listing .modified{width:160px}.listing .actions{width:92px;text-align:right;white-space:nowrap}
.file-cell{display:flex;align-items:center;gap:10px;min-width:0}.file-icon{display:inline-flex;align-items:center;justify-content:center;flex:none;width:22px;color:var(--body)}.file-icon .icon{width:18px;height:18px}.file-copy{min-width:0;display:flex;flex-direction:column;gap:1px}.file-name{color:var(--ink);font-size:14px;line-height:1.4;text-decoration:none;overflow-wrap:anywhere}a.file-name:hover{text-decoration:underline;text-underline-offset:3px}.mobile-meta{display:none;color:var(--secondary);font-size:12px}.unavailable{color:var(--secondary)}.unavailable .file-name{color:var(--secondary)}
.button{display:inline-flex;align-items:center;justify-content:center;gap:8px;height:34px;padding:0 12px;border:1px solid var(--ink);border-radius:4px;background:var(--ink);color:var(--canvas);font-weight:600;text-decoration:none;white-space:nowrap}.button .icon{width:15px;height:15px}.button:hover{opacity:.84}.pagination-bar{display:flex;align-items:center;justify-content:space-between;gap:12px;padding-bottom:10px}.page-size{display:flex;align-items:center;gap:8px;color:var(--secondary);font-size:12px}.page-size select{height:30px;min-width:72px;padding:0 8px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font:inherit}.page-size-submit{display:inline-flex;align-items:center;justify-content:center;width:30px;height:30px;padding:0;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body)}.pager{display:flex;align-items:center;justify-content:flex-end;flex-wrap:wrap;gap:8px;padding:10px 0}.pagination-bar .pager{padding:0}.page-button{display:inline-flex;align-items:center;justify-content:center;gap:6px;height:30px;padding:0 10px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font-size:12px;text-decoration:none}.page-button:hover{background:var(--hover);color:var(--ink)}.page-button.disabled{color:var(--disabled);background:var(--card)}.page-jump{display:flex;align-items:center;gap:6px}.page-jump input[type=number]{width:58px;height:30px;padding:0 6px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font:inherit;text-align:center}.page-jump .page-button{padding:0 8px}.page-status{color:var(--secondary);font-size:12px;white-space:nowrap}
.empty{min-height:150px;display:flex;align-items:center;justify-content:center;padding:28px;text-align:center;color:var(--secondary)}.empty p{margin:0}.panel-head{height:36px;padding:0 14px;display:flex;align-items:center;justify-content:space-between;gap:16px;border-bottom:1px solid var(--divider);color:var(--secondary);font-size:12px}.panel-head h1{margin:0;color:var(--body);font-size:13px;font-weight:400}.text-preview{margin:0;padding:18px 20px;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;background:var(--card);color:var(--body);font:12px/1.7 Consolas,"SFMono-Regular",monospace}
.media{min-height:220px;display:grid;place-items:center;background:var(--canvas)}.media img,.media video{display:block;max-width:100%;max-height:75vh}.media audio{display:block;width:min(520px,calc(100% - 32px))}.media-meta{margin:8px 0 0;color:var(--secondary);font-size:12px}.site-footer{margin-top:auto;min-height:48px;padding:14px 0;border-top:1px solid var(--divider);display:flex;align-items:center;justify-content:space-between;gap:16px;color:var(--secondary);font-size:12px}
@media(max-width:640px){.topbar-inner,main{width:calc(100% - 24px)}main{padding-top:18px}.page-head{align-items:flex-start}.crumbs{gap:6px;padding-top:6px}.listing .type,.listing .size,.listing .modified{display:none}.listing th,.listing td{padding-left:10px;padding-right:10px}.listing td{height:60px}.listing .actions{width:72px}.mobile-meta{display:block}.button{height:32px;padding:0 10px}.pagination-bar{flex-wrap:wrap;gap:8px}.pagination-bar .pager{flex:1;justify-content:flex-end}.pager{justify-content:space-between}.text-preview{padding:14px}.site-footer{padding:12px 0}}
"#;

const SCRIPT: &str = r#"
(()=>{const name="casurea_visitor";let memory="";function fresh(){return crypto.randomUUID?crypto.randomUUID():Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,"0")).join("")}function read(){try{const hit=document.cookie.split(";").map(v=>v.trim()).find(v=>v.startsWith(name+"="));return hit?decodeURIComponent(hit.slice(name.length+1)):""}catch(_){return ""}}function id(){let value=read();if(!value){value=memory||fresh();memory=value;try{document.cookie=name+"="+encodeURIComponent(value)+"; Path=/; SameSite=Lax"}catch(_){}}return value}function beat(){fetch("/api/heartbeat?id="+encodeURIComponent(id()),{cache:"no-store",credentials:"same-origin"}).catch(()=>{})}for(const select of document.querySelectorAll("select[data-page-size]"))select.addEventListener("change",()=>select.form?.submit());beat();setInterval(beat,15000);document.addEventListener("visibilitychange",()=>{if(!document.hidden)beat()})})();
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::network::file_share::model::Share;

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    async fn exchange(port: u16, request: &str) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        let split = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8_lossy(&response[..split]).into_owned();
        let status = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head, response[split + 4..].to_vec())
    }

    async fn fixture() -> (
        tempfile::TempDir,
        Controller,
        u16,
        tokio::task::JoinHandle<()>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("报告 一.txt"), b"hello world").unwrap();
        std::fs::write(
            directory.path().join("page.html"),
            b"<script>alert(1)</script>",
        )
        .unwrap();
        let root = path::canonical_selection(directory.path()).unwrap();
        let config = RuntimeConfig {
            port: free_port(),
            allow_external: false,
            trusted: Vec::new(),
            shares: vec![Share {
                id: "shared".into(),
                name: "项目资料".into(),
                path: root,
                kind: SharedPathKind::Directory,
            }],
        };
        let port = config.port;
        let controller = Controller::for_test(config);
        let (generation, config, stop) = controller.begin_start().unwrap();
        let bound = bind(&config).await.unwrap();
        assert!(controller.mark_running(
            generation,
            bound.endpoints(),
            bound.candidate_endpoints(),
            bound.notice()
        ));
        let worker = controller.clone();
        let handle = tokio::spawn(async move { bound.run(worker, stop).await });
        (directory, controller, port, handle)
    }

    #[test]
    fn advertised_endpoints_keep_multiple_lan_addresses_and_hide_public_ones_by_policy() {
        let endpoint = |value: &str| {
            let address = value.parse::<IpAddr>().unwrap();
            Endpoint {
                family: if address.is_ipv6() { "IPv6" } else { "IPv4" },
                url: format!("http://{address}/"),
                address,
            }
        };
        let ip = |value: &str| value.parse::<IpAddr>().unwrap();
        let candidates = vec![
            endpoint("127.0.0.1"),
            endpoint("192.168.1.20"),
            endpoint("10.0.0.5"),
            endpoint("203.0.113.4"),
            endpoint("::1"),
            endpoint("fd12::20"),
            endpoint("fe80::20"),
            endpoint("2001:db8::20"),
        ];
        let mut config = RuntimeConfig {
            port: 8080,
            allow_external: false,
            trusted: Vec::new(),
            shares: Vec::new(),
        };

        let local = filter_endpoints(&config, &candidates);
        assert!(local.iter().any(|item| item.address == ip("192.168.1.20")));
        assert!(local.iter().any(|item| item.address == ip("10.0.0.5")));
        assert!(local.iter().any(|item| item.address == ip("fd12::20")));
        assert!(!local.iter().any(|item| item.address == ip("fe80::20")));
        assert!(!local.iter().any(|item| item.address == ip("203.0.113.4")));
        assert!(!local.iter().any(|item| item.address == ip("2001:db8::20")));
        assert!(!local.iter().any(|item| item.address.is_loopback()));

        config.allow_external = true;
        let all = filter_endpoints(&config, &candidates);
        assert!(all.iter().any(|item| item.address == ip("203.0.113.4")));
        assert!(all.iter().any(|item| item.address == ip("2001:db8::20")));
        assert!(!all.iter().any(|item| item.address == ip("fe80::20")));
        assert_eq!(all.iter().filter(|item| item.address.is_ipv6()).count(), 2);
        assert_eq!(all.iter().filter(|item| item.address.is_ipv4()).count(), 3);
        assert_eq!(
            all.iter()
                .map(|item| item.address.to_string())
                .collect::<Vec<_>>(),
            [
                "192.168.1.20",
                "fd12::20",
                "10.0.0.5",
                "2001:db8::20",
                "203.0.113.4"
            ]
        );

        config.allow_external = false;
        let fallback = filter_endpoints(
            &config,
            &[
                endpoint("127.0.0.1"),
                endpoint("203.0.113.4"),
                endpoint("::1"),
                endpoint("2001:db8::20"),
            ],
        );
        assert_eq!(fallback.len(), 2);
        assert!(fallback.iter().all(|item| item.address.is_loopback()));

        let global = endpoint_for_address(
            8080,
            LocalAddress {
                address: ip("fd12::20"),
                scope_id: 0,
            },
        );
        assert_eq!(global.url, "http://[fd12::20]:8080/");
    }

    #[test]
    fn advertised_addresses_skip_scope_only_ipv6_and_disabled_families() {
        let ip = |value: &str| value.parse::<IpAddr>().unwrap();
        assert!(advertise_address(ip("192.168.1.20"), true, true));
        assert!(advertise_address(ip("fd12::20"), true, true));
        assert!(!advertise_address(ip("fe80::20"), true, true));
        assert!(!advertise_address(ip("203.0.113.4"), false, true));
        assert!(!advertise_address(ip("fd12::20"), true, false));
        assert!(!advertise_address(ip("0.0.0.0"), true, true));
        assert!(!advertise_address(ip("ff02::1"), true, true));
    }

    #[test]
    fn temporary_random_suffix_addresses_are_excluded_only_for_ipv6() {
        let ip = |value: &str| value.parse::<IpAddr>().unwrap();
        assert!(is_temporary_ipv6(
            ip("2409:8a04:5f12:39a0:b9d5:8b07:a628:dd23"),
            true
        ));
        assert!(!is_temporary_ipv6(
            ip("2409:8a04:5f12:39a0:defe:7ce8:203d:5a59"),
            false
        ));
        assert!(!is_temporary_ipv6(ip("192.168.1.20"), true));
    }

    #[test]
    fn range_semantics_cover_open_suffix_empty_and_multiple_ranges() {
        assert!(matches!(select_range(None, 10), RangeSelection::Full));
        assert!(matches!(
            select_range(Some("bytes=2-5"), 10),
            RangeSelection::Partial(2, 5)
        ));
        assert!(matches!(
            select_range(Some("bytes=8-"), 10),
            RangeSelection::Partial(8, 9)
        ));
        assert!(matches!(
            select_range(Some("bytes=-3"), 10),
            RangeSelection::Partial(7, 9)
        ));
        assert!(matches!(
            select_range(Some("bytes=0-0"), 0),
            RangeSelection::Unsatisfiable
        ));
        assert!(matches!(
            select_range(Some("bytes=0-1,3-4"), 10),
            RangeSelection::Full
        ));
        assert!(matches!(
            select_range(Some("bytes=10-"), 10),
            RangeSelection::Unsatisfiable
        ));
    }

    #[test]
    fn disposition_has_safe_ascii_and_rfc5987_unicode_values() {
        let value = attachment_disposition("报告 \"最终\"\r\n.txt");
        assert!(!value.contains('\r'));
        assert!(!value.contains('\n'));
        assert!(value.contains("filename=\""));
        assert!(value.contains("filename*=UTF-8''"));
        assert!(value.contains("%E6%8A%A5%E5%91%8A"));
    }

    #[test]
    fn text_decoder_rejects_bad_encoding_and_accepts_utf16_bom() {
        assert_eq!(decode_text(b"hello").unwrap(), "hello");
        assert!(decode_text(&[0xc3, 0x28]).is_err());
        assert_eq!(decode_text(&[0xff, 0xfe, b'A', 0, b'B', 0]).unwrap(), "AB");
    }

    #[test]
    fn path_segments_decode_once_and_reject_encoded_separators() {
        let (_, path) = split_share_path("id/a%20b").unwrap();
        assert_eq!(path, ["a b"]);
        let (_, path) = split_share_path("id/a%2520b").unwrap();
        assert_eq!(path, ["a%20b"]);
        assert!(split_share_path("id/a%2Fb").is_ok());
        assert!(
            path::resolve(
                std::path::Path::new("."),
                SharedPathKind::Directory,
                &split_share_path("id/a%2Fb").unwrap().1
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn real_http_round_trip_serves_preview_head_and_single_ranges() {
        let (_directory, controller, port, worker) = fixture().await;
        let name = utf8_percent_encode("报告 一.txt", URL_COMPONENT).to_string();
        let (status, head, body) = exchange(
            port,
            &format!(
                "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains("Content-Disposition: inline;"));
        assert_eq!(body, b"hello world");

        let (status, head, body) = exchange(
            port,
            &format!(
                "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-4\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 206);
        assert!(head.contains("Content-Range: bytes 1-4/11"));
        assert_eq!(body, b"ello");

        let (status, head, body) = exchange(
            port,
            &format!(
                "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-4\r\nIf-Range: \"unverified\"\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 200);
        assert!(!head.contains("Content-Range:"));
        assert_eq!(body, b"hello world");

        let (status, head, body) = exchange(
            port,
            &format!(
                "HEAD /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains("Content-Length: 11"));
        assert!(body.is_empty());

        let (status, head, _) = exchange(
            port,
            &format!(
                "GET /d/shared/{name} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=99-\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(status, 416);
        assert!(head.contains("Content-Range: bytes */11"));

        controller.stop();
        timeout(Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn browser_pages_escape_names_and_active_content_only_downloads() {
        let (directory, controller, port, worker) = fixture().await;
        std::fs::write(directory.path().join("song.mp3"), b"mp3").unwrap();
        std::fs::write(directory.path().join("album.flac"), b"flac").unwrap();
        let (status, _, body) = exchange(
            port,
            "GET /view/shared/?size=200 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let page = String::from_utf8(body).unwrap();
        assert!(page.contains("%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt"));
        assert!(!page.contains("<script>alert(1)</script>"));

        let (status, _, body) = exchange(
            port,
            "GET / HTTP/1.1\r\nHost: localhost\r\nAccept-Language: en-US\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let page = String::from_utf8(body).unwrap();
        assert!(page.contains("<html lang=\"en-US\">"));
        assert!(page.contains("File sharing"));
        assert!(page.contains("/assets/file-share.css?v=2"));
        assert!(!page.contains("fonts.googleapis"));

        for (name, mime) in [("song.mp3", "audio/mpeg"), ("album.flac", "audio/flac")] {
            let (status, _, body) = exchange(
                port,
                &format!(
                    "GET /view/shared/{name} HTTP/1.1\r\nHost: localhost\r\nAccept-Language: en-US\r\nConnection: close\r\n\r\n"
                ),
            )
            .await;
            assert_eq!(status, 200);
            let page = String::from_utf8(body).unwrap();
            assert!(page.contains("<audio controls"));
            assert!(page.contains("Audio preview"));

            let (status, head, _) = exchange(
                port,
                &format!(
                    "GET /s/shared/{name} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
                ),
            )
            .await;
            assert_eq!(status, 200);
            assert!(head.contains(&format!("Content-Type: {mime}")));
            assert!(head.contains("Content-Disposition: inline;"));
        }

        let (status, head, body) = exchange(
            port,
            "GET /s/shared/page.html HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains("Content-Disposition: attachment;"));
        assert_eq!(body, b"<script>alert(1)</script>");

        let (status, _, _) = exchange(
            port,
            "GET /s/shared/%2e%2e/page.html HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 404);

        let (status, _, body) = exchange(
            port,
            "GET /api/heartbeat?id=visitor-12345678 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(body, b"ok");
        assert_eq!(controller.activity.snapshot().1, 1);

        controller.stop();
        timeout(Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn directory_pages_reach_every_entry_with_the_compact_neutral_layout() {
        let (directory, controller, port, worker) = fixture().await;
        for index in 0..205 {
            std::fs::write(directory.path().join(format!("entry-{index:03}.txt")), b"x").unwrap();
        }

        let (status, _, body) = exchange(
            port,
            "GET /view/shared/ HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let first = String::from_utf8(body).unwrap();
        assert!(first.contains("entry-000.txt"));
        assert!(!first.contains("entry-204.txt"));
        assert!(first.contains("?page=2"));
        assert!(first.contains("class=\"mobile-meta\""));
        assert!(!first.contains("class=\"lede\""));
        assert!(first.contains("data-page-size"));
        assert!(first.contains("<option value=\"50\" selected>50</option>"));
        assert!(first.contains("class=\"page-jump\""));
        assert!(first.contains("type=\"number\" name=\"page\" min=\"1\" max=\"5\" value=\"1\""));

        let (status, _, body) = exchange(
            port,
            "GET /view/shared/?page=2&size=200 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let second = String::from_utf8(body).unwrap();
        assert!(second.contains("entry-204.txt"));
        assert!(!second.contains("entry-000.txt"));
        assert!(second.contains("?page=1"));

        let (status, _, body) = exchange(
            port,
            "GET /view/shared/?page=999&size=200 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        assert!(String::from_utf8(body).unwrap().contains("entry-204.txt"));

        let (status, _, body) = exchange(
            port,
            "GET /view/shared/?size=20 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let smaller = String::from_utf8(body).unwrap();
        assert!(smaller.contains("entry-019.txt"));
        assert!(!smaller.contains("entry-020.txt"));
        assert!(smaller.contains("<option value=\"20\" selected>20</option>"));
        assert!(smaller.contains("?page=2&amp;size=20"));

        let (status, _, body) = exchange(
            port,
            "GET /assets/file-share.css HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        let style = String::from_utf8(body).unwrap();
        assert!(style.contains("--canvas:#fff"));
        assert!(style.contains("--ink:#202020"));
        assert!(!style.contains("#146c4c"));
        assert!(!style.contains("#65c59a"));
        assert!(!style.contains("fonts.googleapis"));

        controller.stop();
        timeout(Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn stop_cancels_a_blocked_download_and_releases_the_port() {
        let (directory, controller, port, worker) = fixture().await;
        std::fs::File::create(directory.path().join("large.bin"))
            .unwrap()
            .set_len(16 * 1024 * 1024)
            .unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(
                b"GET /d/shared/large.bin HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut response = Vec::with_capacity(512);
        while !response.ends_with(b"\r\n\r\n") {
            let mut byte = [0u8; 1];
            client.read_exact(&mut byte).await.unwrap();
            response.push(byte[0]);
        }
        assert!(String::from_utf8_lossy(&response).contains("Content-Length: 16777216"));
        assert_eq!(controller.activity.active_downloads(), 1);

        controller.stop();
        timeout(Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap();
        drop(client);
        assert_eq!(controller.activity.active_downloads(), 0);
        assert_eq!(controller.activity.snapshot().1, 0);
        std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    }
}
