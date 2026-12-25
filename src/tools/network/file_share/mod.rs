mod activity;
mod model;
pub(crate) mod path;
mod request_log;
mod server;

pub use self::model::ServiceStatus;
use self::{
    activity::Activity,
    model::{Endpoint, RuntimeConfig, TransferKind, TransferState, TransferView},
};
use crate::{
    AppWindow, FileShare, ShareEndpoint, ShareEndpointRow, ShareLogDetailRow, ShareRequestLog,
    ShareRow, ShareTransfer,
    services::{
        config::{FileShareSettings, LogLevel, SharedPathKind},
        file_share_store,
        jobs::Jobs,
        locale::LanguageCatalog,
        path_service::Paths,
    },
    tools::{Issue, model, tr},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::watch;

const LOG_LIMITS: [usize; 3] = [200, 500, 1000];
const LOG_METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const LOG_STATUSES: [u16; 14] = [
    200, 201, 206, 304, 400, 403, 404, 405, 411, 413, 416, 500, 503, 507,
];

#[derive(Clone)]
struct ShareEditor {
    id: String,
    path: PathBuf,
    kind: SharedPathKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOutcome {
    Missing,
    Unchanged,
    Saved { path_changed: bool },
}

struct Inner {
    config: RuntimeConfig,
    language: LanguageCatalog,
    status: ServiceStatus,
    generation: u64,
    endpoints: Vec<Endpoint>,
    endpoint_candidates: Vec<Endpoint>,
    stop: Option<watch::Sender<bool>>,
    message: Option<&'static str>,
    notice: Option<&'static str>,
    rules_open: bool,
    rules_error: Option<&'static str>,
    upload_open: bool,
    upload_error: Option<&'static str>,
    editor: Option<ShareEditor>,
    editor_error: Option<&'static str>,
}

#[derive(Clone)]
pub struct Controller {
    inner: Arc<Mutex<Inner>>,
    pub(super) activity: Activity,
    pub(super) request_log: request_log::RequestLog,
    jobs: Option<Jobs>,
    paths: Option<Paths>,
}

#[derive(Clone)]
pub struct Session {
    controller: Controller,
}

impl Controller {
    #[cfg(test)]
    pub(super) fn for_test(config: RuntimeConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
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
            paths: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn config(&self) -> RuntimeConfig {
        self.lock().config.clone()
    }

    pub(super) fn language(&self) -> LanguageCatalog {
        self.lock().language.clone()
    }

    pub(super) fn set_language(&self, language: LanguageCatalog) {
        self.lock().language = language;
    }

    pub(super) fn generation(&self) -> u64 {
        self.lock().generation
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.lock().status == ServiceStatus::Stopping
    }

    pub(super) fn log(
        &self,
        level: LogLevel,
        event: &'static str,
        fields: &[(&'static str, &str)],
    ) {
        if let Some(jobs) = &self.jobs {
            jobs.log(level, event, fields);
        }
    }

    fn begin_start(&self) -> Option<(u64, RuntimeConfig, watch::Receiver<bool>)> {
        let mut inner = self.lock();
        if !matches!(inner.status, ServiceStatus::Stopped | ServiceStatus::Failed) {
            return None;
        }
        inner.generation = inner.generation.wrapping_add(1).max(1);
        inner.status = ServiceStatus::Starting;
        inner.endpoints.clear();
        inner.endpoint_candidates.clear();
        inner.message = None;
        inner.notice = None;
        let (sender, receiver) = watch::channel(false);
        inner.stop = Some(sender);
        Some((inner.generation, inner.config.clone(), receiver))
    }

    fn mark_running(
        &self,
        generation: u64,
        endpoints: Vec<Endpoint>,
        endpoint_candidates: Vec<Endpoint>,
        notice: Option<&'static str>,
    ) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation || inner.status != ServiceStatus::Starting {
            return false;
        }
        inner.status = ServiceStatus::Running;
        inner.endpoints = endpoints;
        inner.endpoint_candidates = endpoint_candidates;
        inner.notice = notice;
        true
    }

    fn fail_start(&self, generation: u64, key: &'static str) {
        let mut inner = self.lock();
        if inner.generation != generation || inner.status != ServiceStatus::Starting {
            return;
        }
        inner.status = ServiceStatus::Failed;
        inner.stop = None;
        inner.endpoints.clear();
        inner.endpoint_candidates.clear();
        inner.message = Some(key);
        inner.notice = None;
    }

    pub(super) fn ended(&self, generation: u64) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        if inner.status == ServiceStatus::Stopping {
            inner.status = ServiceStatus::Stopped;
        } else if inner.status == ServiceStatus::Running {
            inner.status = ServiceStatus::Failed;
            inner.message = Some("share.error_service_ended");
        }
        inner.stop = None;
        inner.endpoints.clear();
        inner.endpoint_candidates.clear();
        inner.notice = None;
        drop(inner);
        self.activity.clear();
        self.log(
            LogLevel::Info,
            "share.service.stopped",
            &[("result", "completed")],
        );
    }

    fn stop(&self) {
        let mut inner = self.lock();
        if inner.status != ServiceStatus::Running {
            return;
        }
        inner.status = ServiceStatus::Stopping;
        inner.message = None;
        inner.notice = None;
        if let Some(stop) = &inner.stop {
            let _ = stop.send(true);
        }
        drop(inner);
        self.activity.stop();
        self.log(LogLevel::Info, "share.service.stopping", &[]);
    }

    fn shutdown(&self) {
        let mut inner = self.lock();
        inner.generation = inner.generation.wrapping_add(1);
        inner.status = ServiceStatus::Stopped;
        inner.endpoints.clear();
        inner.endpoint_candidates.clear();
        inner.notice = None;
        if let Some(stop) = inner.stop.take() {
            let _ = stop.send(true);
        }
        drop(inner);
        self.activity.clear();
    }

    fn mutate(&self, change: impl FnOnce(&mut RuntimeConfig)) -> bool {
        let mut inner = self.lock();
        if matches!(
            inner.status,
            ServiceStatus::Starting | ServiceStatus::Stopping
        ) {
            return false;
        }
        let before = inner.config.clone();
        change(&mut inner.config);
        if inner.config.port != before.port && inner.config.port == 0 {
            inner.config.port = before.port;
        }
        if inner.config.port != before.port
            && !matches!(inner.status, ServiceStatus::Stopped | ServiceStatus::Failed)
        {
            inner.config.port = before.port;
            inner.message = Some("share.error_port_running");
            return false;
        }
        let changed = inner.config.port != before.port
            || inner.config.allow_external != before.allow_external
            || inner.config.trusted != before.trusted
            || inner.config.upload_enabled != before.upload_enabled
            || inner.config.upload_allowed != before.upload_allowed
            || inner.config.upload_file_bytes != before.upload_file_bytes
            || inner.config.upload_concurrency != before.upload_concurrency
            || inner.config.log_limit != before.log_limit
            || inner.config.shares.len() != before.shares.len()
            || inner
                .config
                .shares
                .iter()
                .zip(&before.shares)
                .any(|(left, right)| {
                    left.id != right.id
                        || left.name != right.name
                        || left.path != right.path
                        || left.kind != right.kind
                        || left.upload_enabled != right.upload_enabled
                        || left.enabled != right.enabled
                });
        let config = inner.config.clone();
        if !changed {
            return false;
        }
        if let Some(paths) = &self.paths
            && file_share_store::save(paths, &config.to_settings()).is_err()
        {
            inner.config = before;
            inner.message = Some("share.error_save");
            return false;
        }
        if inner.status == ServiceStatus::Running
            && (inner.config.allow_external != before.allow_external
                || inner.config.trusted != before.trusted)
        {
            inner.endpoints = server::filter_endpoints(&inner.config, &inner.endpoint_candidates);
        }
        inner.message = None;
        drop(inner);
        self.activity.revoke(&config);
        true
    }

    fn cancel_share(&self, id: &str) {
        self.activity.cancel_share(id);
    }
}

impl Session {
    pub fn shutdown(&self) {
        self.controller.shutdown();
    }

    pub fn control(&self) -> Control {
        Control {
            controller: self.controller.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub status: ServiceStatus,
    pub home_url: Option<String>,
    pub active_downloads: usize,
    pub visitors: usize,
}

#[derive(Clone)]
pub struct Control {
    controller: Controller,
}

#[cfg(test)]
pub(crate) fn control_for_test() -> Control {
    Control {
        controller: Controller::for_test(RuntimeConfig::from_settings(
            &FileShareSettings::default(),
        )),
    }
}

impl Control {
    pub fn snapshot(&self) -> Snapshot {
        let (status, home_url) = {
            let inner = self.controller.lock();
            let home_url = (inner.status == ServiceStatus::Running)
                .then(|| inner.endpoints.first().map(|endpoint| endpoint.url.clone()))
                .flatten();
            (inner.status, home_url)
        };
        let (_, visitors) = self.controller.activity.snapshot();
        Snapshot {
            status,
            home_url,
            active_downloads: self.controller.activity.active_transfers(),
            visitors,
        }
    }

    pub fn start(&self, app: &AppWindow, jobs: &Jobs) {
        start(app, jobs, &self.controller);
    }

    pub fn update_language(&self, language: LanguageCatalog) {
        self.controller.set_language(language);
    }

    pub fn stop(&self, app: &AppWindow, jobs: &Jobs) {
        action(app, jobs, &self.controller, "stop");
    }

    pub fn open_home(&self) -> bool {
        let url = {
            let inner = self.controller.lock();
            (inner.status == ServiceStatus::Running)
                .then(|| inner.endpoints.first().map(|endpoint| endpoint.url.clone()))
                .flatten()
        };
        url.is_some_and(|url| open::that(url).is_ok())
    }

    pub fn shutdown(&self) {
        self.controller.shutdown();
    }
}

pub fn install(
    app: &AppWindow,
    jobs: &Jobs,
    settings: &FileShareSettings,
    paths: &Paths,
    language: LanguageCatalog,
) -> Session {
    let controller = Controller {
        inner: Arc::new(Mutex::new(Inner {
            config: RuntimeConfig::from_settings(settings),
            language,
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
        request_log: request_log::RequestLog::new(paths.clone()),
        jobs: Some(jobs.clone()),
        paths: Some(paths.clone()),
    };
    view::refresh(app, &controller, true);

    let weak = app.as_weak();
    let state = controller.clone();
    let callback_jobs = jobs.clone();
    app.global::<FileShare>().on_action(move |name| {
        if let Some(app) = weak.upgrade() {
            action(&app, &callback_jobs, &state, &name);
        }
    });
    let weak = app.as_weak();
    let state = controller.clone();
    app.global::<FileShare>().on_port_edit(move |text| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let Ok(port) = text.trim().parse::<u16>() else {
            let mut inner = state.lock();
            inner.message = Some("share.error_port");
            drop(inner);
            view::refresh(&app, &state, false);
            return;
        };
        if port == 0 {
            let mut inner = state.lock();
            inner.message = Some("share.error_port");
            drop(inner);
            view::refresh(&app, &state, false);
            return;
        }
        state.mutate(|config| config.port = port);
        view::refresh(&app, &state, false);
    });
    let weak = app.as_weak();
    let state = controller.clone();
    app.global::<FileShare>()
        .on_external_toggle(move |allowed| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            state.mutate(|config| config.allow_external = allowed);
            view::refresh(&app, &state, false);
        });

    Session { controller }
}

fn action(app: &AppWindow, jobs: &Jobs, controller: &Controller, action: &str) {
    match action {
        "refresh" => view::refresh(app, controller, true),
        "tick" => view::refresh(app, controller, false),
        "log-filter" => view::refresh(app, controller, false),
        "log-clear" => {
            controller.request_log.clear();
            view::refresh(app, controller, false);
        }
        "log-detail-close" => app.global::<FileShare>().set_log_detail_open(false),
        "start" => start(app, jobs, controller),
        "stop" => {
            if controller.lock().status != ServiceStatus::Running {
                return;
            }
            let active = controller.activity.active_transfers();
            if active > 0 {
                app.global::<FileShare>().set_confirm_stop(true);
                app.global::<FileShare>().set_stop_text(
                    tr(app, "share.stop_confirm")
                        .replace("{count}", &active.to_string())
                        .into(),
                );
            } else {
                controller.stop();
                view::refresh(app, controller, false);
            }
        }
        "confirm-stop" => {
            app.global::<FileShare>().set_confirm_stop(false);
            controller.stop();
            view::refresh(app, controller, false);
        }
        "cancel-stop" => app.global::<FileShare>().set_confirm_stop(false),
        "add-file" => add_path(app, controller, SharedPathKind::File),
        "add-directory" => add_path(app, controller, SharedPathKind::Directory),
        "edit-rules" => {
            let config = controller.config();
            let mut inner = controller.lock();
            if matches!(
                inner.status,
                ServiceStatus::Starting | ServiceStatus::Stopping
            ) {
                return;
            }
            inner.rules_open = true;
            inner.rules_error = None;
            drop(inner);
            let global = app.global::<FileShare>();
            global.set_rules_text(model::trusted_text(&config.trusted).into());
            global.set_rules_error(SharedString::default());
            global.set_rules_open(true);
        }
        "cancel-rules" => {
            let mut inner = controller.lock();
            inner.rules_open = false;
            inner.rules_error = None;
            drop(inner);
            app.global::<FileShare>().set_rules_open(false);
        }
        "save-rules" => {
            let text = app.global::<FileShare>().get_rules_text().to_string();
            match model::parse_trusted(&text) {
                Ok(trusted) => {
                    if controller.mutate(|config| config.trusted = trusted) {
                        let mut inner = controller.lock();
                        inner.rules_open = false;
                        inner.rules_error = None;
                        drop(inner);
                        app.global::<FileShare>().set_rules_open(false);
                        view::refresh(app, controller, true);
                    } else {
                        let mut inner = controller.lock();
                        inner.rules_error = Some(inner.message.unwrap_or("share.error_save"));
                        drop(inner);
                        view::refresh(app, controller, false);
                    }
                }
                Err(key) => {
                    let mut inner = controller.lock();
                    inner.rules_error = Some(key);
                    drop(inner);
                    app.global::<FileShare>().set_rules_error(tr(app, key));
                }
            }
        }
        "edit-upload" => {
            let config = controller.config();
            let mut inner = controller.lock();
            if matches!(
                inner.status,
                ServiceStatus::Starting | ServiceStatus::Stopping
            ) {
                return;
            }
            inner.upload_open = true;
            inner.upload_error = None;
            drop(inner);
            let global = app.global::<FileShare>();
            global.set_upload_enabled(config.upload_enabled);
            global
                .set_upload_allowed_text(model::upload_allowed_text(&config.upload_allowed).into());
            global.set_upload_max_mib_text(
                (config.upload_file_bytes / (1024 * 1024))
                    .to_string()
                    .into(),
            );
            global.set_upload_concurrency_text(config.upload_concurrency.to_string().into());
            global.set_upload_error(SharedString::default());
            global.set_upload_open(true);
        }
        "cancel-upload" => {
            let mut inner = controller.lock();
            inner.upload_open = false;
            inner.upload_error = None;
            drop(inner);
            app.global::<FileShare>().set_upload_open(false);
        }
        "save-upload" => {
            let global = app.global::<FileShare>();
            let allowed = match model::parse_upload_allowed(&global.get_upload_allowed_text()) {
                Ok(value) => value,
                Err(key) => {
                    controller.lock().upload_error = Some(key);
                    global.set_upload_error(tr(app, key));
                    return;
                }
            };
            let max_mib = global.get_upload_max_mib_text().trim().parse::<u64>();
            let concurrency = global.get_upload_concurrency_text().trim().parse::<u8>();
            let (Ok(max_mib), Ok(concurrency)) = (max_mib, concurrency) else {
                let key = "share.upload_limit_invalid";
                controller.lock().upload_error = Some(key);
                global.set_upload_error(tr(app, key));
                return;
            };
            if !(1..=102_400).contains(&max_mib) || !(1..=16).contains(&concurrency) {
                let key = "share.upload_limit_invalid";
                controller.lock().upload_error = Some(key);
                global.set_upload_error(tr(app, key));
                return;
            }
            let enabled = global.get_upload_enabled();
            let bytes = max_mib * 1024 * 1024;
            let before = controller.config();
            if before.upload_enabled == enabled
                && before.upload_allowed == allowed
                && before.upload_file_bytes == bytes
                && before.upload_concurrency == concurrency
            {
                let mut inner = controller.lock();
                inner.upload_open = false;
                inner.upload_error = None;
                drop(inner);
                global.set_upload_open(false);
                return;
            }
            if controller.mutate(|config| {
                config.upload_enabled = enabled;
                config.upload_allowed = allowed;
                config.upload_file_bytes = bytes;
                config.upload_concurrency = concurrency;
            }) {
                let mut inner = controller.lock();
                inner.upload_open = false;
                inner.upload_error = None;
                drop(inner);
                global.set_upload_open(false);
                view::refresh(app, controller, true);
            } else {
                let key = controller.lock().message.unwrap_or("share.error_save");
                controller.lock().upload_error = Some(key);
                global.set_upload_error(tr(app, key));
            }
        }
        _ if action.starts_with("open:") => {
            let url = &action[5..];
            if controller
                .lock()
                .endpoints
                .iter()
                .any(|endpoint| endpoint.url == url)
            {
                let _ = open::that(url);
            }
        }
        _ if action.starts_with("log-limit:") => {
            let index = action[10..].parse::<usize>().ok();
            let Some(limit) = index.and_then(|index| LOG_LIMITS.get(index)).copied() else {
                return;
            };
            if controller.lock().config.log_limit != limit {
                controller.mutate(|config| config.log_limit = limit);
            }
            view::refresh(app, controller, false);
        }
        _ if action.starts_with("log-open:") => {
            let id = &action[9..];
            let global = app.global::<FileShare>();
            if global.get_request_logs().iter().any(|row| row.id == id) {
                let config = controller.config();
                if let Some(entry) = controller
                    .request_log
                    .snapshot(config.log_limit)
                    .into_iter()
                    .find(|entry| entry.request_id == id)
                {
                    let rows = view::request_log_detail_rows(app, &entry, &config);
                    global.set_log_detail_text(view::request_log_detail_text(&rows).into());
                    global.set_log_detail_rows(model(rows));
                    global.set_log_detail_open(true);
                }
            }
        }
        _ if action.starts_with("remove:") => {
            let id = &action[7..];
            if controller.lock().config.share(id).is_none() {
                return;
            }
            if controller.mutate(|config| config.shares.retain(|share| share.id != id)) {
                controller.cancel_share(id);
                view::refresh(app, controller, true);
            } else {
                view::refresh(app, controller, false);
            }
        }
        _ if action.starts_with("edit:") => edit_share(app, controller, &action[5..]),
        "edit-choose-path" => choose_edit_path(app, controller),
        "edit-save" => save_edit(app, controller),
        "edit-cancel" => close_editor(app, controller),
        _ => {}
    }
}

fn start(app: &AppWindow, jobs: &Jobs, controller: &Controller) {
    let Some((generation, config, stop)) = controller.begin_start() else {
        return;
    };
    view::refresh(app, controller, false);
    controller.log(LogLevel::Info, "share.service.starting", &[]);
    let state = controller.clone();
    let weak = app.as_weak();
    jobs.spawn(async move {
        match server::bind(&config).await {
            Ok(bound) => {
                let endpoints = bound.endpoints();
                let candidates = bound.candidate_endpoints();
                let notice = bound.notice();
                let dual_stack = bound.dual_stack();
                if !state.mark_running(generation, endpoints, candidates, notice) {
                    return;
                }
                state.log(
                    LogLevel::Info,
                    "share.service.started",
                    &[("families", if dual_stack { "dual" } else { "single" })],
                );
                let weak = weak.clone();
                let ui_state = state.clone();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    view::refresh(&app, &ui_state, true);
                });
                bound.run(state, stop).await;
            }
            Err(error) => {
                state.fail_start(generation, error.key);
                state.log(
                    LogLevel::Warn,
                    "share.service.failed",
                    &[("code", error.key)],
                );
                let _ = weak.upgrade_in_event_loop(move |app| {
                    view::refresh(&app, &state, true);
                });
            }
        }
    });
}

fn add_path(app: &AppWindow, controller: &Controller, kind: SharedPathKind) {
    if controller.lock().config.shares.len() >= model::SHARE_LIMIT {
        return;
    }
    let chosen = match kind {
        SharedPathKind::Directory => rfd::FileDialog::new().pick_folder(),
        SharedPathKind::File => rfd::FileDialog::new().pick_file(),
    };
    let Some(chosen) = chosen else {
        return;
    };
    let Some(selected) = selection(app, &chosen, kind) else {
        return;
    };
    let id = uuid::Uuid::new_v4().to_string();
    let saved = controller.mutate(|config| {
        config.shares.push(model::Share {
            id,
            name: selected.name,
            path: selected.path,
            kind,
            upload_enabled: false,
            enabled: true,
        });
    });
    view::refresh(app, controller, saved);
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 512 && !name.chars().any(char::is_control)
}

fn edit_share(app: &AppWindow, controller: &Controller, id: &str) {
    let Some(share) = controller.lock().config.share(id).cloned() else {
        return;
    };
    let mut inner = controller.lock();
    if matches!(
        inner.status,
        ServiceStatus::Starting | ServiceStatus::Stopping
    ) {
        return;
    }
    inner.editor = Some(ShareEditor {
        id: share.id.clone(),
        path: share.path.clone(),
        kind: share.kind,
    });
    inner.editor_error = None;
    drop(inner);

    let global = app.global::<FileShare>();
    global.set_edit_name(share.name.into());
    global.set_edit_path(share.path.to_string_lossy().into_owned().into());
    global.set_edit_kind(tr(
        app,
        if share.kind == SharedPathKind::Directory {
            "share.directory"
        } else {
            "share.file_kind"
        },
    ));
    global.set_edit_can_upload(share.kind == SharedPathKind::Directory);
    global.set_edit_upload_enabled(share.upload_enabled);
    global.set_edit_enabled(share.enabled);
    global.set_edit_error(SharedString::default());
    global.set_edit_open(true);
}

fn choose_edit_path(app: &AppWindow, controller: &Controller) {
    let editor = controller.lock().editor.clone();
    let Some(editor) = editor else {
        return;
    };
    if matches!(
        controller.lock().status,
        ServiceStatus::Starting | ServiceStatus::Stopping
    ) {
        return;
    }
    let chosen = match editor.kind {
        SharedPathKind::Directory => rfd::FileDialog::new().pick_folder(),
        SharedPathKind::File => rfd::FileDialog::new().pick_file(),
    };
    let Some(chosen) = chosen else {
        return;
    };
    let Some(selected) = selection(app, &chosen, editor.kind) else {
        return;
    };
    let mut inner = controller.lock();
    let Some(current) = inner.editor.as_mut() else {
        return;
    };
    if current.id != editor.id {
        return;
    }
    current.path = selected.path.clone();
    inner.editor_error = None;
    drop(inner);
    app.global::<FileShare>()
        .set_edit_path(selected.path.to_string_lossy().into_owned().into());
    app.global::<FileShare>().set_edit_upload_enabled(false);
    app.global::<FileShare>()
        .set_edit_error(SharedString::default());
}

fn save_edit(app: &AppWindow, controller: &Controller) {
    let Some(editor) = controller.lock().editor.clone() else {
        return;
    };
    let name = app.global::<FileShare>().get_edit_name().to_string();
    let name = name.trim();
    let upload_enabled = app.global::<FileShare>().get_edit_upload_enabled();
    let enabled = app.global::<FileShare>().get_edit_enabled();
    match commit_editor(controller, &editor, name, upload_enabled, enabled) {
        Ok(EditOutcome::Missing | EditOutcome::Unchanged) => {
            close_editor(app, controller);
        }
        Ok(EditOutcome::Saved { path_changed }) => {
            if path_changed {
                controller.cancel_share(&editor.id);
            }
            close_editor(app, controller);
            view::refresh(app, controller, true);
        }
        Err(error) => {
            controller.lock().editor_error = Some(error);
            view::refresh(app, controller, false);
        }
    }
}

fn commit_editor(
    controller: &Controller,
    editor: &ShareEditor,
    name: &str,
    upload_enabled: bool,
    enabled: bool,
) -> Result<EditOutcome, &'static str> {
    if !valid_name(name) {
        return Err("share.edit_error_name");
    }
    let Some(share) = controller.lock().config.share(&editor.id).cloned() else {
        return Ok(EditOutcome::Missing);
    };
    let path_changed = editor.path != share.path || editor.kind != share.kind;
    let next_upload = !path_changed && share.upload_enabled == upload_enabled;
    if !path_changed && share.name == name && next_upload && share.enabled == enabled {
        return Ok(EditOutcome::Unchanged);
    }
    let saved = controller.mutate(|config| {
        if let Some(share) = config.shares.iter_mut().find(|share| share.id == editor.id) {
            share.name = name.to_owned();
            share.path = editor.path.clone();
            share.kind = editor.kind;
            share.upload_enabled =
                editor.kind == SharedPathKind::Directory && !path_changed && upload_enabled;
            share.enabled = enabled;
        }
    });
    if !saved {
        return Err(controller.lock().message.unwrap_or("share.error_save"));
    }
    Ok(EditOutcome::Saved { path_changed })
}

fn close_editor(app: &AppWindow, controller: &Controller) {
    let mut inner = controller.lock();
    inner.editor = None;
    inner.editor_error = None;
    drop(inner);
    let global = app.global::<FileShare>();
    global.set_edit_error(SharedString::default());
    global.set_edit_open(false);
}

struct Selection {
    path: PathBuf,
    name: String,
}

fn selection(app: &AppWindow, path: &std::path::Path, kind: SharedPathKind) -> Option<Selection> {
    let canonical = path::canonical_selection(path).ok()?;
    let metadata = std::fs::symlink_metadata(&canonical).ok()?;
    if metadata.is_dir() != (kind == SharedPathKind::Directory) {
        Issue::new("share.error_kind").show(app);
        return None;
    }
    let path_text = canonical.to_str()?;
    let name = canonical.file_name()?.to_str()?.to_owned();
    if !valid_name(&name) || path_text.len() > 32_768 {
        Issue::new("share.error_path").show(app);
        return None;
    }
    Some(Selection {
        path: PathBuf::from(path_text),
        name,
    })
}

pub(crate) fn self_check() -> Result<(), &'static str> {
    let defaults = RuntimeConfig::from_settings(&FileShareSettings::default());
    let external_allowed = "203.0.113.10"
        .parse()
        .is_ok_and(|address| defaults.allows(address));
    if !defaults.allows(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
        || external_allowed
        || defaults.upload_enabled
        || !defaults.upload_allowed.is_empty()
        || model::parse_trusted("192.168.1.0/24").is_err()
        || model::parse_trusted("192.168.1.0/33").is_ok()
        || model::parse_upload_allowed("127.0.0.1").is_err()
        || model::parse_upload_allowed("127.0.0.1/33").is_ok()
        || path::validate_component("..")
        || !path::validate_component("readme.txt")
    {
        return Err("share.self_check.failed");
    }
    Ok(())
}

mod view {
    use super::*;
    use crate::tools::network::file_share::request_log::RequestLogEntry;
    use chrono::{DateTime, Local};
    use percent_encoding::percent_decode_str;

    fn sync<T: Clone + PartialEq + 'static>(current: ModelRc<T>, items: Vec<T>) -> ModelRc<T> {
        if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() {
            let previous = model.row_count();
            for (index, item) in items.iter().take(previous).enumerate() {
                if model.row_data(index).as_ref() != Some(item) {
                    model.set_row_data(index, item.clone());
                }
            }
            if items.len() > previous {
                for item in items.into_iter().skip(previous) {
                    model.push(item);
                }
            } else if items.len() < previous {
                for index in (items.len()..previous).rev() {
                    model.remove(index);
                }
            }
            return current;
        }
        model(items)
    }

    pub fn refresh(app: &AppWindow, controller: &Controller, availability: bool) {
        let (
            config,
            status,
            endpoints,
            message,
            notice,
            rules_open,
            rules_error,
            upload_open,
            upload_error,
            edit_open,
            edit_error,
        ) = {
            let inner = controller.lock();
            (
                inner.config.clone(),
                inner.status,
                inner.endpoints.clone(),
                inner.message,
                inner.notice,
                inner.rules_open,
                inner.rules_error,
                inner.upload_open,
                inner.upload_error,
                inner.editor.is_some(),
                inner.editor_error,
            )
        };
        let global = app.global::<FileShare>();
        global.set_status(status.index());
        global.set_port_text(config.port.to_string().into());
        global.set_allow_external(config.allow_external);
        global.set_trusted_cidrs(model(
            config
                .trusted
                .iter()
                .map(|network| network.to_string().into())
                .collect(),
        ));
        if availability || global.get_shares().row_count() != config.shares.len() {
            global.set_shares(model(
                config
                    .shares
                    .iter()
                    .map(|share| {
                        let available = path::recheck(&share.path, share.kind);
                        let active = share.enabled && available;
                        ShareRow {
                            id: share.id.clone().into(),
                            name: share.name.clone().into(),
                            path: share.path.to_string_lossy().into_owned().into(),
                            kind: if share.kind == SharedPathKind::Directory {
                                tr(app, "share.directory")
                            } else {
                                tr(app, "share.file_kind")
                            },
                            kind_code: if share.kind == SharedPathKind::Directory {
                                0
                            } else {
                                1
                            },
                            available: active,
                            status: if !share.enabled {
                                tr(app, "share.disabled")
                            } else if available {
                                tr(app, "share.available")
                            } else {
                                tr(app, "share.unavailable")
                            },
                        }
                    })
                    .collect(),
            ));
        }
        let endpoint_rows = endpoints
            .chunks(2)
            .map(|row| {
                let endpoint = |endpoint: &Endpoint| ShareEndpoint {
                    family: endpoint.family.into(),
                    url: endpoint.url.clone().into(),
                };
                ShareEndpointRow {
                    first: endpoint(&row[0]),
                    second: row.get(1).map(endpoint).unwrap_or(ShareEndpoint {
                        family: SharedString::default(),
                        url: SharedString::default(),
                    }),
                    has_second: row.len() > 1,
                }
            })
            .collect::<Vec<_>>();
        let current = global.get_endpoint_rows();
        let unchanged = current.row_count() == endpoint_rows.len()
            && current.iter().zip(&endpoint_rows).all(|(current, next)| {
                current.first.family == next.first.family
                    && current.first.url == next.first.url
                    && current.second.family == next.second.family
                    && current.second.url == next.second.url
                    && current.has_second == next.has_second
            });
        if !unchanged {
            global.set_endpoint_rows(model(endpoint_rows));
        }
        let (transfers, visitors) = controller.activity.snapshot();
        global.set_visitors(visitors as i32);
        global.set_active_downloads(controller.activity.active_transfers() as i32);
        global.set_transfers(sync(
            global.get_transfers(),
            transfers
                .into_iter()
                .map(|transfer| transfer_row(app, transfer))
                .collect(),
        ));
        let method = global.get_log_method().to_string();
        let status = global.get_log_status().to_string();
        let query = global.get_log_query().to_string();
        let entries = controller.request_log.snapshot(config.log_limit);
        let entries = entries
            .into_iter()
            .filter(|entry| log_matches(entry, &config, &method, &status, &query))
            .collect::<Vec<_>>();
        global.set_log_methods(sync(
            global.get_log_methods(),
            std::iter::once(SharedString::default())
                .chain(LOG_METHODS.iter().map(|value| (*value).into()))
                .collect(),
        ));
        global.set_log_statuses(sync(
            global.get_log_statuses(),
            std::iter::once(SharedString::default())
                .chain(LOG_STATUSES.iter().map(|value| value.to_string().into()))
                .collect(),
        ));
        global.set_log_limits(sync(
            global.get_log_limits(),
            LOG_LIMITS
                .iter()
                .map(|value| value.to_string().into())
                .collect(),
        ));
        if let Some(index) = LOG_LIMITS
            .iter()
            .position(|limit| *limit == config.log_limit)
        {
            global.set_log_limit_index(index as i32);
        }
        global.set_log_count(format!("{} / {}", entries.len(), config.log_limit).into());
        global.set_request_logs(sync(
            global.get_request_logs(),
            entries
                .iter()
                .map(|entry| request_log_row(app, entry))
                .collect(),
        ));
        global.set_message(
            message
                .or(notice)
                .map_or_else(SharedString::default, |key| tr(app, key)),
        );
        global.set_rules_open(rules_open);
        if rules_open {
            global.set_rules_error(
                rules_error.map_or_else(SharedString::default, |key| tr(app, key)),
            );
        } else {
            global.set_rules_error(SharedString::default());
        }
        global.set_upload_open(upload_open);
        if upload_open {
            global.set_upload_error(
                upload_error.map_or_else(SharedString::default, |key| tr(app, key)),
            );
        } else {
            global.set_upload_error(SharedString::default());
        }
        global.set_edit_open(edit_open);
        if edit_open {
            global
                .set_edit_error(edit_error.map_or_else(SharedString::default, |key| tr(app, key)));
        } else {
            global.set_edit_error(SharedString::default());
        }
    }

    fn log_matches(
        entry: &RequestLogEntry,
        config: &RuntimeConfig,
        method: &str,
        status: &str,
        query: &str,
    ) -> bool {
        let method = method.trim();
        let method_matches =
            method.is_empty() || method == "*" || entry.method.eq_ignore_ascii_case(method);
        let status = status.trim();
        let status_matches =
            status.is_empty() || status == "*" || status.parse::<u16>().ok() == Some(entry.status);
        if !method_matches || !status_matches {
            return false;
        }
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        let share_name = config
            .share(&entry.share_id)
            .map_or("", |share| share.name.as_str());
        [
            entry.request_id.as_str(),
            entry.target.as_str(),
            display_url(&entry.target).as_str(),
            entry.source_ip.as_str(),
            entry.user_agent.as_str(),
            entry.share_id.as_str(),
            share_name,
            entry.share_path.as_str(),
            display_url(&entry.referer).as_str(),
            entry.error.as_str(),
        ]
        .iter()
        .any(|value| value.to_lowercase().contains(&query))
    }

    fn request_log_row(app: &AppWindow, entry: &RequestLogEntry) -> ShareRequestLog {
        ShareRequestLog {
            id: entry.request_id.clone().into(),
            time: display_time(&entry.started_at).into(),
            method: entry.method.clone().into(),
            status: if entry.status == 0 {
                "—".into()
            } else {
                entry.status.to_string().into()
            },
            status_code: entry.status as i32,
            source: entry.source_ip.clone().into(),
            target: display_url(&entry.target).into(),
            duration: format!("{} ms", entry.duration_ms).into(),
            outcome: tr(app, entry.outcome.key()),
        }
    }

    fn display_url(value: &str) -> String {
        let Some((path, query)) = value.split_once('?') else {
            return decode_percent(value);
        };
        let path = decode_percent(path);
        let query = query
            .split('&')
            .map(|part| {
                let (key, value) = part.split_once('=').unwrap_or((part, ""));
                let key = decode_query(key);
                let value = decode_query(value);
                let value = if path == "/api/page" && key == "path" {
                    decode_nested_path(&value)
                } else {
                    value
                };
                if part.contains('=') {
                    format!("{key}={value}")
                } else {
                    key
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        format!("{path}?{query}")
    }

    fn decode_percent(value: &str) -> String {
        percent_decode_str(value).decode_utf8_lossy().into_owned()
    }

    fn decode_query(value: &str) -> String {
        decode_percent(&value.replace('+', " "))
    }

    fn decode_nested_path(value: &str) -> String {
        let Some((path, query)) = value.split_once('?') else {
            return decode_percent(value);
        };
        let path = decode_percent(path);
        let query = query
            .split('&')
            .map(|part| {
                let (key, value) = part.split_once('=').unwrap_or((part, ""));
                let key = decode_query(key);
                let value = decode_query(value);
                if part.contains('=') {
                    format!("{key}={value}")
                } else {
                    key
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        format!("{path}?{query}")
    }

    fn display_time(value: &str) -> String {
        DateTime::parse_from_rfc3339(value).map_or_else(
            |_| value.to_owned(),
            |time| {
                time.with_timezone(&Local)
                    .format("%H:%M:%S%.3f")
                    .to_string()
            },
        )
    }

    pub(super) fn request_log_detail_rows(
        app: &AppWindow,
        entry: &RequestLogEntry,
        config: &RuntimeConfig,
    ) -> Vec<ShareLogDetailRow> {
        let mut rows = Vec::new();
        let tone = |status: u16| {
            if status >= 500 {
                3
            } else if status >= 400 {
                2
            } else if status == 0 {
                0
            } else {
                1
            }
        };

        detail_section(&mut rows, tr(app, "share.log_request_info"));
        detail_field(
            &mut rows,
            tr(app, "share.log_request_id"),
            entry.request_id.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_started_at"),
            entry.started_at.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_method"),
            entry.method.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_protocol"),
            entry.protocol.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_target"),
            display_url(&entry.target),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_status"),
            if entry.status == 0 {
                "—".to_owned()
            } else {
                entry.status.to_string()
            },
            tone(entry.status),
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_outcome"),
            tr(app, entry.outcome.key()),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_duration"),
            format!("{} ms", entry.duration_ms),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_error"),
            entry.error.clone(),
            if entry.error.is_empty() { 0 } else { 3 },
        );

        detail_section(&mut rows, tr(app, "share.log_client_info"));
        detail_field(
            &mut rows,
            tr(app, "share.log_source_ip"),
            entry.source_ip.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_user_agent"),
            entry.user_agent.clone(),
            0,
        );
        detail_field(&mut rows, tr(app, "share.log_host"), entry.host.clone(), 0);
        detail_field(
            &mut rows,
            tr(app, "share.log_referer"),
            display_url(&entry.referer),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_accept_language"),
            entry.accept_language.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_range"),
            entry.range.clone(),
            0,
        );

        detail_section(&mut rows, tr(app, "share.log_http_info"));
        detail_field(
            &mut rows,
            tr(app, "share.log_request_content_type"),
            entry.request_content_type.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_request_content_length"),
            entry
                .request_content_length
                .map(|length| format!("{length} B"))
                .unwrap_or_default(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_response_content_type"),
            entry.response_content_type.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_response_content_length"),
            format!("{} B", entry.response_content_length),
            0,
        );

        detail_section(&mut rows, tr(app, "share.log_share_info"));
        detail_field(
            &mut rows,
            tr(app, "share.log_share_id"),
            entry.share_id.clone(),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_share_name"),
            config
                .share(&entry.share_id)
                .map_or("", |share| share.name.as_str()),
            0,
        );
        detail_field(
            &mut rows,
            tr(app, "share.log_share_path"),
            entry.share_path.clone(),
            0,
        );

        detail_section(&mut rows, tr(app, "share.log_headers"));
        if entry.headers.is_empty() {
            rows.push(ShareLogDetailRow {
                kind: 2,
                label: "—".into(),
                value: SharedString::default(),
                tone: 0,
            });
        } else {
            for header in &entry.headers {
                detail_field(&mut rows, header.name.as_str(), header.value.clone(), 0);
            }
        }
        rows
    }

    fn detail_section(rows: &mut Vec<ShareLogDetailRow>, title: SharedString) {
        rows.push(ShareLogDetailRow {
            kind: 0,
            label: title,
            value: SharedString::default(),
            tone: 0,
        });
    }

    fn detail_field(
        rows: &mut Vec<ShareLogDetailRow>,
        label: impl Into<SharedString>,
        value: impl Into<String>,
        tone: i32,
    ) {
        let value = value.into();
        rows.push(ShareLogDetailRow {
            kind: 1,
            label: label.into(),
            value: if value.is_empty() {
                "—".into()
            } else {
                value.into()
            },
            tone,
        });
    }

    pub(super) fn request_log_detail_text(rows: &[ShareLogDetailRow]) -> String {
        let mut output = String::new();
        for row in rows {
            if row.kind == 0 {
                if !output.is_empty() {
                    output.push('\n');
                }
                output.push_str(&row.label);
                output.push('\n');
            } else if row.kind == 1 {
                output.push_str(&row.label);
                output.push_str(": ");
                output.push_str(&row.value);
                output.push('\n');
            } else {
                output.push_str(&row.label);
                output.push('\n');
            }
        }
        output.trim_end().to_owned()
    }

    fn transfer_row(app: &AppWindow, transfer: TransferView) -> ShareTransfer {
        let progress = if transfer.total == 0 {
            if transfer.state == TransferState::Completed {
                1.0
            } else {
                0.0
            }
        } else {
            transfer.sent as f32 / transfer.total as f32
        };
        ShareTransfer {
            file: transfer.file.into(),
            source: transfer.source.into(),
            progress,
            sent: bytes(transfer.sent).into(),
            total: bytes(transfer.total).into(),
            speed: if transfer.state == TransferState::Active && transfer.speed > 0 {
                format!("{}/s", bytes(transfer.speed)).into()
            } else {
                "—".into()
            },
            state: tr(app, transfer.state.key()),
            active: transfer.state == TransferState::Active,
            kind: tr(
                app,
                match transfer.kind {
                    TransferKind::Download => "share.transfer_download",
                    TransferKind::Preview => "share.transfer_preview",
                    TransferKind::Upload => "share.transfer_upload",
                },
            ),
        }
    }

    fn bytes(bytes: u64) -> String {
        const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
        let mut value = bytes as f64;
        let mut unit = 0;
        while value >= 1024.0 && unit + 1 < UNITS.len() {
            value /= 1024.0;
            unit += 1;
        }
        if unit == 0 {
            format!("{bytes} B")
        } else {
            format!("{value:.1} {}", UNITS[unit])
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn entry() -> RequestLogEntry {
            RequestLogEntry {
                request_id: "req-test".into(),
                started_at: "2026-12-24T12:00:00.000+08:00".into(),
                method: "GET".into(),
                protocol: "HTTP/1.1".into(),
                target: "/view/docs/report.txt?q=年度报告".into(),
                status: 404,
                outcome: request_log::RequestOutcome::Completed,
                duration_ms: 9,
                source_ip: "192.168.1.8".into(),
                user_agent: "Fixture Agent".into(),
                host: "localhost".into(),
                referer: String::new(),
                accept_language: String::new(),
                range: String::new(),
                request_content_type: String::new(),
                request_content_length: None,
                response_content_type: "text/plain".into(),
                response_content_length: 32,
                share_id: "docs".into(),
                share_path: "report.txt".into(),
                error: "not_found".into(),
                headers: Vec::new(),
            }
        }

        #[test]
        fn log_filters_combine_method_status_and_searched_metadata() {
            let mut config = RuntimeConfig::from_settings(&FileShareSettings::default());
            config.shares.push(model::Share {
                id: "docs".into(),
                name: "项目资料".into(),
                path: std::path::PathBuf::from("unused"),
                kind: SharedPathKind::Directory,
                upload_enabled: false,
                enabled: true,
            });
            let value = entry();
            assert!(log_matches(&value, &config, "GET", "404", "项目资料"));
            assert!(log_matches(
                &value,
                &config,
                "get",
                " 404 ",
                "fixture agent"
            ));
            assert!(!log_matches(&value, &config, "POST", "404", "项目资料"));
            assert!(!log_matches(&value, &config, "GET", "405", "项目资料"));
            assert!(!log_matches(&value, &config, "GET", "404", "不存在"));
            assert!(log_matches(&value, &config, "", "", "年度报告"));
            assert!(log_matches(&value, &config, "*", "*", "年度报告"));

            let mut custom = entry();
            custom.method = "PROPFIND".into();
            custom.status = 418;
            assert!(log_matches(&custom, &config, "propfind", "418", ""));
            assert!(!log_matches(&custom, &config, "GET", "418", ""));
            assert!(!log_matches(&custom, &config, "PROPFIND", "404", ""));

            let mut encoded = entry();
            encoded.target =
                "/view/docs/%E5%B9%B4%E5%BA%A6%E6%8A%A5%E5%91%8A.pdf?name=%E6%9C%80%E7%BB%88"
                    .into();
            assert!(log_matches(&encoded, &config, "", "", "年度报告"));
            assert_eq!(
                display_url(&encoded.target),
                "/view/docs/年度报告.pdf?name=最终"
            );
            assert_eq!(
                display_url(
                    "/api/page?path=%2Fview%2Fdocs%2F%25E9%25A1%25B9%25E7%259B%25AE%25E8%25B5%2584%25E6%2596%2599%2F%3Fq%3Dalpha%2Breport"
                ),
                "/api/page?path=/view/docs/项目资料/?q=alpha report"
            );
            assert_eq!(
                display_url("/view/docs/%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt?q=alpha+report"),
                "/view/docs/报告 一.txt?q=alpha report"
            );
            assert_eq!(
                display_url("/view/docs/100%2520.txt"),
                "/view/docs/100%20.txt"
            );
            assert_eq!(
                display_url("/api/page?path=%2Fview%2Fdocs%2F100%252520.txt"),
                "/api/page?path=/view/docs/100%20.txt"
            );
        }
    }
}

#[cfg(test)]
mod tests {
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
}
