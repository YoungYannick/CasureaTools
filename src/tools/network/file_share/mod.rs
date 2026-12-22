mod activity;
mod model;
pub(crate) mod path;
mod server;

pub use self::model::ServiceStatus;
use self::{
    activity::Activity,
    model::{Endpoint, RuntimeConfig, TransferKind, TransferState, TransferView},
};
use crate::{
    AppWindow, FileShare, ShareEndpoint, ShareEndpointRow, ShareRow, ShareTransfer,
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
    match commit_editor(controller, &editor, name, upload_enabled) {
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
) -> Result<EditOutcome, &'static str> {
    if !valid_name(name) {
        return Err("share.edit_error_name");
    }
    let Some(share) = controller.lock().config.share(&editor.id).cloned() else {
        return Ok(EditOutcome::Missing);
    };
    let path_changed = editor.path != share.path || editor.kind != share.kind;
    let next_upload = !path_changed && share.upload_enabled == upload_enabled;
    if !path_changed && share.name == name && next_upload {
        return Ok(EditOutcome::Unchanged);
    }
    let saved = controller.mutate(|config| {
        if let Some(share) = config.shares.iter_mut().find(|share| share.id == editor.id) {
            share.name = name.to_owned();
            share.path = editor.path.clone();
            share.kind = editor.kind;
            share.upload_enabled =
                editor.kind == SharedPathKind::Directory && !path_changed && upload_enabled;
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

    fn sync<T: Clone + PartialEq + 'static>(current: ModelRc<T>, items: Vec<T>) -> ModelRc<T> {
        if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>()
            && model.row_count() == items.len()
        {
            for (index, item) in items.into_iter().enumerate() {
                if model.row_data(index).as_ref() != Some(&item) {
                    model.set_row_data(index, item);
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
                            available,
                            status: if available {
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
            jobs: None,
            paths: Some(paths.clone()),
        };
        let editor = ShareEditor {
            id: "docs".into(),
            path: replacement.clone(),
            kind: SharedPathKind::Directory,
        };

        assert_eq!(
            commit_editor(&controller, &editor, "新名称", true),
            Ok(EditOutcome::Saved { path_changed: true })
        );
        let saved = file_share_store::load(&paths).unwrap().0;
        assert_eq!(saved.shares[0].name, "新名称");
        assert_eq!(saved.shares[0].path, replacement.to_string_lossy());
        assert!(!saved.shares[0].upload_enabled);
        assert_eq!(
            commit_editor(&controller, &editor, "新名称", false),
            Ok(EditOutcome::Unchanged)
        );
        assert_eq!(
            commit_editor(&controller, &editor, "无效\n名称", false),
            Err("share.edit_error_name")
        );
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
