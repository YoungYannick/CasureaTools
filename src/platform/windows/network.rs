use crate::platform::network::{LocalAddress, is_temporary_ipv6};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub(crate) fn local_unicast_addresses() -> Vec<LocalAddress> {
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
