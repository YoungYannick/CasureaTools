use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

use crate::platform::system_info::{HardwareSnapshot, MemoryModule, clean};

pub(super) fn populate(info: &mut HardwareSnapshot) {
    // 先读取所需长度，再交给系统同样大小的可写缓冲区
    // SAFETY: 空缓冲区请求只查询所需字节数，不读写调用方内存
    let len = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    if !(8..=16 * 1024 * 1024).contains(&len) {
        return;
    }
    let mut bytes = vec![0; len as usize];
    // SAFETY: bytes 长度来自前一次调用且可写，容量参数与实际切片长度一致
    if unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut bytes)) } == len {
        parse(&bytes[8..], info);
    }
}

fn word(data: &[u8], offset: usize) -> u16 {
    data.get(offset..offset + 2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .unwrap_or_default()
}

/// SMBIOS 结构含固定长度字段和以连续两个零字节结束的字符串表
fn parse(mut bytes: &[u8], info: &mut HardwareSnapshot) {
    while let [kind, len, ..] = bytes {
        if *kind == 127 || *len < 4 || *len as usize > bytes.len() {
            break;
        }
        let (data, rest) = bytes.split_at(*len as usize);
        let Some(end) = rest.windows(2).position(|w| w == [0, 0]) else {
            break;
        };
        let string = |offset: usize| {
            let index = data.get(offset).copied().unwrap_or(0);
            index
                .checked_sub(1)
                .and_then(|i| rest[..end].split(|byte| *byte == 0).nth(i as usize))
                .map(|text| clean(&String::from_utf8_lossy(text)))
                .unwrap_or_default()
        };
        match *kind {
            1 => info.model = super::product(&string(4), &string(5)),
            2 if info.board.is_empty() || data.get(13) == Some(&10) => {
                info.board = super::product(&string(4), &string(5));
            }
            17 if word(data, 12) != 0 => info.modules.push(module(data)),
            _ => {}
        }
        bytes = &rest[end + 2..];
    }
}

fn module(data: &[u8]) -> MemoryModule {
    let extended =
        |offset: usize| u32::from(word(data, offset)) | (u32::from(word(data, offset + 2)) << 16);
    let capacity = match word(data, 12) {
        0xffff => 0,
        0x7fff => u64::from(extended(28) & 0x7fff_ffff) << 20,
        size if size & 0x8000 != 0 => u64::from(size & 0x7fff) << 10,
        size => u64::from(size) << 20,
    };
    let generation = generation(data.get(18).copied().unwrap_or_default());
    // 只展示已配置速率，不把内存条的额定速率当作实际运行速率
    let rate = match word(data, 32) {
        0xffff => extended(88) & 0x7fff_ffff,
        value => u32::from(value),
    };
    MemoryModule {
        capacity,
        generation,
        rate,
    }
}

// 按 SMBIOS 3.10 表 77 维护，未知类型保留原始编码，便于后续新增类型直接补充
const MEMORY_TYPES: &[(u8, &str)] = &[
    (0x03, "DRAM"),
    (0x04, "EDRAM"),
    (0x05, "VRAM"),
    (0x06, "SRAM"),
    (0x07, "RAM"),
    (0x08, "ROM"),
    (0x09, "FLASH"),
    (0x0a, "EEPROM"),
    (0x0b, "FEPROM"),
    (0x0c, "EPROM"),
    (0x0d, "CDRAM"),
    (0x0e, "3DRAM"),
    (0x0f, "SDRAM"),
    (0x10, "SGRAM"),
    (0x11, "RDRAM"),
    (0x12, "DDR"),
    (0x13, "DDR2"),
    (0x14, "DDR2 FB-DIMM"),
    (0x18, "DDR3"),
    (0x19, "FBD2"),
    (0x1a, "DDR4"),
    (0x1b, "LPDDR"),
    (0x1c, "LPDDR2"),
    (0x1d, "LPDDR3"),
    (0x1e, "LPDDR4"),
    (0x1f, "NVDIMM"),
    (0x20, "HBM"),
    (0x21, "HBM2"),
    (0x22, "DDR5"),
    (0x23, "LPDDR5"),
    (0x24, "HBM3"),
    (0x25, "MRDIMM"),
    (0x26, "LPDDR6"),
];

pub(super) fn generation(kind: u8) -> String {
    match kind {
        0..=0x02 => String::new(),
        _ => MEMORY_TYPES
            .iter()
            .find(|(code, _)| *code == kind)
            .map(|(_, name)| (*name).to_owned())
            .unwrap_or_else(|| format!("0x{kind:02X}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_large_modules_empty_slots_and_truncated_tables() {
        let mut data = vec![0; 34];
        data[..2].copy_from_slice(&[17, 34]);
        let mut table = data.clone();
        table.extend([0, 0]);
        data[12..14].copy_from_slice(&0x7fffu16.to_le_bytes());
        data[18] = 34;
        data[28..32].copy_from_slice(&65536u32.to_le_bytes());
        data[32..34].copy_from_slice(&5600u16.to_le_bytes());
        table.extend(data);
        table.extend([0, 0, 17, 92, 0, 0]);
        let mut info = HardwareSnapshot::default();
        parse(&table, &mut info);
        assert_eq!(info.modules.len(), 1);
        assert_eq!(info.modules[0].capacity, 64 << 30);
        assert_eq!(info.modules[0].rate, 5600);
        assert_eq!(info.modules[0].generation, "DDR5");
    }

    #[test]
    fn maps_known_memory_types_and_keeps_unknown_codes() {
        assert_eq!(generation(0x22), "DDR5");
        assert_eq!(generation(0x25), "MRDIMM");
        assert_eq!(generation(0x26), "LPDDR6");
        assert_eq!(generation(0x02), "");
        assert_eq!(generation(0x27), "0x27");
    }
}
