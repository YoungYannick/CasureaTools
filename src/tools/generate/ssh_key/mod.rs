mod archive;
mod core;
mod files;

use self::core::{Algorithm, KeyPair};
use crate::services::config::LogLevel;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, Jobs, tr};
use crate::{AppWindow, SshKey, Tools};
use slint::ComponentHandle;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use zeroize::Zeroizing;

const JOB: &str = "ssh-key";
static NEXT_EXPORT: AtomicU64 = AtomicU64::new(0);

type Session = Arc<Mutex<Option<KeyPair>>>;

fn passphrase(ui: &SshKey) -> Result<Zeroizing<String>, Issue> {
    let value = Zeroizing::new(ui.get_passphrase().to_string());
    if value.len() > 1024 || ui.get_confirmation().len() > 1024 {
        return Err(Issue::new("ssh.passphrase_limit"));
    }
    if value.as_str() != ui.get_confirmation().as_str() {
        return Err(Issue::new("ssh.mismatch"));
    }
    Ok(value)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportKind {
    Public,
    Private,
    Archive,
}

impl ExportKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Public => "pub",
            Self::Private => "pem",
            Self::Archive => "zip",
        }
    }

    fn filename(self, algorithm: Algorithm) -> String {
        format!("{}.{}", algorithm.filename(), self.extension())
    }
}

fn export(app: &AppWindow, jobs: &Jobs, session: &Session, kind: ExportKind) {
    let (algorithm, contents, public) = {
        let stored = lock_unpoisoned(session);
        let Some(pair) = stored.as_ref() else { return };
        let contents = if kind == ExportKind::Public {
            Zeroizing::new(format!("{}\n", pair.public_key))
        } else {
            pair.private_key.clone()
        };
        let public = (kind == ExportKind::Archive).then(|| pair.public_key.clone());
        (pair.algorithm, contents, public)
    };
    let title = tr(
        app,
        match kind {
            ExportKind::Archive => "ssh.export_archive",
            ExportKind::Public | ExportKind::Private => "ssh.export_key",
        },
    );
    let Some(path) = rfd::FileDialog::new()
        .set_title(title.as_str())
        .set_file_name(kind.filename(algorithm))
        .add_filter(kind.extension().to_uppercase(), &[kind.extension()])
        .save_file()
    else {
        return;
    };
    app.global::<SshKey>().set_error(Default::default());
    let job = format!(
        "ssh-key-export:{}",
        NEXT_EXPORT.fetch_add(1, Ordering::Relaxed)
    );
    jobs.run(
        &job,
        move |token| {
            if let Some(public) = public {
                let bytes = archive::encode(algorithm, &public, &contents, || token.check())?;
                files::save(&path, &bytes, true, || token.check())
            } else {
                files::save(
                    &path,
                    contents.as_bytes(),
                    kind == ExportKind::Private,
                    || token.check(),
                )
            }
        },
        |app, result| match result {
            Ok(()) => app
                .global::<Tools>()
                .invoke_notice(crate::tools::tr(app, "ssh.saved")),
            Err(issue) => app.global::<SshKey>().set_error(issue.text(app)),
        },
    );
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let session: Session = Default::default();
    let ui = app.global::<SshKey>();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_changed(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<SshKey>();
            ui.set_busy(false);
            ui.set_stale(ui.get_has_result());
            ui.set_error(Default::default());
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_cancel(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<SshKey>();
            ui.set_busy(false);
            ui.set_stale(ui.get_has_result());
            ui.set_error(Issue::new("tool.cancelled").text(&app));
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_clear(move || {
        worker.cancel(JOB);
        lock_unpoisoned(&stored).take();
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<SshKey>();
            ui.set_busy(false);
            ui.set_has_result(false);
            ui.set_stale(false);
            ui.set_private_shown(false);
            ui.set_passphrase_shown(false);
            ui.set_private_key(Default::default());
            ui.set_public_key(Default::default());
            ui.set_passphrase(Default::default());
            ui.set_confirmation(Default::default());
            ui.set_comment(Default::default());
            ui.set_error(Default::default());
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    ui.on_reveal_private(move || {
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<SshKey>();
            let stored = lock_unpoisoned(&stored);
            ui.set_private_key(if ui.get_private_shown() {
                stored
                    .as_ref()
                    .map(|pair| pair.private_key.as_str().into())
                    .unwrap_or_default()
            } else {
                Default::default()
            });
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    ui.on_copy_private(move || {
        if let Some(app) = weak.upgrade()
            && let Some(pair) = lock_unpoisoned(&stored).as_ref()
        {
            app.invoke_copy(pair.private_key.as_str().into());
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_export_public(move || {
        if let Some(app) = weak.upgrade() {
            export(&app, &worker, &stored, ExportKind::Public);
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_export_private(move || {
        if let Some(app) = weak.upgrade() {
            export(&app, &worker, &stored, ExportKind::Private);
        }
    });
    let stored = session.clone();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_export_archive(move || {
        if let Some(app) = weak.upgrade() {
            export(&app, &worker, &stored, ExportKind::Archive);
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_generate(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<SshKey>();
        worker.cancel(JOB);
        ui.set_busy(false);
        ui.set_stale(ui.get_has_result());
        ui.set_error(Default::default());
        let parameter = if ui.get_algorithm() == 1 {
            ui.get_curve()
        } else {
            ui.get_bits()
        };
        let options = Algorithm::from_ui(ui.get_algorithm(), parameter)
            .and_then(|algorithm| passphrase(&ui).map(|passphrase| (algorithm, passphrase)));
        let (algorithm, passphrase) = match options {
            Ok(options) => options,
            Err(issue) => {
                worker.log(
                    LogLevel::Warn,
                    "ssh.generate.rejected",
                    &[("reason", issue.key())],
                );
                ui.set_error(issue.text(&app));
                return;
            }
        };
        let comment = ui.get_comment().to_string();
        let stored = session.clone();
        ui.set_busy(true);
        worker.run(
            JOB,
            move |token| core::generate(algorithm, &comment, &passphrase, || token.check()),
            move |app, result| {
                let ui = app.global::<SshKey>();
                ui.set_busy(false);
                match result {
                    Ok(pair) => {
                        ui.set_private_shown(false);
                        ui.set_private_key(Default::default());
                        ui.set_public_key(pair.public_key.as_str().into());
                        *lock_unpoisoned(&stored) = Some(pair);
                        ui.set_has_result(true);
                        ui.set_stale(false);
                    }
                    Err(issue) => ui.set_error(issue.text(app)),
                }
            },
        );
    });
}

pub(crate) fn self_check() -> Result<(), Issue> {
    core::self_check()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_have_the_expected_extensions() {
        for (algorithm, stem) in [
            (Algorithm::Ed25519, "id_ed25519"),
            (Algorithm::Ecdsa256, "id_ecdsa"),
            (Algorithm::Rsa2048, "id_rsa"),
        ] {
            assert_eq!(
                ExportKind::Public.filename(algorithm),
                format!("{stem}.pub")
            );
            assert_eq!(
                ExportKind::Private.filename(algorithm),
                format!("{stem}.pem")
            );
            assert_eq!(
                ExportKind::Archive.filename(algorithm),
                format!("{stem}.zip")
            );
        }
    }
}
