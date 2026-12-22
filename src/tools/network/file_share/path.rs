use crate::services::config::SharedPathKind;
use std::{
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tempfile::{Builder, NamedTempFile};

pub const DIRECTORY_PAGE_SIZE: usize = 200;
const UPLOAD_TEMP_PREFIX: &str = ".casurea-upload-";

#[derive(Debug)]
pub enum Opened {
    File(SecureFile),
    Directory(Vec<DirectoryEntry>),
}

#[derive(Debug)]
pub struct SecureFile {
    pub file: tokio::fs::File,
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone)]
pub struct DirectoryEntry {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub struct UploadTarget {
    directory: PathBuf,
    original: String,
    temp: NamedTempFile,
    pub file: tokio::fs::File,
}

impl UploadTarget {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn finish(self, now_millis: u64) -> io::Result<String> {
        let Self {
            directory,
            original,
            mut temp,
            file,
        } = self;
        drop(file);
        let mut timestamp = now_millis;
        let mut use_original = true;
        loop {
            let name = if use_original {
                original.clone()
            } else {
                timestamped_name(&original, timestamp)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file name"))?
            };
            let destination = directory.join(&name);
            match temp.persist_noclobber(&destination) {
                Ok(_) => return Ok(name),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    if use_original {
                        use_original = false;
                    } else {
                        timestamp = timestamp
                            .checked_add(1)
                            .ok_or_else(|| io::Error::other("timestamp"))?;
                    }
                    temp = error.file;
                }
                Err(error) => return Err(error.error),
            }
        }
    }
}

pub fn begin_upload(root: &Path, relative: &[String], name: &str) -> io::Result<UploadTarget> {
    if !validate_component(name) || name.starts_with(UPLOAD_TEMP_PREFIX) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "file name"));
    }
    let candidate = relative
        .iter()
        .try_fold(root.to_path_buf(), |path, component| {
            validate_component(component).then(|| path.join(component))
        });
    let candidate = candidate.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path"))?;
    let directory_handle = open_verified(root, &candidate)
        .map_err(|()| io::Error::new(io::ErrorKind::NotFound, "directory"))?;
    if !directory_handle.metadata()?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "directory"));
    }
    let directory = final_path(&directory_handle)?;
    let temp = Builder::new()
        .prefix(UPLOAD_TEMP_PREFIX)
        .suffix(".tmp")
        .tempfile_in(&directory)?;
    let writer = temp.as_file().try_clone()?;
    Ok(UploadTarget {
        directory,
        original: name.to_owned(),
        temp,
        file: tokio::fs::File::from_std(writer),
    })
}

fn timestamped_name(name: &str, timestamp: u64) -> Option<String> {
    let path = Path::new(name);
    let stem = path.file_stem()?.to_str()?;
    let extension = path.extension().and_then(|value| value.to_str());
    let candidate = match extension {
        Some(extension) => format!("{stem}-{timestamp}.{extension}"),
        None => format!("{stem}-{timestamp}"),
    };
    validate_component(&candidate).then_some(candidate)
}

pub fn resolve(root: &Path, kind: SharedPathKind, components: &[String]) -> Result<Opened, ()> {
    if kind == SharedPathKind::File && !components.is_empty() {
        return Err(());
    }
    let candidate = components
        .iter()
        .try_fold(root.to_path_buf(), |path, component| {
            validate_component(component).then(|| path.join(component))
        })
        .ok_or(())?;
    let file = open_verified(root, &candidate)?;
    let metadata = file.metadata().map_err(|_| ())?;
    if metadata.is_dir() {
        if kind == SharedPathKind::File {
            return Err(());
        }
        return Ok(Opened::Directory(list_directory(&file)?));
    }
    if !metadata.is_file() {
        return Err(());
    }
    Ok(Opened::File(SecureFile {
        len: metadata.len(),
        modified: metadata.modified().ok(),
        file: tokio::fs::File::from_std(file),
    }))
}

pub fn recheck(root: &Path, kind: SharedPathKind) -> bool {
    open_verified(root, root).is_ok_and(|file| {
        file.metadata().is_ok_and(|metadata| {
            if kind == SharedPathKind::Directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            }
        })
    })
}

pub fn canonical_selection(path: &Path) -> io::Result<PathBuf> {
    let canonical = dunce::canonicalize(path)?;
    let metadata = std::fs::symlink_metadata(&canonical)?;
    if metadata.file_type().is_symlink() || is_reparse(&metadata) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "reparse point"));
    }
    Ok(canonical)
}

pub(crate) fn open_verified(root: &Path, candidate: &Path) -> Result<File, ()> {
    let root_metadata = std::fs::symlink_metadata(root).map_err(|_| ())?;
    if root_metadata.file_type().is_symlink() || is_reparse(&root_metadata) {
        return Err(());
    }
    if candidate != root {
        let relative = candidate.strip_prefix(root).map_err(|_| ())?;
        let mut current = root.to_path_buf();
        for component in relative.components() {
            current.push(component);
            let metadata = std::fs::symlink_metadata(&current).map_err(|_| ())?;
            if metadata.file_type().is_symlink() || is_reparse(&metadata) {
                return Err(());
            }
        }
    }
    let canonical = dunce::canonicalize(candidate).map_err(|_| ())?;
    if !same_path(candidate, &canonical) || canonical.strip_prefix(root).is_err() {
        return Err(());
    }
    let file = open_without_reparse(candidate).map_err(|_| ())?;
    let metadata = file.metadata().map_err(|_| ())?;
    if is_reparse(&metadata) || (!metadata.is_file() && !metadata.is_dir()) {
        return Err(());
    }
    let final_path = final_path(&file).map_err(|_| ())?;
    if !same_path(&final_path, &canonical) {
        return Err(());
    }
    Ok(file)
}

pub(crate) fn validate_component(component: &str) -> bool {
    if component.is_empty()
        || component == "."
        || component == ".."
        || component.len() > 255
        || component
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\' | ':'))
        || component.ends_with(['.', ' '])
    {
        return false;
    }
    #[cfg(windows)]
    {
        let stem = component
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches([' ', '.']);
        let upper = stem.to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (upper.len() == 4
                && (upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.as_bytes()[3].is_ascii_digit()
                && upper.as_bytes()[3] != b'0');
        if reserved
            || component
                .chars()
                .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return false;
        }
    }
    true
}

fn same_path(left: &Path, right: &Path) -> bool {
    if cfg!(windows) {
        left.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
    } else {
        left == right
    }
}

#[cfg(windows)]
fn is_reparse(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(windows)]
fn open_without_reparse(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // 直接打开重解析点本身并允许目录句柄，避免沿链接进入目标路径
    OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000 | 0x0200_0000)
        .open(path)
}

#[cfg(not(windows))]
fn open_without_reparse(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

#[cfg(windows)]
fn final_path(file: &File) -> io::Result<PathBuf> {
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

#[cfg(not(windows))]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    let _ = file.as_raw_fd();
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(windows)]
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

#[cfg(windows)]
fn list_directory(file: &File) -> Result<Vec<DirectoryEntry>, ()> {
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
                if !reparse && validate_component(&name) && !name.starts_with(UPLOAD_TEMP_PREFIX) {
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

#[cfg(not(windows))]
fn list_directory(file: &File) -> Result<Vec<DirectoryEntry>, ()> {
    use std::{os::fd::AsRawFd, os::unix::ffi::OsStrExt};
    let path = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| ())?;
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path).map_err(|_| ())? {
        let entry = entry.map_err(|_| ())?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(metadata) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if metadata.file_type().is_symlink()
            || !validate_component(&name)
            || name.starts_with(UPLOAD_TEMP_PREFIX)
        {
            continue;
        }
        entries.push(DirectoryEntry {
            directory: metadata.is_dir(),
            size: metadata.len(),
            name,
            modified: metadata.modified().ok(),
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn rejects_separator_device_and_windows_alias_components() {
        for name in ["", ".", "..", "a/b", r"a\b", "a:b", "name.", "name "] {
            assert!(!validate_component(name), "{name:?}");
        }
        #[cfg(windows)]
        for name in ["CON", "nul.txt", "COM1", "LPT9.log"] {
            assert!(!validate_component(name), "{name:?}");
        }
        assert!(validate_component("项目 资料.txt"));
    }

    #[test]
    fn single_file_shares_do_not_resolve_children() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("one.txt");
        std::fs::write(&path, b"one").unwrap();
        let root = canonical_selection(&path).unwrap();
        assert!(matches!(
            resolve(&root, SharedPathKind::File, &[]),
            Ok(Opened::File(_))
        ));
        assert!(resolve(&root, SharedPathKind::File, &["one.txt".to_owned()]).is_err());
    }

    #[test]
    fn directory_listing_keeps_every_entry_beyond_the_first_page() {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..205 {
            std::fs::write(directory.path().join(format!("{index:03}.txt")), b"x").unwrap();
        }
        let root = canonical_selection(directory.path()).unwrap();
        let Ok(Opened::Directory(entries)) = resolve(&root, SharedPathKind::Directory, &[]) else {
            panic!("目录应返回完整列表");
        };
        assert_eq!(entries.len(), 205);
        assert!(entries.iter().all(|entry| entry.modified.is_some()));
    }

    #[tokio::test]
    async fn uploads_commit_atomically_and_allocate_millisecond_names() {
        let directory = tempfile::tempdir().unwrap();
        let root = canonical_selection(directory.path()).unwrap();
        std::fs::write(root.join("报告.txt"), b"original").unwrap();

        let mut target = begin_upload(&root, &[], "报告.txt").unwrap();
        assert!(
            resolve(&root, SharedPathKind::Directory, &[])
                .ok()
                .is_some_and(|opened| match opened {
                    Opened::Directory(entries) => {
                        entries
                            .iter()
                            .all(|entry| !entry.name.starts_with(UPLOAD_TEMP_PREFIX))
                    }
                    Opened::File(_) => false,
                })
        );
        target.file.write_all(b"replacement").await.unwrap();
        target.file.flush().await.unwrap();
        target.file.sync_data().await.unwrap();
        assert_eq!(
            target.finish(1_797_928_671_220).unwrap(),
            "报告-1797928671220.txt"
        );
        assert_eq!(std::fs::read(root.join("报告.txt")).unwrap(), b"original");
        assert_eq!(
            std::fs::read(root.join("报告-1797928671220.txt")).unwrap(),
            b"replacement"
        );

        std::fs::write(root.join("notes.txt"), b"occupied").unwrap();
        std::fs::write(root.join("notes-100.txt"), b"occupied").unwrap();
        let mut target = begin_upload(&root, &[], "notes.txt").unwrap();
        target.file.write_all(b"next").await.unwrap();
        target.file.flush().await.unwrap();
        target.file.sync_data().await.unwrap();
        assert_eq!(target.finish(100).unwrap(), "notes-101.txt");
        assert_eq!(
            std::fs::read(root.join("notes-100.txt")).unwrap(),
            b"occupied"
        );
    }
}
