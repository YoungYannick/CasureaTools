use super::core::Algorithm;
use crate::tools::Issue;
use flate2::{Compression, write::DeflateEncoder};
use std::io::Write;
use zeroize::Zeroizing;

fn size(value: usize) -> Result<u32, Issue> {
    u32::try_from(value).map_err(|_| Issue::new("ssh.export"))
}

// 仅打包本次生成的两个固定名称，含私钥的压缩数据与最终 ZIP 都在释放前清零
pub(super) fn encode(
    algorithm: Algorithm,
    public: &str,
    private: &str,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Zeroizing<Vec<u8>>, Issue> {
    check()?;
    let public = format!("{public}\n");
    let entries = [
        (
            format!("{}.pub", algorithm.filename()),
            public.as_bytes(),
            0o100644u32,
        ),
        (
            format!("{}.pem", algorithm.filename()),
            private.as_bytes(),
            0o100600u32,
        ),
    ];
    let mut bytes = Zeroizing::new(Vec::new());
    let mut central = Vec::new();
    for (name, contents, mode) in entries {
        check()?;
        let offset = size(bytes.len())?;
        let mut compressed = Zeroizing::new(Vec::new());
        let mut encoder = DeflateEncoder::new(&mut *compressed, Compression::default());
        encoder
            .write_all(contents)
            .map_err(|_| Issue::new("ssh.export"))?;
        encoder.finish().map_err(|_| Issue::new("ssh.export"))?;
        // 与便携包格式一致：UTF-8 名称、固定日期、本地记录及完整中央目录
        let mut header = Vec::with_capacity(26);
        for field in [20u16, 0x0800, 8, 0, 0x0021] {
            header.extend(field.to_le_bytes());
        }
        header.extend(crc32fast::hash(contents).to_le_bytes());
        header.extend(size(compressed.len())?.to_le_bytes());
        header.extend(size(contents.len())?.to_le_bytes());
        header.extend((name.len() as u16).to_le_bytes());
        header.extend(0u16.to_le_bytes());
        bytes.extend(b"PK\x03\x04");
        bytes.extend(&header);
        bytes.extend(name.as_bytes());
        bytes.extend(compressed.iter().copied());

        central.extend(b"PK\x01\x02");
        central.extend(0x0314u16.to_le_bytes());
        central.extend(header);
        central.extend([0u8; 6]);
        central.extend((mode << 16).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let offset = size(bytes.len())?;
    bytes.extend(&central);
    bytes.extend(b"PK\x05\x06\0\0\0\0");
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(size(central.len())?.to_le_bytes());
    bytes.extend(offset.to_le_bytes());
    bytes.extend([0u8; 2]);
    check()?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Read};

    fn u16_at(bytes: &[u8], offset: usize) -> usize {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn zip_contains_matching_public_and_pem_private_entries() {
        for algorithm in [Algorithm::Ed25519, Algorithm::Ecdsa384, Algorithm::Rsa4096] {
            let public = "ssh-test public 测试";
            let private =
                "-----BEGIN OPENSSH PRIVATE KEY-----\nprivate\n-----END OPENSSH PRIVATE KEY-----\n";
            let bytes = encode(algorithm, public, private, || Ok(())).unwrap();
            let end = bytes.len() - 22;
            assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
            assert_eq!(u16_at(&bytes, end + 8), 2);
            assert_eq!(u16_at(&bytes, end + 10), 2);
            let start = u32_at(&bytes, end + 16) as usize;
            assert_eq!(start + u32_at(&bytes, end + 12) as usize, end);
            let mut central = start;
            let mut local = 0;
            for (extension, expected, mode) in [
                ("pub", format!("{public}\n"), 0o100644),
                ("pem", private.to_owned(), 0o100600),
            ] {
                assert_eq!(&bytes[central..central + 4], b"PK\x01\x02");
                assert_eq!(u16_at(&bytes, central + 4), 0x0314);
                assert_eq!(u32_at(&bytes, central + 42) as usize, local);
                assert_eq!(u32_at(&bytes, central + 38) >> 16, mode);
                assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
                assert_eq!(
                    &bytes[central + 6..central + 32],
                    &bytes[local + 4..local + 30]
                );
                assert_eq!(u16_at(&bytes, local + 6), 0x0800);
                assert_eq!(u16_at(&bytes, local + 8), 8);
                let name_len = u16_at(&bytes, local + 26);
                let name = format!("{}.{}", algorithm.filename(), extension);
                assert_eq!(&bytes[local + 30..local + 30 + name_len], name.as_bytes());
                assert_eq!(
                    &bytes[central + 46..central + 46 + name_len],
                    name.as_bytes()
                );
                let data = local + 30 + name_len;
                let compressed = u32_at(&bytes, local + 18) as usize;
                let mut actual = String::new();
                flate2::read::DeflateDecoder::new(&bytes[data..data + compressed])
                    .read_to_string(&mut actual)
                    .unwrap();
                assert_eq!(actual, expected);
                assert_eq!(u32_at(&bytes, local + 22) as usize, expected.len());
                assert_eq!(
                    u32_at(&bytes, local + 14),
                    crc32fast::hash(expected.as_bytes())
                );
                central += 46 + name_len;
                local = data + compressed;
            }
            assert_eq!(central, end);
            assert_eq!(local, start);
        }
    }

    #[test]
    fn cancellation_during_packaging_never_returns_a_partial_archive() {
        for stop in 1..=4 {
            let calls = Cell::new(0);
            let result = encode(Algorithm::Ed25519, "public", "private", || {
                calls.set(calls.get() + 1);
                if calls.get() == stop {
                    Err(Issue::new("tool.cancelled"))
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.err().unwrap().key, "tool.cancelled");
            assert_eq!(calls.get(), stop);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_zip_reader_extracts_both_keys() {
        let dir = tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
        let path = dir.path().join("keys.zip");
        let bytes = encode(
            Algorithm::Ed25519,
            "ssh-test public",
            "private\n",
            || Ok(()),
        )
        .unwrap();
        super::super::files::save(&path, &bytes, true, || Ok(())).unwrap();
        assert_eq!(
            super::super::files::save(&path, b"replacement", true, || Ok(()))
                .unwrap_err()
                .key,
            "ssh.exists"
        );
        let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$acl = [System.IO.File]::GetAccessControl($env:CASUREA_SSH_ARCHIVE_TEST)
if (-not $acl.AreAccessRulesProtected) { throw 'inherited archive permissions' }
$owner = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
foreach ($rule in $acl.Access) {
    if ($rule.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value -ne $owner) {
        throw 'archive permission granted to another identity'
    }
}
$zip = [System.IO.Compression.ZipFile]::OpenRead($env:CASUREA_SSH_ARCHIVE_TEST)
try {
    if ($zip.Entries.Count -ne 2) { throw 'entry count' }
    foreach ($name in @('id_ed25519.pub', 'id_ed25519.pem')) {
        $entry = $zip.GetEntry($name)
        if ($null -eq $entry) { throw 'missing entry' }
        $reader = [System.IO.StreamReader]::new($entry.Open())
        try { $value = $reader.ReadToEnd() } finally { $reader.Dispose() }
        $expected = if ($name.EndsWith('.pub')) { "ssh-test public`n" } else { "private`n" }
        if ($value -cne $expected) { throw 'entry contents' }
    }
} finally { $zip.Dispose() }
"#;
        let result = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("CASUREA_SSH_ARCHIVE_TEST", &path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
