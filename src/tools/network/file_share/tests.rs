use super::*;
use crate::services::path_service::fixture;
use std::fs;

#[test]
fn edited_names_are_bounded_before_saving() {
    assert!(valid_name("项目资料"));
    assert!(valid_name(&"a".repeat(512)));
    assert!(!valid_name(""));
    assert!(!valid_name("名称\n换行"));
    assert!(!valid_name(&"a".repeat(513)));
}

#[test]
fn editor_commits_name_and_path_as_one_saved_change() {
    let (_directory, paths) = fixture();
    let workspace = tempfile::tempdir().unwrap();
    let original = workspace.path().join("旧目录");
    let replacement = workspace.path().join("新目录");
    fs::create_dir_all(&original).unwrap();
    fs::create_dir_all(&replacement).unwrap();
    let mut initial = RuntimeConfig::from_settings(&FileShareSettings::default());
    initial.shares = vec![model::Share {
        id: "docs".into(),
        name: "旧名称".into(),
        path: original,
        kind: SharedPathKind::Directory,
        upload_enabled: true,
        enabled: true,
    }];
    let controller = Controller {
        inner: Arc::new(Mutex::new(Inner {
            config: initial,
            language: LanguageCatalog::builtins(),
            status: ServiceStatus::Stopped,
            generation: 0,
            endpoints: Vec::new(),
            endpoint_candidates: Vec::new(),
            stop: None,
            message: None,
            notice: None,
            rules_open: false,
            rules_error: None,
            upload_open: false,
            upload_error: None,
            editor: None,
            editor_error: None,
        })),
        activity: Activity::default(),
        request_log: request_log::RequestLog::default(),
        jobs: None,
        paths: Some(paths.clone()),
    };
    let editor = ShareEditor {
        id: "docs".into(),
        path: replacement.clone(),
        kind: SharedPathKind::Directory,
    };

    assert_eq!(
        commit_editor(&controller, &editor, "新名称", true, true),
        Ok(EditOutcome::Saved { path_changed: true })
    );
    let saved = file_share_store::load(&paths).unwrap().0;
    assert_eq!(saved.shares[0].name, "新名称");
    assert_eq!(saved.shares[0].path, replacement.to_string_lossy());
    assert!(!saved.shares[0].upload_enabled);
    assert_eq!(
        commit_editor(&controller, &editor, "新名称", false, true),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(
        commit_editor(&controller, &editor, "无效\n名称", false, true),
        Err("share.edit_error_name")
    );
    assert_eq!(
        commit_editor(&controller, &editor, "新名称", false, false),
        Ok(EditOutcome::Saved {
            path_changed: false
        })
    );
    let saved = file_share_store::load(&paths).unwrap().0;
    assert!(!saved.shares[0].enabled);
}

#[test]
fn persisted_mutations_roll_back_when_the_store_refuses_to_write() {
    let (_directory, paths) = fixture();
    let initial = RuntimeConfig::from_settings(&FileShareSettings::default());
    let controller = Controller {
        inner: Arc::new(Mutex::new(Inner {
            config: initial.clone(),
            language: LanguageCatalog::builtins(),
            status: ServiceStatus::Stopped,
            generation: 0,
            endpoints: Vec::new(),
            endpoint_candidates: Vec::new(),
            stop: None,
            message: None,
            notice: None,
            rules_open: false,
            rules_error: None,
            upload_open: false,
            upload_error: None,
            editor: None,
            editor_error: None,
        })),
        activity: Activity::default(),
        request_log: request_log::RequestLog::default(),
        jobs: None,
        paths: Some(paths.clone()),
    };
    assert!(controller.mutate(|config| config.port = 9080));
    assert_eq!(file_share_store::load(&paths).unwrap().0.port, 9080);

    fs::write(paths.file_share.join("settings.json"), b"{broken").unwrap();
    assert!(!controller.mutate(|config| config.allow_external = true));
    let inner = controller.lock();
    assert_eq!(inner.config.port, 9080);
    assert!(!inner.config.allow_external);
    assert_eq!(inner.message, Some("share.error_save"));
    assert_eq!(initial.port, 8080);
}
