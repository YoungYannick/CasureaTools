use super::{number, query, text, wide};
use crate::platform::system_info::{Display, Graphics, HardwareSnapshot};
use std::collections::HashMap;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
use windows::core::{HSTRING, w};
use wmi::WMIConnection;

pub(super) fn populate(info: &mut HardwareSnapshot) {
    // DXGI 提供指针宽度的显存容量，避免截断超过 4 GB 的显存
    // SAFETY: 调用没有外部指针参数，成功后返回由引用计数管理的 DXGI 工厂
    if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
        for i in 0.. {
            // SAFETY: factory 是有效 DXGI 接口，首次枚举失败即结束循环
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
                break;
            };
            // SAFETY: adapter 是有效 DXGI 接口，只把描述写入返回值结构
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            info.graphics.push(Graphics {
                name: wide(&desc.Description),
                dedicated: desc.DedicatedVideoMemory as u64,
                shared: desc.DedicatedVideoMemory == 0 && desc.SharedSystemMemory > 0,
            });
        }
    }
    let sizes = monitor_sizes();
    info.displays = active_displays(&sizes);
}

fn monitor_sizes() -> HashMap<String, f64> {
    let Ok(wmi) = WMIConnection::with_namespace_path(r"ROOT\WMI") else {
        return HashMap::new();
    };
    query(&wmi, "SELECT InstanceName, MaxHorizontalImageSize, MaxVerticalImageSize FROM WmiMonitorBasicDisplayParams WHERE Active = TRUE")
        .filter_map(|monitor| {
            let width = number(&monitor, "MaxHorizontalImageSize");
            let height = number(&monitor, "MaxVerticalImageSize");
            let key = monitor_key(&text(&monitor, "InstanceName"))?;
            (width > 0 && height > 0).then(|| (key, (width as f64).hypot(height as f64) / 2.54))
        }).collect()
}

/// 同型号多屏按完整设备实例匹配，禁止只用显示器型号配对
fn monitor_key(path: &str) -> Option<String> {
    let normalized = path
        .trim_start_matches(r"\\?\")
        .replace('#', "\\")
        .to_ascii_uppercase();
    let mut parts = normalized.split('\\');
    if parts.next()? != "DISPLAY" {
        return None;
    }
    let model = parts.next()?;
    let instance = parts.next()?;
    let instance = match instance.rsplit_once('_') {
        Some((value, n)) if n.parse::<u32>().is_ok() => value,
        _ => instance,
    };
    (!model.is_empty() && !instance.is_empty()).then(|| format!("{model}\\{instance}"))
}

#[derive(Default)]
struct EdidInfo {
    name: String,
    panel: String,
    inches: Option<f64>,
}

// 仅查询活动显示设备的 EDID，尺寸、名称与面板型号来自同一设备实例
fn monitor_info(key: &str) -> Option<EdidInfo> {
    let subkey = HSTRING::from(format!(
        r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{key}\Device Parameters"
    ));
    let mut bytes = [0u8; 4096];
    let mut length = bytes.len() as u32;
    // 传入的字节数与输出缓冲区大小相同，仅接收二进制值
    // SAFETY: bytes 可写且容量与字节长度一致，只接收 EDID 二进制值
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &subkey,
            w!("EDID"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut length),
        )
    }
    .ok()
    .ok()?;
    parse_edid(bytes.get(..length as usize)?)
}

fn parse_edid(bytes: &[u8]) -> Option<EdidInfo> {
    let data = bytes.get(..128)?;
    if !data.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0])
        || data.iter().copied().fold(0u8, u8::wrapping_add) != 0
    {
        return None;
    }
    let mut info = EdidInfo::default();
    for block in data[54..126].as_chunks::<18>().0 {
        if block.starts_with(&[0, 0, 0, 0xfc, 0]) {
            if let Some(text) = descriptor_text(block) {
                info.name = text;
            }
        } else if block.starts_with(&[0, 0, 0, 0xfe, 0]) {
            if let Some(text) = descriptor_text(block) {
                info.panel = text;
            }
        } else if info.inches.is_none() && !block.starts_with(&[0, 0]) {
            // 详细时序给出毫米级物理尺寸，宽高各占十二位
            let width = u16::from(block[12]) | u16::from(block[14] >> 4) << 8;
            let height = u16::from(block[13]) | u16::from(block[14] & 15) << 8;
            if width > 0 && height > 0 {
                info.inches = Some(f64::from(width).hypot(f64::from(height)) / 25.4);
            }
        }
    }
    // 基本块有一边为零时可能描述的是比例，不参与计算
    if info.inches.is_none() && data[21] > 0 && data[22] > 0 {
        info.inches = Some(f64::from(data[21]).hypot(f64::from(data[22])) / 2.54);
    }
    Some(info)
}

fn descriptor_text(block: &[u8]) -> Option<String> {
    let raw = block[5..].split(|b| matches!(b, 0 | 10 | 13)).next()?;
    if raw.is_empty() || !raw.iter().all(|b| matches!(b, 32..=126)) {
        return None;
    }
    Some(String::from_utf8_lossy(raw).trim().to_string())
}

fn with_panel(mut name: String, panel: &str) -> String {
    if !panel.is_empty()
        && !name
            .to_ascii_lowercase()
            .contains(&panel.to_ascii_lowercase())
    {
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(panel);
    }
    name
}

fn active_displays(sizes: &HashMap<String, f64>) -> Vec<Display> {
    // 热插拔可能在取长度后改变拓扑，缓冲区不足时重新取一次
    for _ in 0..2 {
        let mut paths_count = 0;
        let mut modes_count = 0;
        let flags = QDC_ONLY_ACTIVE_PATHS;
        // SAFETY: 两个计数指针都是有效可写引用，只查询活动路径所需容量
        if unsafe { GetDisplayConfigBufferSizes(flags, &mut paths_count, &mut modes_count) }
            != ERROR_SUCCESS
            || paths_count == 0
            || modes_count == 0
        {
            break;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); paths_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); modes_count as usize];
        // 两个输出数组的分配长度与传入系统的计数一致
        // SAFETY: 两个数组按系统返回的计数分配并可写，计数字段与容量一致
        let status = unsafe {
            QueryDisplayConfig(
                flags,
                &mut paths_count,
                paths.as_mut_ptr(),
                &mut modes_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if status != ERROR_SUCCESS {
            break;
        }
        modes.truncate(modes_count as usize);
        return paths
            .iter()
            .take(paths_count as usize)
            .map(|path| {
                let target = &path.targetInfo;
                let mut device = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                        size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                        adapterId: target.adapterId,
                        id: target.id,
                    },
                    ..Default::default()
                };
                // header 为请求结构首字段，大小和请求类型与整个结构一致
                let mut display = Display::default();
                // SAFETY: header 的类型、大小和适配器标识已按目标设备名称请求初始化
                if unsafe { DisplayConfigGetDeviceInfo(&mut device.header) } == 0 {
                    display.name = wide(&device.monitorFriendlyDeviceName);
                    if let Some(key) = monitor_key(&wide(&device.monitorDevicePath)) {
                        let info = monitor_info(&key).unwrap_or_default();
                        display.inches = info.inches.or_else(|| sizes.get(&key).copied());
                        if display.name.is_empty() {
                            display.name = if info.name.is_empty() {
                                key.split('\\').next().unwrap_or_default().into()
                            } else {
                                info.name
                            };
                        }
                        display.name = with_panel(display.name, &info.panel);
                    }
                }
                // 未启用虚拟模式标志，此联合体以 modeInfoIdx 表示当前源模式
                let source = &path.sourceInfo;
                // SAFETY: 路径由 QueryDisplayConfig 返回且未启用虚拟模式，联合体使用 modeInfoIdx 分支
                let index = unsafe { source.Anonymous.modeInfoIdx } as usize;
                if let Some(mode) = modes.get(index)
                    && mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                    && mode.id == source.id
                    && mode.adapterId == source.adapterId
                {
                    // SAFETY: 已核对模式类型、编号与适配器标识，联合体使用 sourceMode 分支
                    let mode = unsafe { mode.Anonymous.sourceMode };
                    display.mode = format!("{} × {}", mode.width, mode.height);
                    let rate = target.refreshRate;
                    if rate.Numerator > 0 && rate.Denominator > 0 {
                        let hz = format!(
                            "{:.2}",
                            f64::from(rate.Numerator) / f64::from(rate.Denominator)
                        );
                        display.mode.push_str(&format!(
                            "   {} Hz",
                            hz.trim_end_matches('0').trim_end_matches('.')
                        ));
                    }
                }
                display
            })
            .collect();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_model_on_two_ports_does_not_share_dimensions() {
        let path = monitor_key(r"\\?\DISPLAY#DEL0123#4&1&0&UID123#{000}");
        assert_eq!(path, monitor_key(r"DISPLAY\del0123\4&1&0&UID123_0"));
        assert_ne!(path, monitor_key(r"DISPLAY\del0123\4&1&0&UID456_0"));
    }

    #[test]
    fn reads_checked_edid_and_prefers_millimetres() {
        let mut data = [0u8; 128];
        data[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        data[21..23].copy_from_slice(&[60, 34]);
        data[54] = 1;
        data[66..69].copy_from_slice(&[86, 80, 0x21]);
        data[75] = 0xfc;
        data[77..82].copy_from_slice(b"Test\n");
        data[127] = 0u8.wrapping_sub(data.iter().copied().fold(0u8, u8::wrapping_add));
        let info = parse_edid(&data).unwrap();
        assert_eq!(info.name, "Test");
        assert_eq!(info.panel, "");
        assert_eq!(info.inches, Some(598f64.hypot(336.) / 25.4));
        assert!(parse_edid(&data[..127]).is_none());
        data[66] = 0;
        assert!(parse_edid(&data).is_none());
    }

    #[test]
    fn reads_panel_model_and_appends_it_once() {
        let mut data = [0u8; 128];
        data[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        data[21..23].copy_from_slice(&[60, 34]);
        data[54] = 1;
        data[66..69].copy_from_slice(&[86, 80, 0x21]);
        data[75] = 0xfe;
        data[77..90].copy_from_slice(b"TESTPANEL01 \n");
        data[127] = 0u8.wrapping_sub(data.iter().copied().fold(0u8, u8::wrapping_add));
        let info = parse_edid(&data).unwrap();
        assert_eq!(info.name, "");
        assert_eq!(info.panel, "TESTPANEL01");
        assert_eq!(
            with_panel("TESTMON1".into(), &info.panel),
            "TESTMON1 TESTPANEL01"
        );
        assert_eq!(with_panel("TESTPANEL01".into(), &info.panel), "TESTPANEL01");
        assert_eq!(with_panel("".into(), &info.panel), "TESTPANEL01");
    }
}
