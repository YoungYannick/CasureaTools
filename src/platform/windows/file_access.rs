use crate::platform::file_access::DirectoryEntry;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) fn is_reparse(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

pub(crate) fn open_without_reparse(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // 直接打开重解析点本身并允许目录句柄，避免沿链接进入目标路径
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000 | 0x0200_0000)
        .open(path)
}

pub(crate) fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, os::windows::io::AsRawHandle};
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
            VOLUME_NAME_DOS,
        },
    };
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: 句柄属于当前打开的文件，缓冲区在整个调用期间均可写
    let length = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle() as _),
            &mut buffer,
            GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
        )
    } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    let mut text = OsString::from_wide(&buffer[..length])
        .to_string_lossy()
        .into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        text = format!(r"\\{rest}");
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_owned();
    }
    Ok(PathBuf::from(text))
}

fn filetime_to_system_time(ticks: i64) -> Option<SystemTime> {
    let ticks = u64::try_from(ticks).ok()?;
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let intervals = ticks.abs_diff(UNIX_EPOCH_TICKS);
    let duration = Duration::new(
        intervals / 10_000_000,
        ((intervals % 10_000_000) * 100) as u32,
    );
    if ticks >= UNIX_EPOCH_TICKS {
        UNIX_EPOCH.checked_add(duration)
    } else {
        UNIX_EPOCH.checked_sub(duration)
    }
}

pub(crate) fn list_directory(file: &File) -> Result<Vec<DirectoryEntry>, ()> {
    use std::{os::windows::io::AsRawHandle, ptr};
    use windows::{
        Win32::{
            Foundation::{ERROR_NO_MORE_FILES, HANDLE},
            Storage::FileSystem::{FILE_ID_BOTH_DIR_INFO, GetFileInformationByHandleEx},
        },
        core::HRESULT,
    };
    let handle = HANDLE(file.as_raw_handle() as _);
    let mut storage = vec![0u64; 16 * 1024 / size_of::<u64>()];
    let mut entries = Vec::new();
    loop {
        // SAFETY: 句柄属于当前打开的目录，u64 缓冲区对齐且字节长度与容量一致
        let result = unsafe {
            GetFileInformationByHandleEx(
                handle,
                windows::Win32::Storage::FileSystem::FileIdBothDirectoryInfo,
                storage.as_mut_ptr().cast(),
                (storage.len() * size_of::<u64>()) as u32,
            )
        };
        if let Err(error) = result {
            if error.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                break;
            }
            return Err(());
        }
        let bytes = storage.len() * size_of::<u64>();
        let mut offset = 0usize;
        loop {
            if offset + size_of::<FILE_ID_BOTH_DIR_INFO>() > bytes {
                return Err(());
            }
            // SAFETY: 已检查边界，结构体在 u64 缓冲区中满足对齐要求
            let info: FILE_ID_BOTH_DIR_INFO =
                unsafe { ptr::read_unaligned(storage.as_ptr().cast::<u8>().add(offset).cast()) };
            let name_bytes = info.FileNameLength as usize;
            if name_bytes > 32_768 || !name_bytes.is_multiple_of(2) {
                return Err(());
            }
            let name_offset = offset + std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            if name_offset + name_bytes > bytes {
                return Err(());
            }
            // SAFETY: UTF-16 文件名完全位于已返回缓冲区，长度为偶数且起始地址满足对齐
            let name = unsafe {
                std::slice::from_raw_parts(
                    storage.as_ptr().cast::<u8>().add(name_offset).cast::<u16>(),
                    name_bytes / 2,
                )
            };
            if name != [b'.' as u16] && name != [b'.' as u16, b'.' as u16] {
                let name = String::from_utf16(name).map_err(|_| ())?;
                let directory = info.FileAttributes & 0x10 != 0;
                let reparse = info.FileAttributes & 0x400 != 0;
                if !reparse {
                    entries.push(DirectoryEntry {
                        name,
                        directory,
                        size: u64::try_from(info.EndOfFile).unwrap_or(0),
                        modified: filetime_to_system_time(info.LastWriteTime),
                    });
                }
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset = offset
                .checked_add(info.NextEntryOffset as usize)
                .ok_or(())?;
        }
    }
    Ok(entries)
}

pub(crate) fn restrict_private_file(path: &Path) -> io::Result<()> {
    fn apply(path: &Path) -> windows::core::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::{
            Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
            Security::{
                Authorization::{
                    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                    SDDL_REVISION_1,
                },
                DACL_SECURITY_INFORMATION, GetTokenInformation,
                PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SetFileSecurityW,
                TOKEN_QUERY, TOKEN_USER, TokenUser,
            },
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        use windows::core::{PCWSTR, PWSTR};
        struct Allocation(HLOCAL);
        impl Drop for Allocation {
            fn drop(&mut self) {
                // SAFETY: self.0 来自 LocalFree 负责释放的 Win32 分配，且 Allocation 只析构一次
                unsafe {
                    let _ = LocalFree(Some(self.0));
                }
            }
        }
        // SAFETY: 句柄、缓冲区和描述符都来自对应 Win32 查询，长度与对齐满足接口要求，取得的资源分别由 CloseHandle 和 Allocation 释放
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let mut length = 0;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut length);
            // 使用 usize 缓冲区保证 TOKEN_USER 的指针对齐
            let mut buffer = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
            let read = GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                length,
                &mut length,
            );
            let _ = CloseHandle(token);
            read?;
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            let mut sid = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut sid)?;
            let _sid = Allocation(HLOCAL(sid.0.cast()));
            let sddl: Vec<u16> = format!("D:P(A;;FA;;;{})", sid.to_string()?)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let _descriptor = Allocation(HLOCAL(descriptor.0));
            let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            SetFileSecurityW(
                PCWSTR(path.as_ptr()),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                descriptor,
            )
            .ok()
        }
    }
    apply(path).map_err(io::Error::other)
}
