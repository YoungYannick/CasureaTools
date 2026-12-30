use super::{number, text};
use crate::platform::{LocalPort, ProcessIssue, TcpState, TerminateError};
use std::collections::HashMap;
use std::mem::offset_of;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV6};
use std::path::Path;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, FILETIME, HANDLE,
    WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{
    GetProcessTimes, IsProcessCritical, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{BOOL, Error, HRESULT, Owned, PWSTR};
use wmi::WMIConnection;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Endpoint {
    address: SocketAddr,
    remote: Option<SocketAddr>,
    tcp: Option<TcpState>,
    pid: u32,
}

impl Endpoint {
    fn tcp(pid: u32, address: SocketAddr, remote: SocketAddr, state: u32) -> Self {
        let state = match MIB_TCP_STATE(state as i32) {
            MIB_TCP_STATE_CLOSED => TcpState::Closed,
            MIB_TCP_STATE_LISTEN => TcpState::Listen,
            MIB_TCP_STATE_ESTAB => TcpState::Established,
            MIB_TCP_STATE_SYN_SENT => TcpState::Transition("SYN_SENT"),
            MIB_TCP_STATE_SYN_RCVD => TcpState::Transition("SYN_RECEIVED"),
            MIB_TCP_STATE_FIN_WAIT1 => TcpState::Transition("FIN_WAIT_1"),
            MIB_TCP_STATE_FIN_WAIT2 => TcpState::Transition("FIN_WAIT_2"),
            MIB_TCP_STATE_CLOSE_WAIT => TcpState::Transition("CLOSE_WAIT"),
            MIB_TCP_STATE_CLOSING => TcpState::Transition("CLOSING"),
            MIB_TCP_STATE_LAST_ACK => TcpState::Transition("LAST_ACK"),
            MIB_TCP_STATE_TIME_WAIT => TcpState::Transition("TIME_WAIT"),
            MIB_TCP_STATE_DELETE_TCB => TcpState::Transition("DELETE_TCB"),
            _ => TcpState::Unknown(state),
        };
        Self {
            address,
            // 监听行的远端字段没有定义，不能作为有效地址展示或参与复核
            remote: (state != TcpState::Listen).then_some(remote),
            tcp: Some(state),
            pid,
        }
    }

    fn udp(pid: u32, address: SocketAddr) -> Self {
        Self {
            address,
            remote: None,
            tcp: None,
            pid,
        }
    }
}

fn ipv4(addr: u32, port: u32) -> SocketAddr {
    SocketAddr::from((
        Ipv4Addr::from(addr.to_ne_bytes()),
        u16::from_be(port as u16),
    ))
}

fn ipv6(addr: [u8; 16], scope: u32, port: u32) -> SocketAddr {
    SocketAddrV6::new(
        addr.into(),
        u16::from_be(port as u16),
        0,
        u32::from_be(scope),
    )
    .into()
}

// 本机表在两次读取之间可能增长，允许重试并限制每张表的内存占用
fn endpoints(udp: bool, v6: bool, class: TCP_TABLE_CLASS) -> Result<Vec<Endpoint>, ()> {
    let family = u32::from(if v6 { AF_INET6 } else { AF_INET }.0);
    let mut data = Vec::<u32>::new();
    for _ in 0..4 {
        let mut size = size_of_val(data.as_slice()) as u32;
        let ptr = (!data.is_empty()).then(|| data.as_mut_ptr().cast());
        // SAFETY: ptr 仅在 data 非空时指向可写容量，size 与容量一致且系统可回写所需大小
        let code = unsafe {
            if udp {
                GetExtendedUdpTable(ptr, &mut size, false, family, UDP_TABLE_OWNER_PID, 0)
            } else {
                GetExtendedTcpTable(ptr, &mut size, false, family, class, 0)
            }
        };
        if code == ERROR_INSUFFICIENT_BUFFER.0 && size <= 32 * 1024 * 1024 {
            data.resize((size as usize).div_ceil(size_of::<u32>()), 0);
            continue;
        }
        if code != 0 {
            return Err(());
        }
        let count = *data.first().ok_or(())? as usize;
        macro_rules! read {
            ($table:ty, $row:ty, $r:ident => $entry:expr) => {{
                // 四种行只含无符号整数，按系统声明的表头偏移和行对齐读取
                let body = data
                    .get(offset_of!($table, table) / size_of::<u32>()..)
                    .ok_or(())?;
                // SAFETY: 端口表只含无符号整数，表头偏移与 u32 缓冲区满足行对齐，前缀和计数会在使用前核对
                let (prefix, rows, _) = unsafe { body.align_to::<$row>() };
                if !prefix.is_empty() || count > rows.len() {
                    return Err(());
                }
                rows[..count].iter().map(|$r| $entry).collect()
            }};
        }
        return Ok(match (udp, v6) {
            (false, false) => {
                read!(MIB_TCPTABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, r => Endpoint::tcp(
                    r.dwOwningPid, ipv4(r.dwLocalAddr, r.dwLocalPort),
                    ipv4(r.dwRemoteAddr, r.dwRemotePort), r.dwState))
            }
            (false, true) => {
                read!(MIB_TCP6TABLE_OWNER_PID, MIB_TCP6ROW_OWNER_PID, r => Endpoint::tcp(
                    r.dwOwningPid, ipv6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort),
                    ipv6(r.ucRemoteAddr, r.dwRemoteScopeId, r.dwRemotePort), r.dwState))
            }
            (true, false) => {
                read!(MIB_UDPTABLE_OWNER_PID, MIB_UDPROW_OWNER_PID, r => Endpoint::udp(
                    r.dwOwningPid, ipv4(r.dwLocalAddr, r.dwLocalPort)))
            }
            (true, true) => {
                read!(MIB_UDP6TABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, r => Endpoint::udp(
                    r.dwOwningPid, ipv6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort)))
            }
        });
    }
    Err(())
}

#[derive(Default)]
struct Service {
    name: String,
    description: String,
}

// 共享宿主的 PID 无法唯一确定服务，查询中断时也不使用不完整的映射
fn services() -> Option<HashMap<u32, Service>> {
    let mut services = HashMap::new();
    let cim = WMIConnection::new().ok()?;
    let rows = cim
        .exec_query("SELECT ProcessId, Name, Description FROM Win32_Service WHERE ProcessId > 0")
        .ok()?;
    for row in rows {
        let row = row.ok()?;
        let pid = number(&row, "ProcessId") as u32;
        if pid > 4 {
            services
                .entry(pid)
                .and_modify(|s| *s = Service::default())
                .or_insert_with(|| Service {
                    name: text(&row, "Name"),
                    description: text(&row, "Description"),
                });
        }
    }
    Some(services)
}

fn timestamp(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn started(process: HANDLE) -> Result<u64, ProcessIssue> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: process 是 OpenProcess 返回的有效句柄，四个 FILETIME 输出均可写
    unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) }
        .map_err(process_issue)?;
    if timestamp(end) != 0 {
        return Err(ProcessIssue::Exited);
    }
    Ok(timestamp(start))
}

fn noncritical(process: HANDLE) -> Result<(), ProcessIssue> {
    let mut critical = BOOL::default();
    // SAFETY: process 是有效进程句柄，critical 是可写输出引用
    unsafe { IsProcessCritical(process, &mut critical) }.map_err(process_issue)?;
    if critical.as_bool() {
        return Err(ProcessIssue::Critical);
    }
    Ok(())
}

fn process_path(process: HANDLE) -> Result<String, ProcessIssue> {
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: process 是有效进程句柄，buffer 可写且容量与传入长度一致
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .map_err(process_issue)?;
    String::from_utf16(&buffer[..size as usize]).map_err(|_| ProcessIssue::Unavailable)
}

#[derive(Default)]
struct Process {
    path: String,
    started: Option<u64>,
    issue: Option<ProcessIssue>,
}

fn process_issue(err: Error) -> ProcessIssue {
    match failure(err) {
        TerminateError::Denied => ProcessIssue::Denied,
        TerminateError::Changed => ProcessIssue::Exited,
        TerminateError::Failed => ProcessIssue::Unavailable,
    }
}

fn process_info(pid: u32, snapshot: u64) -> Result<Process, ProcessIssue> {
    if pid == 0 {
        return Err(ProcessIssue::Unavailable);
    }
    // SAFETY: OpenProcess 成功后返回的句柄交给 Owned，离开作用域时只关闭一次
    let process = unsafe {
        Owned::new(
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(process_issue)?,
        )
    };
    let start = started(*process)?;
    if start > snapshot {
        return Err(ProcessIssue::Exited);
    }
    Ok(Process {
        path: process_path(*process)?,
        started: Some(start),
        issue: noncritical(*process).err(),
    })
}

pub(crate) fn local_ports() -> Result<(Vec<LocalPort>, bool), ()> {
    collect(TCP_TABLE_OWNER_PID_LISTENER)
}

pub(crate) fn connections() -> Result<(Vec<LocalPort>, bool), ()> {
    collect(TCP_TABLE_OWNER_PID_ALL)
}

fn collect(class: TCP_TABLE_CLASS) -> Result<(Vec<LocalPort>, bool), ()> {
    // SAFETY: 函数不接收指针参数，直接返回当前系统时间
    let snapshot = timestamp(unsafe { GetSystemTimeAsFileTime() });
    let mut missing = 0;
    let mut entries = Vec::new();
    for (udp, v6) in [(false, false), (false, true), (true, false), (true, true)] {
        match endpoints(udp, v6, class) {
            Ok(table) => entries.extend(table),
            Err(()) => missing += 1,
        }
    }
    if missing == 4 {
        return Err(());
    }
    // 只有端口检测需要 WMI 服务信息和去重，连接快照保留系统表中的各行
    let services = if class == TCP_TABLE_OWNER_PID_LISTENER {
        entries.sort_unstable_by_key(|e| (e.address.port(), e.tcp.is_none(), e.address, e.pid));
        entries.dedup();
        services().unwrap_or_else(|| {
            missing += 1;
            HashMap::new()
        })
    } else {
        entries.sort_unstable_by_key(|e| (e.pid, e.tcp.is_none(), e.address, e.remote));
        HashMap::new()
    };
    let mut processes = HashMap::new();
    let mut ports = Vec::with_capacity(entries.len());
    for Endpoint {
        address,
        remote,
        tcp,
        pid,
    } in entries
    {
        let process = processes.entry(pid).or_insert_with(|| {
            process_info(pid, snapshot).unwrap_or_else(|issue| Process {
                issue: Some(issue),
                ..Default::default()
            })
        });
        let service = services.get(&pid);
        let name = Path::new(&process.path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        ports.push(LocalPort {
            address,
            remote,
            tcp,
            pid,
            name: name.to_owned(),
            path: process.path.clone(),
            started: process.started,
            issue: process.issue,
            service: service.map(|s| s.name.clone()).unwrap_or_default(),
            description: service.map(|s| s.description.clone()).unwrap_or_default(),
        });
    }
    Ok((ports, missing != 0))
}

fn failure(err: Error) -> TerminateError {
    if err.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) {
        TerminateError::Denied
    } else if err.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) {
        TerminateError::Changed
    } else {
        TerminateError::Failed
    }
}

pub(crate) fn terminate_owner(owner: &LocalPort) -> Result<(), TerminateError> {
    if !owner.can_terminate() {
        return Err(TerminateError::Denied);
    }
    // 校验与结束操作使用同一进程句柄，防止确认期间 PID 被复用
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
    // SAFETY: OpenProcess 成功后返回的句柄交给 Owned，离开作用域时只关闭一次
    let process = unsafe { Owned::new(OpenProcess(access, false, owner.pid).map_err(failure)?) };
    if started(*process).ok() != owner.started || process_path(*process).as_ref() != Ok(&owner.path)
    {
        return Err(TerminateError::Changed);
    }
    let class = if owner.remote.is_some() {
        TCP_TABLE_OWNER_PID_ALL
    } else {
        TCP_TABLE_OWNER_PID_LISTENER
    };
    let current = endpoints(owner.is_udp(), owner.address.is_ipv6(), class)
        .map_err(|_| TerminateError::Failed)?;
    if !current
        .iter()
        .any(|e| e.pid == owner.pid && e.address == owner.address && e.remote == owner.remote)
    {
        return Err(TerminateError::Changed);
    }
    if noncritical(*process).is_err() {
        return Err(TerminateError::Denied);
    }
    // SAFETY: process 已核对 PID、路径和启动时间，并包含 PROCESS_TERMINATE 权限
    unsafe { TerminateProcess(*process, 1) }.map_err(failure)?;
    // SAFETY: process 包含 PROCESS_SYNCHRONIZE 且仍在 Owned 生命周期内
    if unsafe { WaitForSingleObject(*process, 2000) } != WAIT_OBJECT_0 {
        return Err(TerminateError::Failed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream, UdpSocket};
    use std::process::{Command, Stdio};

    #[test]
    fn connections_include_both_families_and_distinct_peers() {
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let listener = TcpListener::bind(address).unwrap();
            let local = listener.local_addr().unwrap();
            let udp = UdpSocket::bind(address).unwrap();
            let first = TcpStream::connect(local).unwrap();
            let (_a, peer_a) = listener.accept().unwrap();
            let second = TcpStream::connect(local).unwrap();
            let (_b, peer_b) = listener.accept().unwrap();
            let (rows, _) = connections().unwrap();
            let find = |addr, remote, tcp| {
                rows.iter()
                    .find(|r| {
                        r.pid == std::process::id()
                            && r.address == addr
                            && r.remote == remote
                            && r.tcp == tcp
                    })
                    .unwrap()
            };
            let listening = find(local, None, Some(TcpState::Listen));
            assert!(!listening.path.is_empty());
            assert_eq!(terminate_owner(listening), Err(TerminateError::Denied));
            assert_eq!(
                find(udp.local_addr().unwrap(), None, None).started,
                listening.started
            );
            for (stream, peer) in [(first, peer_a), (second, peer_b)] {
                assert_eq!(stream.local_addr().unwrap(), peer);
                find(local, Some(peer), Some(TcpState::Established));
                find(peer, Some(local), Some(TcpState::Established));
            }
        }
    }

    #[test]
    fn tcp_and_udp_owners_are_rechecked_before_termination() {
        const FIXTURE: &str = "CTS_TEST_PORT_OWNER";
        if std::env::var_os(FIXTURE).is_some() {
            let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
            let udp = UdpSocket::bind("[::1]:0")
                .or_else(|_| UdpSocket::bind("127.0.0.1:0"))
                .unwrap();
            println!(
                "\nready {} {}",
                tcp.local_addr().unwrap(),
                udp.local_addr().unwrap()
            );
            // 父进程异常退出时管道自动关闭，避免残留测试进程
            let _ = std::io::stdin().read_line(&mut String::new());
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "tcp_and_udp_owners_are_rechecked_before_termination",
                "--nocapture",
            ])
            .env(FIXTURE, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let line = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .find(|line| line.starts_with("ready "))
            .unwrap();
        let (tcp, udp) = line[6..].split_once(' ').unwrap();
        let (ports, _) = local_ports().unwrap();
        assert!(
            ports
                .iter()
                .all(|p| p.remote.is_none() && p.tcp.is_none_or(|s| s == TcpState::Listen))
        );
        let fixture = |address: &str, is_udp| {
            let addr = address.parse::<SocketAddr>().unwrap();
            ports
                .iter()
                .find(|p| p.pid == child.id() && p.address == addr && p.is_udp() == is_udp)
                .unwrap()
        };
        let owner = fixture(tcp, false);
        assert!(owner.can_terminate());
        assert_eq!(fixture(udp, true).started, owner.started);
        let mut changed = owner.clone();
        changed.started = Some(1);
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        let mut changed = owner.clone();
        changed.path.push('x');
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        let mut changed = owner.clone();
        changed.remote = Some("127.0.0.1:0".parse().unwrap());
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        let mut changed = owner.clone();
        changed.address.set_port(0);
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        changed.pid = std::process::id();
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Denied));
        assert!(child.try_wait().unwrap().is_none());
        terminate_owner(owner).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }
}
