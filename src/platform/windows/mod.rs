mod devices;
mod firmware;
mod graphics;
pub(super) mod ports;
pub(crate) mod window;
pub(super) mod window_info;

use crate::platform::system_info::{Disk, HardwareSnapshot, MemoryModule, Processor, clean};
use wmi::{IWbemClassWrapper, Variant, WMIConnection};

pub(super) fn populate(info: &mut HardwareSnapshot) {
    firmware::populate(info);
    devices::populate(info);
    graphics::populate(info);
    if let Ok(storage) = WMIConnection::with_namespace_path(r"ROOT\Microsoft\Windows\Storage") {
        info.disks = query(
            &storage,
            "SELECT FriendlyName, Size, MediaType, BusType FROM MSFT_PhysicalDisk",
        )
        .filter(|disk| !matches!(number(disk, "BusType"), 14..=16))
        .map(|disk| Disk {
            name: text(&disk, "FriendlyName"),
            media: match number(&disk, "MediaType") {
                3 => "HDD",
                4 => "SSD",
                _ => "",
            },
            capacity: number(&disk, "Size"),
        })
        .collect();
    }
    if info.disks.is_empty() {
        info.disks = devices::disks();
    }
    if let Ok(cim) = WMIConnection::new() {
        supplement(info, &cim);
    }
    devices::fill_missing(info);
}

fn supplement(info: &mut HardwareSnapshot, cim: &WMIConnection) {
    if info.model.is_empty()
        && let Some(pc) = query(cim, "SELECT Manufacturer, Model FROM Win32_ComputerSystem").next()
    {
        info.model = product(&text(&pc, "Manufacturer"), &text(&pc, "Model"));
    }
    if info.board.is_empty()
        && let Some(board) = query(cim, "SELECT Manufacturer, Product FROM Win32_BaseBoard").next()
    {
        info.board = product(&text(&board, "Manufacturer"), &text(&board, "Product"));
    }
    if let Some(os) = query(cim, "SELECT Caption FROM Win32_OperatingSystem").next() {
        let caption = text(&os, "Caption");
        if !caption.is_empty() {
            info.os = caption.trim_start_matches("Microsoft ").to_string();
        }
    }
    let mut cpus: Vec<_> = query(
        cim,
        "SELECT Name, NumberOfCores, NumberOfLogicalProcessors FROM Win32_Processor",
    )
    .map(|p| Processor {
        name: text(&p, "Name"),
        cores: number(&p, "NumberOfCores") as usize,
        threads: number(&p, "NumberOfLogicalProcessors") as usize,
        ..Default::default()
    })
    .collect();
    if !cpus.is_empty() {
        if cpus.len() == 1
            && let Some(fallback) = info.cpus.first()
        {
            if cpus[0].cores == 0 {
                cpus[0].cores = fallback.cores;
            }
            if cpus[0].threads == 0 {
                cpus[0].threads = fallback.threads;
            }
            if cpus[0].name.is_empty() {
                cpus[0].name.clone_from(&fallback.name);
            }
            cpus[0].base_mhz = fallback.base_mhz;
        }
        info.cpus = cpus;
    }
    if info.modules.is_empty() {
        info.modules = query(
            cim,
            "SELECT Capacity, SMBIOSMemoryType, ConfiguredClockSpeed FROM Win32_PhysicalMemory",
        )
        .map(|ram| MemoryModule {
            capacity: number(&ram, "Capacity"),
            generation: firmware::generation(number(&ram, "SMBIOSMemoryType") as u8),
            rate: number(&ram, "ConfiguredClockSpeed") as u32,
        })
        .collect();
    }
    if info.disks.is_empty() {
        info.disks = query(cim, "SELECT Model, Size FROM Win32_DiskDrive")
            .map(|disk| Disk {
                name: text(&disk, "Model"),
                capacity: number(&disk, "Size"),
                ..Default::default()
            })
            .filter(|disk| physical_disk(&disk.name))
            .collect();
    }
}

fn physical_disk(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    ![
        "virtual disk",
        "virtual hd",
        "virtual hard disk",
        "vbox harddisk",
        "vmware virtual",
    ]
    .iter()
    .any(|fragment| model.contains(fragment))
}

// 逐项取值，避免一个设备缺少属性导致整批结果被丢弃
fn query(cim: &WMIConnection, statement: &str) -> impl Iterator<Item = IWbemClassWrapper> {
    cim.exec_query(statement)
        .into_iter()
        .flatten()
        .map_while(Result::ok)
}

fn text(row: &IWbemClassWrapper, key: &str) -> String {
    match row.get_property(key) {
        Ok(Variant::String(s)) => clean(&s),
        _ => String::new(),
    }
}

fn number(row: &IWbemClassWrapper, key: &str) -> u64 {
    match row.get_property(key) {
        Ok(Variant::UI1(n)) => u64::from(n),
        Ok(Variant::UI2(n)) => u64::from(n),
        Ok(Variant::UI4(n)) => u64::from(n),
        Ok(Variant::UI8(n)) => n,
        Ok(Variant::String(n)) => n.parse().unwrap_or_default(),
        _ => 0,
    }
}

fn product(maker: &str, model: &str) -> String {
    if model.is_empty()
        || maker.is_empty()
        || model.to_lowercase().starts_with(&maker.to_lowercase())
    {
        return model.to_owned();
    }
    format!("{maker} {model}")
}

fn wide(data: &[u16]) -> String {
    let end = data.iter().position(|&v| v == 0).unwrap_or(data.len());
    clean(&String::from_utf16_lossy(&data[..end]))
}
