use super::*;
use crate::services::path_service::{fixture, test_dir};
use std::fs;

pub(crate) fn verify_lifecycle_logging(app: &AppWindow, runtime: &tokio::runtime::Handle) {
    let (_directory, paths) = fixture();
    let logger = crate::services::log::Logger::new(paths.clone(), LogLevel::Info);
    let jobs = Jobs::new(app, runtime.clone()).with_logger(logger);
    let mut controller =
        Controller::for_test(RuntimeConfig::from_settings(&FileShareSettings::default()));
    controller.jobs = Some(jobs.clone());
    controller.paths = Some(paths.clone());
    let (generation, _, _stop) = controller.begin_start().unwrap();
    assert!(controller.mark_running(generation, vec![], vec![], None));
    controller.ended(generation);
    assert_eq!(controller.lock().status, ServiceStatus::Failed);
    let log_path = paths.logs.join("CasureaTools.log");
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("[Error] share.service.failed"));
    assert!(log.contains("share.error_service_ended"));
    assert!(!log.contains("share.service.stopped"));

    let (generation, _, _stop) = controller.begin_start().unwrap();
    assert!(controller.mark_running(generation, vec![], vec![], None));
    controller.stop();
    controller.ended(generation);
    assert_eq!(controller.lock().status, ServiceStatus::Stopped);
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("[Info] share.service.stopped"));

    fs::write(paths.file_share.join("settings.json"), b"{broken").unwrap();
    assert!(!controller.mutate(|config| config.port = 9080));
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("[Warn] share.settings.save.failed"));
    assert!(log.contains("kind=\"InvalidData\""));

    controller.request_log = request_log::RequestLog::new(paths.clone());
    fs::create_dir(
        paths
            .file_share_logs
            .join(format!("{}.jsonl", chrono::Local::now().format("%Y-%m-%d"))),
    )
    .unwrap();
    controller.record_request(request_log::RequestLogEntry {
        request_id: String::new(),
        started_at: chrono::Local::now().to_rfc3339(),
        method: "GET".into(),
        protocol: "HTTP/1.1".into(),
        target: "/view/docs/private-document.txt".into(),
        status: 200,
        outcome: request_log::RequestOutcome::Completed,
        duration_ms: 1,
        source_ip: "127.0.0.1".into(),
        user_agent: String::new(),
        host: String::new(),
        referer: String::new(),
        accept_language: String::new(),
        range: String::new(),
        request_content_type: String::new(),
        request_content_length: None,
        response_content_type: "text/plain".into(),
        response_content_length: 0,
        share_id: "docs".into(),
        share_path: "private-document.txt".into(),
        error: String::new(),
        headers: vec![],
    });
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("[Warn] share.request_log.failed"));
    assert!(!log.contains("private-document"));
    assert_eq!(controller.request_log.snapshot(1).len(), 1);
    jobs.shutdown();
}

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
    let workspace = test_dir();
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
            port_draft: None,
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
            port_draft: None,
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

#[test]
fn port_draft_writes_only_after_valid_confirmation() {
    let (_directory, paths) = fixture();
    let mut controller =
        Controller::for_test(RuntimeConfig::from_settings(&FileShareSettings::default()));
    controller.paths = Some(paths.clone());
    let settings_file = paths.file_share.join("settings.json");
    assert_eq!(controller.port_text(), "8080");
    assert!(!settings_file.exists());

    controller.set_port_draft("");
    assert_eq!(controller.port_text(), "");
    assert_eq!(controller.config().port, 8080);
    assert!(!settings_file.exists(), "编辑中的端口草稿不应写入配置");
    assert!(!controller.commit_port(""));
    assert_eq!(controller.config().port, 8080);
    assert_eq!(controller.port_text(), "");
    assert_eq!(controller.lock().message, Some("share.error_port"));
    assert!(!settings_file.exists());

    controller.set_port_draft("9");
    assert_eq!(controller.lock().message, None);
    assert_eq!(controller.port_text(), "9");
    assert!(!settings_file.exists());
    assert!(controller.commit_port("9"));
    assert_eq!(controller.config().port, 9);
    assert_eq!(controller.port_text(), "9");
    assert_eq!(file_share_store::load(&paths).unwrap().0.port, 9);

    controller.set_port_draft("99999");
    assert_eq!(controller.port_text(), "99999");
    assert!(!controller.commit_port("99999"));
    assert_eq!(controller.config().port, 9);
    assert_eq!(controller.port_text(), "99999");
    assert_eq!(controller.lock().message, Some("share.error_port"));
    assert_eq!(file_share_store::load(&paths).unwrap().0.port, 9);

    assert!(controller.commit_port(" 8080 "));
    assert_eq!(controller.config().port, 8080);
    assert_eq!(controller.port_text(), "8080");
    assert_eq!(controller.lock().message, None);
    assert_eq!(file_share_store::load(&paths).unwrap().0.port, 8080);
}
