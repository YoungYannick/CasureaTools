use super::{Devices, device_name, physical_disk};
use crate::platform::system_info::Disk;
use std::fs::OpenOptions;
use std::mem::offset_of;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::core::PCWSTR;

pub(in crate::platform::windows) fn disks() -> Vec<Disk> {
    // 设备接口和设备节点配对查询，重名或热插拔不依赖设备排序
    // SAFETY: GUID 在调用期间有效，未传入父窗口且只枚举当前磁盘设备接口
    let Ok(list) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_DISK),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return Vec::new();
    };
    let list = Devices(list);
    let mut disks = Vec::new();
    for index in 0.. {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: list 是有效设备信息集，interface 已设置结构大小且索引逐项递增
        if unsafe {
            SetupDiEnumDeviceInterfaces(
                list.0,
                None,
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut interface,
            )
        }
        .is_err()
        {
            break;
        }
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // 以 u32 确保结构对齐，首字段为大小，之后是以零结尾的 UTF-16 路径
        let mut buffer = [0u32; 1024];
        buffer[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let detail = buffer
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: u64 数组满足结构对齐，首字段已写入大小，输出缓冲区长度按字节传入
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                list.0,
                &interface,
                Some(detail),
                size_of_val(&buffer) as u32,
                None,
                Some(&mut device),
            )
        }
        .is_err()
        {
            continue;
        }
        let Some(name) = device_name(list.0, &device).filter(|name| physical_disk(name)) else {
            continue;
        };
        let units = buffer[1..]
            .iter()
            .flat_map(|&n| [n as u16, (n >> 16) as u16])
            .take_while(|&ch| ch != 0)
            .collect::<Vec<_>>();
        let mut disk = Disk {
            name,
            ..Default::default()
        };
        if let Ok(path) = String::from_utf16(&units) {
            query_properties(&path, &mut disk);
        }
        disks.push(disk);
    }
    disks
}

fn query_properties(path: &str, disk: &mut Disk) {
    // 访问掩码为零，不申请读取或写入磁盘数据的权限
    let Ok(file) = OpenOptions::new().access_mode(0).share_mode(3).open(path) else {
        return;
    };
    let handle = HANDLE(file.as_raw_handle());
    let mut bytes = 0;
    let mut geometry = DISK_GEOMETRY_EX::default();
    // 句柄由 file 管理，查询为同步调用，输出不超过结构大小
    // SAFETY: handle 由仍存活的 file 持有，geometry 可写且传入长度与结构大小一致
    if unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            0,
            Some((&raw mut geometry).cast()),
            size_of_val(&geometry) as u32,
            Some(&mut bytes),
            None,
        )
    }
    .is_ok()
        && bytes as usize >= offset_of!(DISK_GEOMETRY_EX, Data)
    {
        disk.capacity = geometry.DiskSize.try_into().unwrap_or_default();
    }
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut result = [0u8; size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()];
    let flag = offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty);
    // 只有驱动返回完整寻道标记才判断介质类型
    // SAFETY: query 与 result 在调用期间有效，输入和输出长度均与各自结构匹配
    if unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of_val(&query) as u32,
            Some(result.as_mut_ptr().cast()),
            result.len() as u32,
            Some(&mut bytes),
            None,
        )
    }
    .is_ok()
        && bytes as usize > flag
    {
        disk.media = match result[flag] {
            0 => "SSD",
            1 => "HDD",
            _ => "",
        };
    }
}
