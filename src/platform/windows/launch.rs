use crate::platform::launch::LaunchError;
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

// 固定目录目标通过系统外壳启动，文件关联与管理员提权提示交给 Windows 处理
pub(crate) fn launch_target(program: &str, args: &[&str]) -> Result<(), LaunchError> {
    if program.is_empty() {
        return Err(LaunchError::Missing);
    }
    let file = wide(program);
    let parameters = (!args.is_empty()).then(|| wide(&args.join(" ")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR::null(),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: parameters
            .as_ref()
            .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
        lpDirectory: PCWSTR::null(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: info 为已初始化结构，字符串缓冲区在调用期间保持有效
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(()),
        Err(error) => Err(classify(error.code().0 as u32 & 0xFFFF)),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn classify(code: u32) -> LaunchError {
    match code {
        // 找不到文件、路径或没有关联程序
        2 | 3 | 1155 => LaunchError::Missing,
        // 拒绝访问或用户取消管理员授权
        5 | 1223 => LaunchError::Denied,
        _ => LaunchError::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_errors_are_classified_for_missing_and_denied_targets() {
        for code in [2, 3, 1155] {
            assert_eq!(classify(code), LaunchError::Missing);
        }
        for code in [5, 1223] {
            assert_eq!(classify(code), LaunchError::Denied);
        }
        for code in [0, 1, 87] {
            assert_eq!(classify(code), LaunchError::Failed);
        }
    }

    #[test]
    fn empty_target_is_rejected_without_shell_launch() {
        assert_eq!(launch_target("", &[]), Err(LaunchError::Missing));
    }
}
