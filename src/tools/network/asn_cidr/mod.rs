mod ripe;
mod routes;

#[cfg(test)]
mod tests;

use crate::{
    AppWindow, AsnCidr, EditorBus, Tools,
    services::{config::LogLevel, lock_unpoisoned},
    tools::{Issue, Jobs, editor, save, tr},
};
use routes::{Summary, analyze};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

const JOB: &str = "asn_cidr";

fn present(ui: &AsnCidr<'_>, summary: Summary, status: &str) {
    ui.set_busy(false);
    ui.set_source(summary.asn.into());
    ui.set_description(summary.description.into());
    ui.set_count_v4(summary.count_v4 as i32);
    ui.set_count_v6(summary.count_v6 as i32);
    ui.set_count_out(summary.count_out as i32);
    ui.set_invalid(summary.invalid as i32);
    ui.set_first_invalid(summary.first_invalid as i32);
    ui.set_ipv4(summary.ipv4.into());
    ui.set_ipv6(summary.ipv6.into());
    ui.set_status_key(status.into());
}

fn finish(app: &AppWindow, jobs: &Jobs, result: Result<Summary, Issue>) {
    let ui = app.global::<AsnCidr>();
    match result {
        Ok(summary) => {
            let empty = summary.ipv4.is_empty() && summary.ipv6.is_empty();
            let key = match (empty, summary.invalid > 0) {
                (true, true) => "asn.no_valid",
                (true, false) => "asn.none",
                (false, true) => "asn.partial",
                (false, false) => "asn.done",
            };
            jobs.log(
                if summary.invalid > 0 {
                    LogLevel::Warn
                } else {
                    LogLevel::Info
                },
                "asn.summary",
                &[
                    ("status", key),
                    ("ipv4", &summary.count_v4.to_string()),
                    ("ipv6", &summary.count_v6.to_string()),
                    ("output_ipv4", &summary.count_out.to_string()),
                    ("invalid", &summary.invalid.to_string()),
                    ("first_invalid", &summary.first_invalid.to_string()),
                ],
            );
            present(&ui, summary, key);
        }
        Err(error) => {
            jobs.log(
                LogLevel::Warn,
                "asn.summary.failed",
                &[("reason", error.key)],
            );
            present(&ui, Summary::default(), error.key);
        }
    }
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<AsnCidr>();
    // 仅保留当次公开查询的路由，调整分组时不再联网
    let current = Arc::new(Mutex::new(None::<Arc<routes::Routes>>));
    let state = current.clone();
    let worker = jobs.clone();
    let weak = app.as_weak();
    ui.on_query(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<AsnCidr>();
        if ui.get_busy() || !ui.get_input().is_empty() {
            return;
        }
        let asn = ui.get_asn().to_string();
        let large = ui.get_large();
        let state = state.clone();
        let logger = worker.clone();
        ui.set_busy(true);
        worker.run(
            JOB,
            move |token| {
                let routes = ripe::query(&asn, &token)?;
                let result = routes.summarize(large, &|| token.check());
                Ok((routes, result))
            },
            move |app, result| {
                let report = match result {
                    Ok((routes, result)) => {
                        *lock_unpoisoned(&state) = Some(Arc::new(routes));
                        result
                    }
                    Err(issue) => {
                        *lock_unpoisoned(&state) = None;
                        Err(issue)
                    }
                };
                finish(app, &logger, report);
            },
        );
    });
    let queue = Arc::new(jobs.clone());
    let receiver = Arc::downgrade(&queue);
    jobs.on_files(JOB, move |app, files| {
        let Some(queue) = receiver.upgrade() else {
            return;
        };
        if let [path] = files.as_slice() {
            editor::drop_file(app, &queue, JOB, path.clone());
        } else {
            Issue::new("tool.single").show(app);
        }
    });
    let weak = app.as_weak();
    let state = current.clone();
    ui.on_run(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<AsnCidr>();
        let input = ui.get_input().to_string();
        let asn = ui.get_asn().to_string();
        let large = ui.get_large();
        let saved = lock_unpoisoned(&state).clone();
        if input.is_empty() && saved.is_none() && !asn.is_empty() {
            return;
        }
        ui.set_busy(true);
        let logger = queue.clone();
        queue.run(
            JOB,
            move |token| {
                if input.is_empty()
                    && let Some(saved) = saved
                {
                    return saved.summarize(large, &|| token.check());
                }
                analyze(&input, &asn, large, || token.check())
            },
            move |app, result| finish(app, &logger, result),
        );
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_reset(move |stop| {
        let Some(app) = weak.upgrade() else { return };
        queue.cancel(JOB);
        app.global::<EditorBus>().invoke_invalidate(JOB.into(), 0);
        let ui = app.global::<AsnCidr>();
        if stop {
            ui.set_busy(false);
            ui.set_status_key("tool.cancelled".into());
        } else {
            *lock_unpoisoned(&current) = None;
            present(&ui, Summary::default(), "asn.ready");
        }
    });
    let weak = app.as_weak();
    let queue = jobs.clone();
    ui.on_export(move |ipv6| {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<AsnCidr>();
        let (name, text) = if ipv6 {
            ("asn_cidr_ipv6.txt", ui.get_ipv6())
        } else {
            ("asn_cidr_ipv4.txt", ui.get_ipv4())
        };
        if text.is_empty() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr(&app, "asn.export").as_str())
            .set_file_name(name)
            .add_filter("TXT", &["txt"])
            .save_file()
        else {
            return;
        };
        let text = text.to_string();
        queue.run(
            name,
            move |token| {
                token.check()?;
                save(&path, text.as_bytes())
            },
            |app, result| match result {
                Ok(()) => app.global::<Tools>().invoke_notice(tr(app, "editor.saved")),
                Err(issue) => issue.show(app),
            },
        );
    });
}
