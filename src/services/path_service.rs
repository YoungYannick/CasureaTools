use super::locale::default_text;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub locales: PathBuf,
    pub logs: PathBuf,
    pub cache: PathBuf,
    pub work: PathBuf,
    pub file_share: PathBuf,
    pub file_share_logs: PathBuf,
}

impl Paths {
    pub fn discover() -> io::Result<Self> {
        let exe = dunce::canonicalize(env::current_exe()?)?;
        let root = exe
            .parent()
            .ok_or_else(|| io::Error::other(default_text("startup.no_directory")))?;
        Self::prepare(root).map_err(|error| {
            io::Error::new(
                error.kind(),
                default_text("startup.directory")
                    .replace("{error}", &error.to_string())
                    .replace("{path}", &root.display().to_string()),
            )
        })
    }

    pub(crate) fn prepare(root: &Path) -> io::Result<Self> {
        let root = dunce::canonicalize(root)?;
        let data = root.join("data");
        create_directory(&data)?;
        let work = data.join("work");
        create_directory(&work)?;
        // 在统一的数据目录内验证可写性，遇到只读介质时不切换到其他目录
        tempfile::NamedTempFile::new_in(&work)?.close()?;
        let file_share = data.join("file-share");
        let paths = Self {
            config: data.join("config.toml"),
            locales: data.join("locales"),
            logs: data.join("logs"),
            cache: data.join("cache"),
            work,
            file_share_logs: file_share.join("logs"),
            file_share,
            root,
            data,
        };
        // 逐层检查后再创建下级目录，避免通过已存在的目录联接创建外部文件
        for dir in [
            &paths.data,
            &paths.locales,
            &paths.logs,
            &paths.cache,
            &paths.work,
            &paths.file_share,
            &paths.file_share_logs,
        ] {
            match fs::create_dir(dir) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            ensure_directory(dir)?;
        }
        Ok(paths)
    }

    pub(crate) fn check_file(&self, path: &Path) -> io::Result<()> {
        // 写入前再次校验，覆盖程序运行期间目录被移动或替换的情况
        if !path.starts_with(&self.root) {
            return Err(invalid_path(path));
        }
        ensure_directory(path.parent().ok_or_else(|| invalid_path(path))?)?;
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() && dunce::canonicalize(path)? == path => Ok(()),
            Ok(_) => Err(invalid_path(path)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_limited(&self, path: &Path, maximum: u64) -> io::Result<Vec<u8>> {
        self.check_file(path)?;
        let file = fs::File::open(path)?;
        let too_large = || {
            io::Error::new(
                ErrorKind::InvalidData,
                default_text("startup.file_too_large"),
            )
        };
        if file.metadata()?.len() > maximum {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        file.take(maximum.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > maximum {
            return Err(too_large());
        }
        Ok(bytes)
    }
}

fn create_directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    ensure_directory(path)
}

fn ensure_directory(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_dir() || dunce::canonicalize(path)? != path {
        return Err(invalid_path(path));
    }
    Ok(())
}

fn invalid_path(path: &Path) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidInput,
        default_text("startup.invalid_path").replace("{path}", &path.display().to_string()),
    )
}

#[cfg(test)]
pub(crate) fn test_dir() -> tempfile::TempDir {
    // 测试程序所在目录可能很深，避免挤占 Windows 长文件名用例的路径长度
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[cfg(test)]
pub(crate) fn fixture() -> (tempfile::TempDir, Paths) {
    let dir = test_dir();
    let paths = Paths::prepare(dir.path()).unwrap();
    (dir, paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_cannot_escape_its_root() {
        let (_dir, paths) = fixture();
        assert_eq!(paths.config, paths.data.join("config.toml"));
        assert!(paths.check_file(&paths.root.join("../escaped")).is_err());
        assert!(paths.check_file(&paths.root.join("data")).is_err());
        assert!(
            paths
                .check_file(&paths.root.parent().unwrap().join("outside"))
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn linked_data_folder_cannot_create_directories_elsewhere() {
        let (_dir, paths) = fixture();
        let sub = paths.root.join("sub");
        fs::create_dir(&sub).unwrap();
        std::os::unix::fs::symlink(&paths.work, sub.join("data")).unwrap();
        assert!(Paths::prepare(&sub).is_err());
        assert!(!paths.work.join("locales").exists());
    }
}
