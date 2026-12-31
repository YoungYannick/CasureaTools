use crate::platform::{
    final_path, is_reparse, list_directory as platform_list_directory, open_without_reparse,
};
use crate::services::config::SharedPathKind;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};

pub(crate) use crate::platform::DirectoryEntry;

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

fn list_directory(file: &File) -> Result<Vec<DirectoryEntry>, ()> {
    let entries = platform_list_directory(file)?;
    Ok(entries
        .into_iter()
        .filter(|entry| {
            validate_component(&entry.name) && !entry.name.starts_with(UPLOAD_TEMP_PREFIX)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::test_dir;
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
        let directory = test_dir();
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
        let directory = test_dir();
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
        let directory = test_dir();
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
