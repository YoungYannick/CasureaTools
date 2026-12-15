#![cfg(all(feature = "desktop", windows))]

#[test]
fn self_check_completes_on_windows_main_thread_stack() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_CasureaTools"))
        .arg("--self-check")
        .output()
        .expect("启动自检进程失败");

    assert!(
        output.status.success(),
        "启动自检退出码为 {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
