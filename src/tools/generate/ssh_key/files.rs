use crate::tools::Issue;
use std::{io::Write, path::Path};

// 先限制临时文件访问权再写入秘密，提交时拒绝覆盖已存在的目标
pub(super) fn save(
    path: &Path,
    contents: &[u8],
    private: bool,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<(), Issue> {
    check()?;
    let failed = || Issue::new("ssh.export");
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(failed)?).map_err(|_| failed())?;
    if private {
        crate::platform::restrict_private_file(file.path()).map_err(|_| failed())?;
    }
    file.write_all(contents)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| failed())?;
    check()?;
    file.persist_noclobber(path).map_err(|error| {
        Issue::new(if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            "ssh.exists"
        } else {
            "ssh.export"
        })
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::test_dir;

    #[test]
    fn export_is_explicit_preserves_existing_files_and_can_retry() {
        let dir = test_dir();
        let public = dir.path().join("id_test.pub");
        save(&public, b"public\n", false, || Ok(())).unwrap();
        assert!(save(&public, b"other", false, || Ok(())).is_err());
        assert_eq!(std::fs::read(&public).unwrap(), b"public\n");
        let private = dir.path().join("missing/id_test");
        assert!(save(&private, b"private", true, || Ok(())).is_err());
        std::fs::create_dir(private.parent().unwrap()).unwrap();
        save(&private, b"private", true, || Ok(())).unwrap();
        assert_eq!(std::fs::read(&private).unwrap(), b"private");
        let cancelled = dir.path().join("cancelled");
        assert!(
            save(&cancelled, b"private", true, || Err(Issue::new(
                "tool.cancelled"
            )))
            .is_err()
        );
        assert!(!cancelled.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(private).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn cancellation_after_writing_removes_the_uncommitted_private_file() {
        let dir = test_dir();
        let destination = dir.path().join("id_cancelled");
        let checks = std::cell::Cell::new(0);
        let result = save(&destination, b"private", true, || {
            checks.set(checks.get() + 1);
            if checks.get() == 1 {
                Ok(())
            } else {
                Err(Issue::new("tool.cancelled"))
            }
        });
        assert!(result.is_err());
        assert_eq!(checks.get(), 2, "取消应发生在写完临时文件后、提交目标之前");
        assert!(!destination.exists());
        assert!(
            std::fs::read_dir(dir.path()).unwrap().next().is_none(),
            "取消后不能留下含私钥正文的临时文件"
        );
    }
}
