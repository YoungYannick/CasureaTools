//! 对固定的 Windows 发布清单写入 ZIP32，不接受隐式遍历目录或 ZIP64 项目

use flate2::{Compression, write::DeflateEncoder};
use std::collections::HashSet;
use std::io::{self, ErrorKind, Write};
use std::path::Path;

fn invalid() -> io::Error {
    io::Error::new(
        ErrorKind::InvalidInput,
        "ZIP 条目名称冲突、无效或超出 ZIP32 限制",
    )
}

fn checked_size(n: usize) -> io::Result<u32> {
    u32::try_from(n)
        .ok()
        .filter(|n| *n < u32::MAX)
        .ok_or_else(invalid)
}

fn valid_segment(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(stem.as_str(), "CON" | "NUL" | "AUX" | "PRN")
        && !matches!(
            stem.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        )
}

/// 文件内容全部由调用方明确列出，目录项使用以斜线结尾的名称及空数据
pub fn write_zip(path: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
    if files.is_empty() || files.len() >= u16::MAX as usize {
        return Err(invalid());
    }
    let mut names = HashSet::new();
    for &(name, contents) in files {
        let base = name.strip_suffix('/').unwrap_or(name);
        if name.len() > u16::MAX as usize
            || !base.split('/').all(valid_segment)
            || (name.ends_with('/') && !contents.is_empty())
            || !names.insert(base.to_lowercase())
        {
            return Err(invalid());
        }
    }
    // 文件与目录不能互为同一路径的前缀，如 data 与 data/locales/
    let leaf_files: HashSet<_> = files
        .iter()
        .filter(|(name, _)| !name.ends_with('/'))
        .map(|(name, _)| name.to_lowercase())
        .collect();
    if names.iter().any(|name| {
        name.match_indices('/')
            .any(|(i, _)| leaf_files.contains(&name[..i]))
    }) {
        return Err(invalid());
    }

    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    let mut central = Vec::new();
    let mut offset = 0usize;
    for &(name, contents) in files {
        let size = checked_size(contents.len())?;
        let mut compressed = DeflateEncoder::new(Vec::new(), Compression::default());
        compressed.write_all(contents)?;
        let compressed = compressed.finish()?;
        let (method, data) = if compressed.len() < contents.len() {
            (8u16, compressed.as_slice())
        } else {
            (0u16, contents)
        };

        // 本地记录和中央目录共用字段，UTF-8 标记及固定日期 1980-01-01 保证可重复打包
        let mut header = Vec::with_capacity(26);
        for field in [20u16, 0x0800, method, 0, 0x0021] {
            header.extend(field.to_le_bytes());
        }
        header.extend(crc32fast::hash(contents).to_le_bytes());
        header.extend(checked_size(data.len())?.to_le_bytes());
        header.extend(size.to_le_bytes());
        header.extend((name.len() as u16).to_le_bytes());
        header.extend(0u16.to_le_bytes());
        temp.write_all(b"PK\x03\x04")?;
        temp.write_all(&header)?;
        temp.write_all(name.as_bytes())?;
        temp.write_all(data)?;

        central.extend(b"PK\x01\x02");
        central.extend(20u16.to_le_bytes());
        central.extend(&header);
        central.extend([0u8; 6]);
        let attributes = if name.ends_with('/') {
            0x10u32
        } else {
            0x20u32
        };
        central.extend(attributes.to_le_bytes());
        central.extend(checked_size(offset)?.to_le_bytes());
        central.extend(name.as_bytes());
        offset += 30 + name.len() + data.len();
        checked_size(offset + central.len())?;
    }
    temp.write_all(&central)?;
    temp.write_all(b"PK\x05\x06\0\0\0\0")?;
    let count = (files.len() as u16).to_le_bytes();
    temp.write_all(&count)?;
    temp.write_all(&count)?;
    temp.write_all(&checked_size(central.len())?.to_le_bytes())?;
    temp.write_all(&checked_size(offset)?.to_le_bytes())?;
    temp.write_all(&[0; 2])?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Read};

    #[test]
    fn deflated_executable_roundtrips_and_invalid_names_do_not_replace_it() {
        let dir = tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
        let zip = dir.path().join("portable.zip");
        let exe = b"CasureaTools".repeat(1024);
        write_zip(
            &zip,
            &[
                ("CasureaTools.exe", &exe),
                ("data/locales/", b""),
                ("说明.txt", b"hi"),
            ],
        )
        .unwrap();
        let bytes = fs::read(&zip).unwrap();
        let mut result = Vec::new();
        flate2::read::DeflateDecoder::new(&bytes[30 + "CasureaTools.exe".len()..])
            .read_to_end(&mut result)
            .unwrap();
        assert_eq!(result, exe);
        for bad in [
            "../app.exe",
            "/app.exe",
            "C:/app.exe",
            "data\\test",
            "con.txt",
            "foo//bar",
            "a. ",
        ] {
            assert!(write_zip(&zip, &[(bad, b"")]).is_err());
        }
        assert!(write_zip(&zip, &[("data", b""), ("DATA/locales/", b"")]).is_err());
        assert!(write_zip(&zip, &[("app.exe", b""), ("App.EXE", b"")]).is_err());
        assert_eq!(fs::read(zip).unwrap(), bytes);
    }
}
