//! 发布前检查 PE 结构与导入表，拒绝不匹配的架构、子系统、版本和 CRT 配置

use std::{collections::BTreeSet, io};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const MACHINE_X64: u16 = 0x8664;
pub const MACHINE_ARM64: u16 = 0xAA64;

fn invalid(message: impl Into<String>) -> Box<dyn std::error::Error> {
    io::Error::new(io::ErrorKind::InvalidData, message.into()).into()
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[derive(Clone, Copy)]
struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_offset: u32,
    raw_size: u32,
}

struct Image<'a> {
    bytes: &'a [u8],
    sections: Vec<Section>,
    headers_size: u32,
    directories: Vec<(u32, u32)>,
}

impl Image<'_> {
    fn offset(&self, rva: u32, size: usize) -> Option<usize> {
        if rva < self.headers_size {
            let at = rva as usize;
            return self.bytes.get(at..at.checked_add(size)?).map(|_| at);
        }
        let section = self.sections.iter().find(|section| {
            rva >= section.virtual_address
                && rva - section.virtual_address < section.virtual_size.max(section.raw_size)
        })?;
        let delta = rva.checked_sub(section.virtual_address)?;
        if delta.checked_add(size.try_into().ok()?)? > section.raw_size {
            return None;
        }
        let at = usize::try_from(section.raw_offset.checked_add(delta)?).ok()?;
        self.bytes.get(at..at.checked_add(size)?).map(|_| at)
    }

    fn c_string(&self, rva: u32) -> Option<String> {
        let at = self.offset(rva, 1)?;
        let limit = if rva < self.headers_size {
            usize::try_from(self.headers_size)
                .ok()?
                .min(self.bytes.len())
        } else {
            let section = self.sections.iter().find(|section| {
                rva >= section.virtual_address
                    && rva - section.virtual_address < section.virtual_size.max(section.raw_size)
            })?;
            usize::try_from(section.raw_offset.checked_add(section.raw_size)?)
                .ok()?
                .min(self.bytes.len())
        };
        let tail = self.bytes.get(at..limit)?;
        let len = tail.iter().position(|&byte| byte == 0)?;
        std::str::from_utf8(&tail[..len]).ok().map(str::to_owned)
    }

    fn imports(&self, index: usize) -> Result<Vec<String>> {
        let Some(&(rva, size)) = self.directories.get(index) else {
            return Ok(Vec::new());
        };
        if rva == 0 && size == 0 {
            return Ok(Vec::new());
        }
        if rva == 0 || size < 20 {
            return Err(invalid("PE 导入目录无效"));
        }
        let delay = index == 13;
        let entry_size = if delay { 32 } else { 20 };
        let mut result = BTreeSet::new();
        let mut consumed = 0u32;
        loop {
            if consumed
                .checked_add(entry_size)
                .is_none_or(|end| end > size)
            {
                return Err(invalid("PE 导入描述符未终止"));
            }
            let at = self
                .offset(
                    rva.checked_add(consumed)
                        .ok_or_else(|| invalid("PE RVA 溢出"))?,
                    entry_size as usize,
                )
                .ok_or_else(|| invalid("PE 导入描述符越界"))?;
            let name_offset = if delay { 4 } else { 12 };
            let fields = (0..entry_size as usize)
                .step_by(4)
                .map(|offset| {
                    u32_at(self.bytes, at + offset).ok_or_else(|| invalid("PE 导入描述符损坏"))
                })
                .collect::<Result<Vec<_>>>()?;
            if fields.iter().all(|&field| field == 0) {
                return Ok(result.into_iter().collect());
            }
            if delay && fields[0] & 1 == 0 {
                return Err(invalid("PE 延迟导入使用不支持的 VA 地址"));
            }
            let name_rva =
                u32_at(self.bytes, at + name_offset).ok_or_else(|| invalid("PE 导入描述符损坏"))?;
            let name = self
                .c_string(name_rva)
                .ok_or_else(|| invalid("PE 导入 DLL 名称无效"))?;
            if name.is_empty() || !name.is_ascii() || name.contains(['/', '\\']) {
                return Err(invalid("PE 导入 DLL 名称无效"));
            }
            result.insert(name);
            consumed += entry_size;
        }
    }

    fn version_blobs(&self) -> Result<Vec<&[u8]>> {
        let Some(&(root, size)) = self.directories.get(2) else {
            return Err(invalid("PE 缺少版本资源"));
        };
        if root == 0 || size < 16 {
            return Err(invalid("PE 缺少版本资源"));
        }
        let mut blobs = Vec::new();
        self.resource_children(0, size, 0, true, &mut blobs)?;
        if blobs.is_empty() {
            return Err(invalid("PE 缺少版本资源"));
        }
        Ok(blobs)
    }

    fn resource_children<'a>(
        &'a self,
        directory: u32,
        resource_size: u32,
        depth: u8,
        version_type: bool,
        out: &mut Vec<&'a [u8]>,
    ) -> Result<()> {
        if depth >= 3 || directory >= resource_size || resource_size - directory < 16 {
            return Err(invalid("PE 版本资源目录越界"));
        }
        let base_rva = self.directories[2].0;
        let at = self
            .offset(
                base_rva
                    .checked_add(directory)
                    .ok_or_else(|| invalid("PE RVA 溢出"))?,
                16,
            )
            .ok_or_else(|| invalid("PE 版本资源目录越界"))?;
        let named = u16_at(self.bytes, at + 12).ok_or_else(|| invalid("PE 版本资源损坏"))?;
        let ids = u16_at(self.bytes, at + 14).ok_or_else(|| invalid("PE 版本资源损坏"))?;
        let count = u32::from(named) + u32::from(ids);
        let entries_size = count
            .checked_mul(8)
            .ok_or_else(|| invalid("PE 版本资源目录过大"))?;
        if directory
            .checked_add(16 + entries_size)
            .is_none_or(|end| end > resource_size)
        {
            return Err(invalid("PE 版本资源目录越界"));
        }
        let entries_at = at + 16;
        for index in 0..count as usize {
            let entry = entries_at + index * 8;
            let id = u32_at(self.bytes, entry).ok_or_else(|| invalid("PE 版本资源损坏"))?;
            let child = u32_at(self.bytes, entry + 4).ok_or_else(|| invalid("PE 版本资源损坏"))?;
            if depth == 0 && (id & 0x8000_0000 != 0 || id != 16) {
                continue;
            }
            if child & 0x8000_0000 != 0 {
                // 使用目录相对偏移，而不是父目录 RVA
                let directory_relative = child & 0x7fff_ffff;
                self.resource_children(directory_relative, resource_size, depth + 1, true, out)?;
            } else {
                if !version_type || child.checked_add(16).is_none_or(|end| end > resource_size) {
                    return Err(invalid("PE 版本资源数据项越界"));
                }
                let data = self
                    .offset(
                        base_rva
                            .checked_add(child)
                            .ok_or_else(|| invalid("PE RVA 溢出"))?,
                        16,
                    )
                    .ok_or_else(|| invalid("PE 版本资源数据项越界"))?;
                let blob_rva =
                    u32_at(self.bytes, data).ok_or_else(|| invalid("PE 版本资源损坏"))?;
                let blob_size = u32_at(self.bytes, data + 4)
                    .ok_or_else(|| invalid("PE 版本资源损坏"))?
                    as usize;
                let blob_at = self
                    .offset(blob_rva, blob_size)
                    .ok_or_else(|| invalid("PE 版本资源越界"))?;
                out.push(&self.bytes[blob_at..blob_at + blob_size]);
            }
        }
        Ok(())
    }
}

fn read_image(bytes: &[u8]) -> Result<(Image<'_>, u16, u16)> {
    let pe = u32_at(bytes, 0x3c).ok_or_else(|| invalid("PE DOS 头无效"))? as usize;
    if bytes.get(..2) != Some(b"MZ") || bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err(invalid("不是有效的 PE 文件"));
    }
    let machine = u16_at(bytes, pe + 4).ok_or_else(|| invalid("PE 文件头损坏"))?;
    let section_count = u16_at(bytes, pe + 6).ok_or_else(|| invalid("PE 文件头损坏"))? as usize;
    let optional_size = u16_at(bytes, pe + 20).ok_or_else(|| invalid("PE 文件头损坏"))? as usize;
    let optional = pe.checked_add(24).ok_or_else(|| invalid("PE 偏移溢出"))?;
    if u16_at(bytes, optional) != Some(0x20b) || optional_size < 112 {
        return Err(invalid("只支持 PE32+ 程序"));
    }
    let subsystem = u16_at(bytes, optional + 68).ok_or_else(|| invalid("PE 可选头损坏"))?;
    let directory_count =
        u32_at(bytes, optional + 108).ok_or_else(|| invalid("PE 可选头损坏"))? as usize;
    let directory_count = directory_count.min(optional_size.saturating_sub(112) / 8);
    let mut directories = Vec::with_capacity(directory_count);
    for index in 0..directory_count {
        directories.push((
            u32_at(bytes, optional + 112 + index * 8).ok_or_else(|| invalid("PE 数据目录损坏"))?,
            u32_at(bytes, optional + 116 + index * 8).ok_or_else(|| invalid("PE 数据目录损坏"))?,
        ));
    }
    let section_table = optional
        .checked_add(optional_size)
        .ok_or_else(|| invalid("PE 偏移溢出"))?;
    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let section = section_table
            .checked_add(index * 40)
            .ok_or_else(|| invalid("PE 偏移溢出"))?;
        sections.push(Section {
            virtual_size: u32_at(bytes, section + 8).ok_or_else(|| invalid("PE 节表损坏"))?,
            virtual_address: u32_at(bytes, section + 12).ok_or_else(|| invalid("PE 节表损坏"))?,
            raw_size: u32_at(bytes, section + 16).ok_or_else(|| invalid("PE 节表损坏"))?,
            raw_offset: u32_at(bytes, section + 20).ok_or_else(|| invalid("PE 节表损坏"))?,
        });
    }
    Ok((
        Image {
            bytes,
            sections,
            headers_size: u32_at(bytes, optional + 60).ok_or_else(|| invalid("PE 可选头损坏"))?,
            directories,
        },
        machine,
        subsystem,
    ))
}

fn runtime_dll(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "ucrtbase.dll"
        || name == "msvcrt.dll"
        || name.starts_with("vcruntime")
        || name.starts_with("msvcp")
        || name.starts_with("api-ms-win-crt-")
}

/// 检查 PE 架构/GUI、版本资源和 CRT 形式，返回导入表中的 DLL 名称
pub fn inspect(
    exe: &[u8],
    version: &str,
    is_static: bool,
    expected_machine: u16,
) -> Result<Vec<String>> {
    let (image, machine, subsystem) = read_image(exe)?;
    if machine != expected_machine {
        return Err(invalid(format!(
            "程序 PE machine 与预期架构不符（期望 0x{expected_machine:04X}，实际 0x{machine:04X}），请确认构建目标与 --arch 一致"
        )));
    }
    if subsystem != 2 {
        return Err(invalid("程序必须使用 Windows GUI 子系统"));
    }
    let mut imports = image.imports(1)?;
    imports.extend(image.imports(13)?);
    imports.sort_by_key(|name| name.to_ascii_lowercase());
    imports.dedup_by(|a, b| a.eq_ignore_ascii_case(b));

    let has_runtime = imports.iter().any(|name| runtime_dll(name));
    if is_static && has_runtime {
        return Err(invalid("静态 CRT 程序仍导入动态运行库"));
    }
    if !is_static && !has_runtime {
        return Err(invalid("动态 CRT 程序未导入运行库"));
    }

    let expected = version.encode_utf16().collect::<Vec<_>>();
    if expected.is_empty()
        || !image.version_blobs()?.iter().any(|blob| {
            blob.as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect::<Vec<_>>()
                .windows(expected.len())
                .any(|window| window == expected)
        })
    {
        return Err(invalid("PE 版本资源与构建版本不符"));
    }
    Ok(imports)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put16(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put32(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn sample(machine: u16, subsystem: u16, dll: &str) -> Vec<u8> {
        let mut bytes = vec![0; 0x600];
        bytes[..2].copy_from_slice(b"MZ");
        put32(&mut bytes, 0x3c, 0x80);
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        put16(&mut bytes, 0x84, machine);
        put16(&mut bytes, 0x86, 1);
        put16(&mut bytes, 0x94, 240);
        let optional = 0x98;
        put16(&mut bytes, optional, 0x20b);
        put16(&mut bytes, optional + 68, subsystem);
        put32(&mut bytes, optional + 108, 16);
        put32(&mut bytes, optional + 120, 0x1000);
        put32(&mut bytes, optional + 124, 40);
        put32(&mut bytes, optional + 128, 0x1100);
        put32(&mut bytes, optional + 132, 0x100);
        put32(&mut bytes, optional + 60, 0x200);
        let section = optional + 240;
        put32(&mut bytes, section + 8, 0x400);
        put32(&mut bytes, section + 12, 0x1000);
        put32(&mut bytes, section + 16, 0x400);
        put32(&mut bytes, section + 20, 0x200);

        // 一条 DLL 导入及其后的全零终止描述符
        put32(&mut bytes, 0x200, 0x1060);
        put32(&mut bytes, 0x20c, 0x1040);
        put32(&mut bytes, 0x210, 0x1060);
        bytes[0x240..0x240 + dll.len()].copy_from_slice(dll.as_bytes());

        // RT_VERSION -> 名称 -> 语言 -> 数据项
        put16(&mut bytes, 0x30e, 1);
        put32(&mut bytes, 0x310, 16);
        put32(&mut bytes, 0x314, 0x8000_0018);
        put16(&mut bytes, 0x326, 1);
        put32(&mut bytes, 0x328, 1033);
        put32(&mut bytes, 0x32c, 0x8000_0030);
        put16(&mut bytes, 0x33e, 1);
        put32(&mut bytes, 0x340, 1);
        put32(&mut bytes, 0x344, 0x48);
        put32(&mut bytes, 0x348, 0x1180);
        put32(&mut bytes, 0x34c, 128);
        for (index, unit) in "0.0.1-dev".encode_utf16().enumerate() {
            put16(&mut bytes, 0x380 + index * 2, unit);
        }
        bytes
    }

    #[test]
    fn validates_x64_and_arm64_gui_version_and_static_or_dynamic_crt() {
        for (machine, label) in [(MACHINE_X64, "x64"), (MACHINE_ARM64, "ARM64")] {
            assert_eq!(
                inspect(
                    &sample(machine, 2, "KERNEL32.dll"),
                    "0.0.1-dev",
                    true,
                    machine
                )
                .unwrap(),
                ["KERNEL32.dll"]
            );
            assert_eq!(
                inspect(
                    &sample(machine, 2, "VCRUNTIME140.dll"),
                    "0.0.1-dev",
                    false,
                    machine
                )
                .unwrap(),
                ["VCRUNTIME140.dll"]
            );
            assert!(
                inspect(
                    &sample(machine, 3, "KERNEL32.dll"),
                    "0.0.1-dev",
                    true,
                    machine
                )
                .is_err(),
                "{label} 非 GUI 子系统应拒绝"
            );
            assert!(
                inspect(&sample(machine, 2, "KERNEL32.dll"), "0.0.2", true, machine).is_err(),
                "{label} 版本不符应拒绝"
            );
            assert!(
                inspect(
                    &sample(machine, 2, "VCRUNTIME140.dll"),
                    "0.0.1-dev",
                    true,
                    machine
                )
                .is_err(),
                "{label} 静态包导入动态运行库应拒绝"
            );
            assert!(
                inspect(
                    &sample(machine, 2, "KERNEL32.dll"),
                    "0.0.1-dev",
                    false,
                    machine
                )
                .is_err(),
                "{label} 动态包缺少运行库应拒绝"
            );
        }
    }

    #[test]
    fn rejects_x64_and_arm64_machine_mismatch() {
        assert!(
            inspect(
                &sample(MACHINE_X64, 2, "KERNEL32.dll"),
                "0.0.1-dev",
                true,
                MACHINE_ARM64
            )
            .is_err()
        );
        assert!(
            inspect(
                &sample(MACHINE_ARM64, 2, "KERNEL32.dll"),
                "0.0.1-dev",
                true,
                MACHINE_X64
            )
            .is_err()
        );
    }
}
