use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct DirectoryEntry {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[cfg(not(windows))]
pub(crate) fn is_reparse(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(not(windows))]
pub(crate) fn open_without_reparse(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).open(path)
}

#[cfg(not(windows))]
pub(crate) fn final_path(file: &std::fs::File) -> std::io::Result<std::path::PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(not(windows))]
pub(crate) fn list_directory(file: &std::fs::File) -> Result<Vec<DirectoryEntry>, ()> {
    use std::os::fd::AsRawFd;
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
        if metadata.file_type().is_symlink() {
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

#[cfg(unix)]
pub(crate) fn restrict_private_file(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn restrict_private_file(_path: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "private key permissions",
    ))
}
