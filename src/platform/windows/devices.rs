use super::{physical_disk, wide};
use crate::platform::system_info::{Disk, Graphics, HardwareSnapshot};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::core::{GUID, PCWSTR};

mod storage;
pub(super) use storage::disks;

struct Devices(HDEVINFO);

impl Drop for Devices {
    fn drop(&mut self) {
        // 句柄只由枚举函数创建，遍历结束后释放一次
        // SAFETY: self.0 由 SetupDiGetClassDevsW 返回且只释放一次
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn enumerate(class: GUID, include: impl Fn(&str, &str) -> bool) -> Vec<String> {
    // 仅枚举当前存在的设备，不依赖网线是否已连接
    // SAFETY: GUID 在调用期间有效，未传入父窗口且只读取当前设备信息集
    let Ok(list) =
        (unsafe { SetupDiGetClassDevsW(Some(&class), PCWSTR::null(), None, DIGCF_PRESENT) })
    else {
        return Vec::new();
    };
    let list = Devices(list);
    let mut found = Vec::new();
    for index in 0.. {
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // 结构的长度和指针对应同一设备列表，返回失败表示枚举结束
        // SAFETY: list 是有效设备信息集，device 已设置结构大小且每轮重新初始化
        if unsafe { SetupDiEnumDeviceInfo(list.0, index, &mut device) }.is_err() {
            break;
        }
        let mut id = [0u16; 256];
        // SAFETY: list 与 device 有效，256 项 UTF-16 缓冲区足以容纳设备实例标识
        if unsafe { SetupDiGetDeviceInstanceIdW(list.0, &device, Some(&mut id), None) }.is_err() {
            continue;
        }
        let id = wide(&id).to_ascii_uppercase();
        if let Some(name) = device_name(list.0, &device)
            && include(&id, &name)
        {
            found.push(name);
        }
    }
    found
}

fn device_name(list: HDEVINFO, device: &SP_DEVINFO_DATA) -> Option<String> {
    for key in [SPDRP_FRIENDLYNAME, SPDRP_DEVICEDESC] {
        let mut bytes = [0u8; 2048];
        // 两种设备名属性均为以零结尾的 UTF-16 字符串，按字节读以免对齐错误
        // SAFETY: list 与 device 有效，bytes 可写且长度由切片确定，所查属性为字符串
        if unsafe {
            SetupDiGetDeviceRegistryPropertyW(list, device, key, None, Some(&mut bytes), None)
        }
        .is_err()
        {
            continue;
        }
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| u16::from_le_bytes(*s))
            .take_while(|&u| u != 0)
            .collect();
        let name = wide(&units);
        if name.is_empty() {
            continue;
        }
        return Some(name);
    }
    None
}

fn physical(id: &str, name: &str) -> bool {
    let bus = id.split_once('\\').map(|(bus, _)| bus).unwrap_or_default();
    if !matches!(
        bus,
        "PCI" | "USB" | "HDAUDIO" | "INTELAUDIO" | "SD" | "SDIO" | "ACPI" | "BTHENUM" | "BTHHFENUM"
    ) {
        return false;
    }
    let name = name.to_ascii_lowercase();
    ![
        "virtual",
        "loopback",
        "hyper-v",
        "vmware",
        "vpn",
        "wi-fi direct",
        "wan miniport",
        "虚拟",
        "回环",
    ]
    .iter()
    .any(|part| name.contains(part))
}

pub(super) fn populate(info: &mut HardwareSnapshot) {
    info.audio = enumerate(GUID_DEVCLASS_MEDIA, physical);
    info.network = enumerate(GUID_DEVCLASS_NET, physical);
    // 只有明确带有芯片组型号的桥接器才可作为识别依据
    let bridges = enumerate(GUID_DEVCLASS_SYSTEM, |id, name| {
        let name = name.to_ascii_lowercase();
        id.starts_with("PCI\\")
            && [
                "lpc controller",
                "espi controller",
                "lpc bridge",
                "lpc 控制器",
                "espi 控制器",
            ]
            .iter()
            .any(|part| name.contains(part))
    });
    info.chipset = bridges
        .iter()
        .find_map(|name| chipset(name))
        .unwrap_or_default();
    #[cfg(target_arch = "x86_64")]
    if let Some(cpu) = info.cpus.first_mut() {
        // 基础频率与睿频分开，缺少 CPUID 频率信息时仅从品牌字符串中提取标称值
        use std::arch::x86_64::__cpuid;
        if __cpuid(0).eax >= 0x16 {
            cpu.base_mhz = __cpuid(0x16).eax & 0xffff;
        }
        if cpu.base_mhz == 0
            && let Some((_, ghz)) = cpu.name.rsplit_once('@')
            && let Some(ghz) = ghz.trim().strip_suffix("GHz")
            && let Ok(value) = ghz.trim().parse::<f64>()
        {
            cpu.base_mhz = (value * 1000.0).round() as u32;
        }
    }
}

fn chipset(name: &str) -> Option<String> {
    let maker = if name.contains("Intel") {
        "Intel"
    } else if name.contains("AMD") {
        "AMD"
    } else {
        return None;
    };
    let code = name
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .find(|word| {
            matches!(
                word.as_bytes(),
                [
                    b'A' | b'B' | b'C' | b'H' | b'Q' | b'W' | b'X' | b'Z',
                    b'0'..=b'9',
                    b'0'..=b'9',
                    b'0'..=b'9'
                ]
            )
        })?;
    Some(format!("{maker} {code}"))
}

pub(super) fn fill_missing(info: &mut HardwareSnapshot) {
    if info.disks.is_empty() {
        info.disks = enumerate(GUID_DEVCLASS_DISKDRIVE, |_, name| physical_disk(name))
            .into_iter()
            .map(|name| Disk {
                name,
                ..Default::default()
            })
            .collect();
    }
    if info.graphics.is_empty() {
        info.graphics = enumerate(GUID_DEVCLASS_DISPLAY, physical)
            .into_iter()
            .map(|name| Graphics {
                name,
                ..Default::default()
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_physical_usb_adapters_and_display_audio() {
        assert!(physical(r"USB\VID_1234", "USB Ethernet"));
        assert!(physical(r"HDAUDIO\FUNC_01", "Display Audio"));
        assert!(!physical(r"ROOT\NET", "Ethernet"));
        assert!(!physical(r"PCI\VEN_1234", "Virtual Ethernet Adapter"));
        assert_eq!(
            chipset("Intel(R) W680 LPC Controller - 7A88").as_deref(),
            Some("Intel W680")
        );
        assert_eq!(chipset("Intel(R) LPC Controller - 7A88"), None);
    }
}
