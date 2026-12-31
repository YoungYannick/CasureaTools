mod digest;

use crate::services::config::LogLevel;
use crate::services::lock_unpoisoned;
use crate::tools::{Issue, Jobs, encode, model, tr};
use crate::{AppWindow, DigestRow, EditorBus, HashTool, Tools};
use base64::{Engine, engine::general_purpose::STANDARD};
use digest::{ALGORITHMS, Digests};
use slint::{ComponentHandle, Model};
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const JOB: &str = "hash";
const MAX_FILES: usize = 256;
const MAX_KEY: usize = 1024 * 1024;

enum Source {
    Text(String, i32),
    Files(Vec<PathBuf>),
}

impl Source {
    fn compute(
        self,
        key: Option<&[u8]>,
        mut progress: impl FnMut(usize) -> Result<(), Issue>,
    ) -> Result<Vec<Option<Digests>>, Issue> {
        match self {
            Self::Text(text, encoding) => {
                if text.len() > crate::tools::TEXT_LIMIT {
                    return Err(Issue::new("tool.limit"));
                }
                let bytes = encode(&text, encoding)?;
                Ok(vec![digest::compute(&bytes[..], key, || progress(0))?])
            }
            Self::Files(paths) => {
                if paths.is_empty() {
                    return Err(Issue::new("hash.no_files"));
                }
                paths
                    .into_iter()
                    .enumerate()
                    .map(|(index, path)| {
                        progress(index)?;
                        if !path.is_file() {
                            return Ok(None);
                        }
                        match File::open(path) {
                            Ok(file) => digest::compute(file, key, || progress(index)),
                            Err(_) => Ok(None),
                        }
                    })
                    .collect()
            }
        }
    }
}

type Paths = Arc<Mutex<Vec<PathBuf>>>;

fn set_files(app: &AppWindow, jobs: &Jobs, paths: &Paths, selected: Vec<PathBuf>) {
    let ui = app.global::<HashTool>();
    ui.invoke_reset();
    if selected.len() > MAX_FILES {
        jobs.log(
            LogLevel::Warn,
            "hash.files.rejected",
            &[
                ("reason", "hash.too_many"),
                ("count", &selected.len().to_string()),
                ("limit", &MAX_FILES.to_string()),
            ],
        );
        ui.set_error(Issue::new("hash.too_many").with("max", MAX_FILES).text(app));
        return;
    }
    ui.set_file_mode(true);
    ui.set_file_index(0);
    ui.set_files(model(
        selected
            .iter()
            .map(|p| p.display().to_string().into())
            .collect(),
    ));
    *lock_unpoisoned(paths) = selected;
    ui.invoke_run();
}

fn present(app: &AppWindow, digests: Vec<Option<Digests>>) {
    let ui = app.global::<HashTool>();
    let mut rows = Vec::with_capacity(digests.len() * ALGORITHMS.len());
    let mut failures = 0;
    for (index, data) in digests.into_iter().enumerate() {
        if data.is_none() {
            failures += 1;
        }
        for (i, algorithm) in ALGORITHMS.iter().enumerate() {
            let mut row = DigestRow {
                source: index as i32,
                algorithm: (*algorithm).into(),
                ..Default::default()
            };
            if let Some(values) = &data {
                row.hex = digest::hex(&values[i]).into();
                row.upper = row.hex.to_ascii_uppercase().into();
                row.base64 = STANDARD.encode(&values[i]).into();
            }
            rows.push(row);
        }
    }
    ui.set_failures(failures);
    ui.set_rows(model(rows));
}

fn copy_all(app: &AppWindow) {
    let ui = app.global::<HashTool>();
    if ui.get_pending() || ui.get_rows().row_count() == 0 {
        return;
    }
    let mut lines = Vec::new();
    for (index, row) in ui.get_rows().iter().enumerate() {
        if index.is_multiple_of(ALGORITHMS.len()) && ui.get_file_mode() {
            if let Some(path) = ui.get_files().row_data(row.source as usize) {
                lines.push(path.to_string());
            }
            if row.hex.is_empty() {
                lines.push(tr(app, "hash.read_error").to_string());
            }
        }
        if row.hex.is_empty() {
            continue;
        }
        let value = match ui.get_output() {
            1 => row.upper,
            2 => row.base64,
            _ => row.hex,
        };
        let prefix = if ui.get_hmac() { "HMAC-" } else { "" };
        lines.push(format!("{prefix}{}\t{value}", row.algorithm));
    }
    app.invoke_copy(lines.join("\n").into());
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<HashTool>();
    let paths = Paths::default();
    let dropped = paths.clone();
    let drop_jobs = jobs.clone();
    jobs.on_files(JOB, move |app, files| {
        set_files(app, &drop_jobs, &dropped, files)
    });
    let selected = paths.clone();
    let pick_jobs = jobs.clone();
    let weak = app.as_weak();
    ui.on_pick(move || {
        if let Some(app) = weak.upgrade()
            && let Some(files) = rfd::FileDialog::new()
                .set_title(tr(&app, "tool.open").as_str())
                .pick_files()
        {
            set_files(&app, &pick_jobs, &selected, files);
        }
    });
    ui.set_algorithms(model(ALGORITHMS.into_iter().map(Into::into).collect()));
    ui.on_verify(|expected, algorithm, base64, actual| {
        digest::check_value(&expected, algorithm, base64, &actual).into()
    });
    let weak = app.as_weak();
    ui.on_copy_all(move || {
        if let Some(app) = weak.upgrade() {
            copy_all(&app);
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_prepare(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<HashTool>();
        app.global::<EditorBus>()
            .invoke_invalidate(ui.get_editor_slot(), ui.get_encoding());
        if ui.get_busy() {
            worker.cancel(JOB);
        }
        ui.set_pending(true);
        ui.set_busy(false);
        ui.set_done(0);
    });
    let weak = app.as_weak();
    ui.on_reset(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<HashTool>();
        ui.invoke_prepare();
        ui.set_pending(false);
        ui.set_failures(0);
        ui.set_rows(Default::default());
        ui.set_error(Default::default());
    });
    let cleared = paths.clone();
    let weak = app.as_weak();
    ui.on_clear(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<HashTool>();
        ui.invoke_reset();
        lock_unpoisoned(&cleared).clear();
        ui.set_files(Default::default());
        ui.set_file_index(0);
        ui.set_text(Default::default());
        ui.set_expected(Default::default());
        ui.set_key(Default::default());
    });
    let weak = app.as_weak();
    let jobs = jobs.clone();
    ui.on_run(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<HashTool>();
        ui.invoke_prepare();
        let file_mode = ui.get_file_mode();
        let source = if file_mode {
            Source::Files(lock_unpoisoned(&paths).clone())
        } else {
            Source::Text(ui.get_text().into(), ui.get_encoding())
        };
        let key = ui
            .get_hmac()
            .then(|| zeroize::Zeroizing::new(ui.get_key().to_string()));
        ui.set_busy(true);
        let logger = jobs.clone();
        jobs.run(
            JOB,
            move |token| {
                if key.as_ref().is_some_and(|s| s.len() > MAX_KEY) {
                    return Err(Issue::new("tool.limit"));
                }
                let mut last_update = Instant::now();
                source.compute(key.as_ref().map(|s| s.as_bytes()), |index| {
                    token.check()?;
                    if last_update.elapsed() > Duration::from_millis(100) {
                        last_update = Instant::now();
                        token.update(move |app| app.global::<HashTool>().set_done(index as i32));
                    }
                    Ok(())
                })
            },
            move |app, result| {
                let ui = app.global::<HashTool>();
                ui.set_busy(false);
                ui.set_pending(false);
                ui.set_error(Default::default());
                match result {
                    Ok(digests) => {
                        if file_mode {
                            let failed = digests.iter().filter(|value| value.is_none()).count();
                            logger.log(
                                if failed == 0 {
                                    LogLevel::Info
                                } else {
                                    LogLevel::Warn
                                },
                                "hash.files.completed",
                                &[
                                    ("total", &digests.len().to_string()),
                                    ("failed", &failed.to_string()),
                                    ("reason", if failed == 0 { "" } else { "hash.read_error" }),
                                ],
                            );
                        }
                        present(app, digests);
                    }
                    Err(error) => {
                        ui.set_rows(Default::default());
                        ui.set_failures(0);
                        ui.set_error(error.text(app));
                    }
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_valid_files_after_missing_item_and_cancels_during_streaming() {
        let dir = crate::services::path_service::test_dir();
        let path = dir.path().join("test");
        std::fs::write(&path, [0xff; 300_000]).unwrap();
        let source = Source::Files(vec![dir.path().join("missing"), path.clone()]);
        let out = source.compute(None, |_| Ok(())).ok().unwrap();
        assert!(out[0].is_none());
        assert!(out[1].is_some());
        for key in [None, Some(b"test".as_slice())] {
            let file = Source::Files(vec![path.clone()])
                .compute(key, |_| Ok(()))
                .unwrap();
            let memory = digest::compute(&vec![0xff; 300_000][..], key, || Ok(())).unwrap();
            assert_eq!(file[0], memory);
        }
        let mut checks = 0;
        let cancelled = Source::Files(vec![path]).compute(None, |_| {
            checks += 1;
            if checks == 3 {
                Err(Issue::new("tool.stop"))
            } else {
                Ok(())
            }
        });
        assert!(cancelled.is_err());
    }
}
