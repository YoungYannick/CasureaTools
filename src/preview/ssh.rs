use super::helpers::*;
use crate::services::config::{SshAlgorithm, ToolPreferences, Window};
use crate::{AppWindow, SshKey, ThemeMode, Tools};
use slint::ComponentHandle;
use slint::platform::Key;
use std::{cell::RefCell, rc::Rc};
use zeroize::Zeroize;

fn public_key_padding(app: &AppWindow) {
    let ssh = app.global::<SshKey>();
    let size = app.window().size();
    for (width, height) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        ssh.set_has_result(true);
        ssh.set_public_key(Default::default());
        let capture = || {
            app.window().request_redraw();
            app.window().take_snapshot().unwrap()
        };
        let blank = capture();
        ssh.set_public_key(format!("ssh-ed25519 {} preview", "A".repeat(128)).into());
        let filled = capture();
        let page_width = width as f32 - 268.;
        let left = (252. + (page_width * 0.32).clamp(274., 302.) + 24.) as usize;
        let right = width as usize - 30;
        let same_rows = |rows: std::ops::Range<usize>| {
            rows.into_iter().all(|y| {
                let start = (y * width as usize + left) * 4;
                let end = (y * width as usize + right) * 4;
                blank.as_bytes()[start..end] == filled.as_bytes()[start..end]
            })
        };
        assert!(
            same_rows(92..104),
            "公钥正文不能侵入标题下方的 12px 留白：{width}×{height}"
        );
        assert!(!same_rows(104..144), "公钥正文应显示在内容区内");
    }
    ssh.set_public_key(Default::default());
    ssh.set_has_result(false);
    app.window().set_size(size);
}

fn generate(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let ssh = app.global::<SshKey>();
    let width = app
        .window()
        .size()
        .to_logical(app.window().scale_factor())
        .width;
    click(app, width - 64., 24.);
    assert!(ssh.get_busy(), "密钥生成必须通过后台任务执行");
    settle(jobs);
    assert!(ssh.get_error().is_empty(), "{}", ssh.get_error());
    assert!(ssh.get_has_result() && !ssh.get_stale());
    assert!(!ssh.get_private_shown() && ssh.get_private_key().is_empty());
}

pub(super) fn check(app: &AppWindow, jobs: &crate::tools::Jobs) {
    let entry = app.get_page();
    let size = app.window().size();
    let theme = app.get_theme();
    let pure_black = app.get_pure_black();
    let collapsed = app.get_collapsed();
    language(app, 0);
    app.set_collapsed(false);
    app.window().set_size(slint::LogicalSize::new(
        Window::DEFAULT_WIDTH as f32,
        Window::DEFAULT_HEIGHT as f32,
    ));
    go(app, "ssh_key");
    let ssh = app.global::<SshKey>();
    assert_eq!(ssh.get_algorithm(), 0, "首次默认算法为 Ed25519");
    assert!(!ssh.get_private_shown() && !ssh.get_passphrase_shown());
    assert!(ssh.get_passphrase().is_empty() && ssh.get_confirmation().is_empty());
    assert!(!ssh.get_has_result() && ssh.get_private_key().is_empty());
    public_key_padding(app);
    snapshot(app, "ssh-key-empty");

    click(app, 390., 218.);
    key(app, "preview 中文 @ CasureaTools");
    assert_eq!(ssh.get_comment(), "preview 中文 @ CasureaTools");
    settle(jobs);
    assert!(
        !ssh.get_busy() && !ssh.get_has_result(),
        "编辑参数不能自动生成密钥"
    );
    ssh.set_passphrase("preview passphrase 中文".into());
    ssh.set_confirmation("different".into());
    ssh.invoke_generate();
    assert!(!ssh.get_error().is_empty() && !ssh.get_busy());
    assert!(!ssh.get_has_result(), "口令确认错误必须阻止生成");
    snapshot(app, "ssh-key-passphrase-mismatch");
    ssh.set_confirmation(ssh.get_passphrase());
    generate(app, jobs);
    let original = ssh.get_public_key();
    assert!(original.starts_with("ssh-ed25519 "));
    assert!(original.ends_with("preview 中文 @ CasureaTools"));

    // 主动显示才把私钥交给视图，隐藏后立即移除视图中的正文
    click(app, Window::DEFAULT_WIDTH as f32 - 180., 244.);
    assert!(ssh.get_private_shown());
    let private = ssh_key::PrivateKey::from_openssh(ssh.get_private_key().as_str()).unwrap();
    assert!(private.is_encrypted());
    let decrypted = private.decrypt(ssh.get_passphrase().as_bytes()).unwrap();
    assert_eq!(
        decrypted.public_key().key_data(),
        ssh_key::PublicKey::from_openssh(&original)
            .unwrap()
            .key_data()
    );
    click(app, Window::DEFAULT_WIDTH as f32 - 180., 244.);
    assert!(!ssh.get_private_shown());
    assert!(ssh.get_private_key().is_empty());
    let copied = Rc::new(RefCell::new(String::new()));
    app.on_copy({
        let copied = copied.clone();
        move |value| *copied.borrow_mut() = value.to_string()
    });
    ssh.invoke_copy_private();
    assert!(
        copied
            .borrow()
            .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
    );
    assert!(ssh.get_private_key().is_empty(), "复制私钥不能同时显示私钥");
    copied.borrow_mut().zeroize();
    app.on_copy(|_| {});
    snapshot(app, "ssh-key-encrypted-hidden");

    ssh.set_comment("cancelled generation".into());
    ssh.invoke_changed();
    assert!(ssh.get_stale());
    assert_eq!(ssh.get_public_key(), original);
    ssh.invoke_generate();
    click(app, Window::DEFAULT_WIDTH as f32 - 64., 24.);
    assert!(!ssh.get_busy() && ssh.get_stale());
    assert!(!ssh.get_error().is_empty());
    assert_eq!(ssh.get_public_key(), original, "取消不能清空上次有效结果");

    ssh.set_comment("latest preview 中文 @ CasureaTools".into());
    ssh.set_passphrase(Default::default());
    ssh.set_confirmation(Default::default());
    ssh.invoke_generate();
    go(app, "lorem");
    settle(jobs);
    assert!(ssh.get_has_result() && !ssh.get_busy());
    assert!(!ssh.get_stale() && ssh.get_error().is_empty());
    assert_ne!(ssh.get_public_key(), original, "新任务必须产生独立密钥");
    go(app, "ssh_key");
    let latest = ssh.get_public_key();
    ssh.set_comment("invalid\ncomment".into());
    ssh.invoke_changed();
    ssh.invoke_generate();
    settle(jobs);
    assert!(!ssh.get_error().is_empty() && ssh.get_stale());
    assert_eq!(ssh.get_public_key(), latest, "输入错误保留上次有效结果");
    ssh.set_comment("latest preview 中文 @ CasureaTools".into());
    ssh.invoke_changed();
    generate(app, jobs);

    // 截图仅保留公钥和遮挡状态，私钥与口令不进入图像文件
    for (width, height, dimensions) in [
        (Window::DEFAULT_WIDTH, Window::DEFAULT_HEIGHT, "default"),
        (Window::MIN_WIDTH, Window::MIN_HEIGHT, "min"),
    ] {
        app.window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        for (index, locale) in [(0, "zh"), (1, "en")] {
            language(app, index);
            for (theme, black, appearance) in [
                (ThemeMode::Light, false, "light"),
                (ThemeMode::Dark, false, "dark"),
                (ThemeMode::Dark, true, "black"),
            ] {
                app.set_theme(theme);
                app.set_pure_black(black);
                assert!(ssh.get_private_key().is_empty() && !ssh.get_private_shown());
                snapshot(app, &format!("ssh-key-{locale}-{dimensions}-{appearance}"));
            }
        }
    }
    let saved = Rc::new(RefCell::new(ToolPreferences::default()));
    app.global::<Tools>().on_settings({
        let weak = app.as_weak();
        let saved = saved.clone();
        move || crate::tools::update_preferences(&weak.unwrap(), &mut saved.borrow_mut())
    });
    click(app, 390., 148.);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_algorithm(), 1);
    assert_eq!(ssh.get_curve(), 0, "切换 ECDSA 后默认选择 P-256");
    settle(jobs);
    click(app, 390., 218.);
    key(app, Key::DownArrow);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_curve(), 2);
    assert_eq!(saved.borrow().ssh_key.algorithm, SshAlgorithm::Ecdsa);
    assert_eq!(saved.borrow().ssh_key.curve, 2);
    snapshot(app, "ssh-key-ecdsa-options-en-min-black");
    click(app, 390., 148.);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_algorithm(), 2);
    assert_eq!(ssh.get_bits(), 1, "切换 RSA 后默认选择 3072 位");
    settle(jobs);
    click(app, 390., 218.);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_bits(), 2);
    assert_eq!(saved.borrow().ssh_key.algorithm, SshAlgorithm::Rsa);
    assert_eq!(saved.borrow().ssh_key.bits, 4096);
    snapshot(app, "ssh-key-rsa-options-en-min-black");
    click(app, 390., 148.);
    key(app, Key::UpArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_algorithm(), 1);
    assert_eq!(ssh.get_curve(), 2, "切回 ECDSA 保留已选的 P-521");
    assert_eq!(ssh.get_bits(), 2, "切换算法保留独立的 RSA 位数");
    assert_eq!(saved.borrow().ssh_key.algorithm, SshAlgorithm::Ecdsa);
    settle(jobs);
    click(app, 390., 148.);
    key(app, Key::DownArrow);
    key(app, Key::Return);
    assert_eq!(ssh.get_bits(), 2, "切回 RSA 保留已选的 4096 位");
    app.set_collapsed(true);
    snapshot(app, "ssh-key-rsa-collapsed-en-min-black");

    ssh.invoke_clear();
    assert!(!ssh.get_busy() && !ssh.get_has_result());
    assert!(ssh.get_public_key().is_empty() && ssh.get_private_key().is_empty());
    assert!(ssh.get_error().is_empty());
    let fresh = AppWindow::new().unwrap();
    crate::tools::sync_preferences(&fresh, &saved.borrow());
    let new_session = fresh.global::<SshKey>();
    assert_eq!(new_session.get_algorithm(), 2);
    assert_eq!(new_session.get_curve(), 2);
    assert_eq!(new_session.get_bits(), 2);
    assert!(!new_session.get_has_result());
    assert!(new_session.get_public_key().is_empty() && new_session.get_private_key().is_empty());
    assert!(!new_session.get_private_shown() && !new_session.get_passphrase_shown());
    assert!(new_session.get_comment().is_empty() && new_session.get_passphrase().is_empty());
    assert!(new_session.get_confirmation().is_empty());
    app.global::<Tools>().on_settings(|| {});
    ssh.set_algorithm(0);
    ssh.set_curve(0);
    ssh.set_bits(1);
    app.window().set_size(size);
    app.set_theme(theme);
    app.set_pure_black(pure_black);
    app.set_collapsed(collapsed);
    language(app, 0);
    app.set_page(entry);
}
