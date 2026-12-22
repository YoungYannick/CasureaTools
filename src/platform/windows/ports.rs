use super::{number, text};
use crate::platform::{LocalPort, TerminateError};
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
    pid: u32,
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
fn endpoints(udp: bool, v6: bool) -> Result<Vec<Endpoint>, ()> {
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
                GetExtendedTcpTable(
                    ptr,
                    &mut size,
                    false,
                    family,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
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
            ($table:ty, $row:ty, $r:ident => $addr:expr) => {{
                // 四种行只含无符号整数，按系统声明的表头偏移和行对齐读取
                let body = data
                    .get(offset_of!($table, table) / size_of::<u32>()..)
                    .ok_or(())?;
                // SAFETY: 端口表只含无符号整数，表头偏移与 u32 缓冲区满足行对齐，前缀和计数会在使用前核对
                let (prefix, rows, _) = unsafe { body.align_to::<$row>() };
                if !prefix.is_empty() || count > rows.len() {
                    return Err(());
                }
                rows[..count]
                    .iter()
                    .map(|$r| Endpoint {
                        address: $addr,
                        pid: $r.dwOwningPid,
                    })
                    .collect()
            }};
        }
        return Ok(match (udp, v6) {
            (false, false) => {
                read!(MIB_TCPTABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, r => ipv4(r.dwLocalAddr, r.dwLocalPort))
            }
            (false, true) => {
                read!(MIB_TCP6TABLE_OWNER_PID, MIB_TCP6ROW_OWNER_PID, r => ipv6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort))
            }
            (true, false) => {
                read!(MIB_UDPTABLE_OWNER_PID, MIB_UDPROW_OWNER_PID, r => ipv4(r.dwLocalAddr, r.dwLocalPort))
            }
            (true, true) => {
                read!(MIB_UDP6TABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID, r => ipv6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort))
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

fn started(process: HANDLE) -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: process 是 OpenProcess 返回的有效句柄，四个 FILETIME 输出均可写
    unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) }.ok()?;
    (timestamp(end) == 0).then(|| timestamp(start))
}

fn noncritical(process: HANDLE) -> bool {
    let mut critical = BOOL::default();
    // SAFETY: process 是有效进程句柄，critical 是可写输出引用
    unsafe { IsProcessCritical(process, &mut critical) }.is_ok() && !critical.as_bool()
}

fn process_path(process: HANDLE) -> Option<String> {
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
    .ok()?;
    String::from_utf16(&buffer[..size as usize]).ok()
}

#[derive(Default)]
struct Process {
    path: String,
    started: Option<u64>,
}

fn process_info(pid: u32, snapshot: u64) -> Option<Process> {
    // SAFETY: OpenProcess 成功后返回的句柄交给 Owned，离开作用域时只关闭一次
    let process =
        unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?) };
    let start = started(*process)?;
    if start > snapshot {
        return None;
    }
    Some(Process {
        path: process_path(*process).unwrap_or_default(),
        started: noncritical(*process).then_some(start),
    })
}

// 返回值中的布尔值标记是否缺少部分协议或地址族的端口表
pub(crate) fn local_ports() -> Result<(Vec<LocalPort>, bool), ()> {
    // SAFETY: 函数不接收指针参数，直接返回当前系统时间
    let snapshot = timestamp(unsafe { GetSystemTimeAsFileTime() });
    let mut missing = 0;
    let mut entries = Vec::new();
    for (udp, v6) in [(false, false), (false, true), (true, false), (true, true)] {
        match endpoints(udp, v6) {
            Ok(table) => entries.extend(table.into_iter().map(|e| (udp, e))),
            Err(()) => missing += 1,
        }
    }
    if missing == 4 {
        return Err(());
    }
    entries.sort_unstable_by_key(|(udp, e)| (e.address.port(), *udp, e.address, e.pid));
    entries.dedup();
    let services = services().unwrap_or_default();
    let mut processes = HashMap::new();
    let mut ports = Vec::with_capacity(entries.len());
    for (udp, Endpoint { address, pid }) in entries {
        let process = processes
            .entry(pid)
            .or_insert_with(|| process_info(pid, snapshot).unwrap_or_default());
        let service = services.get(&pid);
        let name = Path::new(&process.path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        ports.push(LocalPort {
            address,
            udp,
            pid,
            name: name.to_owned(),
            path: process.path.clone(),
            started: process.started,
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
    if started(*process) != owner.started || process_path(*process).as_ref() != Some(&owner.path) {
        return Err(TerminateError::Changed);
    }
    let current =
        endpoints(owner.udp, owner.address.is_ipv6()).map_err(|_| TerminateError::Failed)?;
    if !current
        .iter()
        .any(|e| e.pid == owner.pid && e.address == owner.address)
    {
        return Err(TerminateError::Changed);
    }
    if !noncritical(*process) {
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
    use std::net::{TcpListener, UdpSocket};
    use std::process::{Command, Stdio};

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
        let fixture = |address: &str, is_udp| {
            let addr = address.parse::<SocketAddr>().unwrap();
            ports
                .iter()
                .find(|p| p.pid == child.id() && p.address == addr && p.udp == is_udp)
                .unwrap()
        };
        let owner = fixture(tcp, false);
        assert!(owner.can_terminate());
        assert_eq!(fixture(udp, true).started, owner.started);
        let mut changed = owner.clone();
        changed.started = Some(1);
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        changed.started = owner.started;
        changed.address.set_port(0);
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Changed));
        changed.pid = std::process::id();
        assert_eq!(terminate_owner(&changed), Err(TerminateError::Denied));
        assert!(child.try_wait().unwrap().is_none());
        terminate_owner(owner).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1));
    }
}
