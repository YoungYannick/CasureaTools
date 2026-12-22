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
        restrict(&file).map_err(|_| failed())?;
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

#[cfg(unix)]
fn restrict(file: &tempfile::NamedTempFile) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o600))
}

#[cfg(windows)]
fn restrict(file: &tempfile::NamedTempFile) -> windows::core::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                SDDL_REVISION_1,
            },
            DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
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
        let path: Vec<u16> = file
            .path()
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        SetFileSecurityW(
            PCWSTR(path.as_ptr()),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor,
        )
        .ok()
    }
}

#[cfg(not(any(unix, windows)))]
fn restrict(_: &tempfile::NamedTempFile) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "private key permissions",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_is_explicit_preserves_existing_files_and_can_retry() {
        let root = std::env::current_exe().unwrap();
        let dir = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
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
        let root = std::env::current_exe().unwrap();
        let dir = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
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
