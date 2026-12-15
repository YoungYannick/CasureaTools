mod check;
mod config;

use self::{
    check::Outcome,
    config::{Endpoint, Entry},
};
use crate::{
    AppWindow, EditorBus, NetworkRow, ProxyCheck, Tools,
    services::jobs::Token,
    tools::{Issue, Jobs, editor, model},
};
use slint::{ComponentHandle, Model};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{task::JoinSet, time::timeout};

const JOB: &str = "proxy_check";

struct Record {
    entry: Entry,
    result: Option<Outcome>,
}

impl Record {
    fn row(&self, id: usize) -> NetworkRow {
        let (protocol, host, port, username, password, status, ping, tcp, reason) =
            match (&self.entry.endpoint, &self.result) {
                (Err(reason), _) => (
                    "",
                    "",
                    "",
                    "",
                    "",
                    "@proxy.invalid",
                    String::new(),
                    String::new(),
                    *reason,
                ),
                (Ok(ep), result) => {
                    let status = match result {
                        None => "@proxy.pending",
                        Some(result) if result.reason.is_empty() => "@proxy.ok",
                        Some(_) => "@proxy.failed",
                    };
                    let ping = result
                        .as_ref()
                        .and_then(|result| result.ping_ms)
                        .map(|value| format!("{value:.2}"))
                        .unwrap_or_default();
                    let tcp = result
                        .as_ref()
                        .and_then(|result| result.tcp_ms)
                        .map(|value| format!("{value:.2}"))
                        .unwrap_or_default();
                    let reason = result
                        .as_ref()
                        .map(|result| result.reason.as_str())
                        .unwrap_or("");
                    let protocol = result
                        .as_ref()
                        .and_then(|result| result.protocol)
                        .unwrap_or(ep.protocol);
                    (
                        protocol,
                        ep.host(),
                        ep.port(),
                        ep.username.as_str(),
                        ep.password.as_str(),
                        status,
                        ping,
                        tcp,
                        reason,
                    )
                }
            };
        NetworkRow {
            id: id as i32,
            cells: model(vec![
                self.entry.line.to_string().into(),
                protocol.into(),
                host.into(),
                port.into(),
                username.into(),
                password.into(),
                status.into(),
                ping.into(),
                tcp.into(),
                reason.into(),
            ]),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct State {
    records: Vec<Record>,
    completed: i32,
    failed: i32,
}

fn rows_and_counts(records: &[Record]) -> (Vec<NetworkRow>, i32, i32, i32) {
    let mut ok = 0;
    let mut failed = 0;
    let mut invalid = 0;
    let mut rows = Vec::with_capacity(records.len());
    for (id, record) in records.iter().enumerate() {
        if record.entry.endpoint.is_err() {
            invalid += 1;
            continue;
        }
        if let Some(outcome) = &record.result {
            if outcome.reason.is_empty() {
                ok += 1;
            } else {
                failed += 1;
            }
        }
        rows.push(record.row(id));
    }
    (rows, ok, failed, invalid)
}

fn present(app: &AppWindow, state: &State) {
    let ui = app.global::<ProxyCheck>();
    ui.set_completed(state.completed);
    let (rows, ok, failed, invalid) = rows_and_counts(&state.records);
    ui.set_ok(ok);
    ui.set_failed(failed);
    ui.set_invalid(invalid);
    ui.set_rows(model(rows));
}

// 每次只补足空出的并发名额，取消时丢弃整个任务集并关闭尚未完成的连接
async fn batch(
    targets: Vec<(usize, Endpoint)>,
    limit: usize,
    state: Arc<Mutex<State>>,
    token: Token,
) -> Result<(), Issue> {
    let mut queue = targets.into_iter();
    let mut running = JoinSet::new();
    let interval = Duration::from_millis(80);
    let mut refresh = Instant::now();
    let mut dirty = false;
    loop {
        token.check()?;
        while running.len() < limit
            && let Some((id, endpoint)) = queue.next()
        {
            token.check()?;
            running.spawn(async move { (id, check::diagnose(&endpoint).await) });
        }
        if running.is_empty() {
            return Ok(());
        }
        if dirty && refresh.elapsed() >= interval {
            let state = state.clone();
            token.update(move |app| present(app, &state.lock().unwrap()));
            refresh = Instant::now();
            dirty = false;
        }
        if let Ok(Some(done)) = timeout(interval, running.join_next()).await {
            let (id, outcome) = done.map_err(|_| Issue::new("tool.failed"))?;
            let mut state = state.lock().unwrap();
            // 与停止和重新解析共用同一把锁，旧任务不得写入新列表
            token.check()?;
            state.completed += 1;
            state.failed += i32::from(!outcome.reason.is_empty());
            state.records[id].result = Some(outcome);
            dirty = true;
        }
    }
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<ProxyCheck>();
    ui.set_site(check::SITE.into());
    let state = Arc::new(Mutex::new(State::default()));
    let worker = Arc::new(jobs.clone());
    let reads = Arc::downgrade(&worker);
    jobs.on_files(JOB, move |app, files| {
        let Some(reads) = reads.upgrade() else { return };
        if let [file] = files.as_slice() {
            editor::drop_file(app, &reads, JOB, file.clone());
        } else {
            Issue::new("tool.single").show(app);
        }
    });
    let weak = app.as_weak();
    let stored = state.clone();
    ui.on_reset(move || {
        let Some(app) = weak.upgrade() else { return };
        worker.cancel(JOB);
        app.global::<EditorBus>().invoke_invalidate(JOB.into(), 0);
        let ui = app.global::<ProxyCheck>();
        ui.set_busy(false);
        ui.set_message(Default::default());
        ui.set_total(0);
        let mut state = stored.lock().unwrap();
        *state = State::default();
        present(&app, &state);
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    let stored = state.clone();
    ui.on_stop(move || {
        let Some(app) = weak.upgrade() else { return };
        worker.cancel(JOB);
        let ui = app.global::<ProxyCheck>();
        ui.set_busy(false);
        present(&app, &stored.lock().unwrap());
        ui.set_message("tool.cancelled".into());
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    let stored = state.clone();
    ui.on_parse(move || {
        let Some(app) = weak.upgrade() else { return };
        let ui = app.global::<ProxyCheck>();
        ui.invoke_reset();
        let text = ui.get_text().to_string();
        ui.set_busy(true);
        ui.set_message("proxy.parsing".into());
        let stored = stored.clone();
        worker.run(
            JOB,
            move |token| config::parse(&text, || token.check()),
            move |app, result| {
                let ui = app.global::<ProxyCheck>();
                ui.set_busy(false);
                match result {
                    Err(issue) => ui.set_message(issue.key.into()),
                    Ok(entries) => {
                        let records = entries
                            .into_iter()
                            .map(|entry| Record {
                                entry,
                                result: None,
                            })
                            .collect::<Vec<_>>();
                        let mut state = stored.lock().unwrap();
                        state.records = records;
                        present(app, &state);
                        let message = if ui.get_invalid() as usize == state.records.len() {
                            "proxy.none"
                        } else {
                            "proxy.ready"
                        };
                        ui.set_message(message.into());
                    }
                }
            },
        );
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    let stored = state.clone();
    ui.on_check(move |ids| {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let ui = app.global::<ProxyCheck>();
        if ui.get_busy() {
            return;
        }
        let Ok(limit @ 1..=256) = ui.get_concurrency().trim().parse::<usize>() else {
            ui.set_message("proxy.concurrency_error".into());
            return;
        };
        let mut current = stored.lock().unwrap();
        let selected: HashSet<_> = ids.iter().collect();
        // 选中项使用稳定的行标识，检测全部不受搜索和排序影响
        let mut targets = Vec::new();
        for (id, record) in current.records.iter_mut().enumerate() {
            if (selected.is_empty() || selected.contains(&(id as i32)))
                && let Ok(endpoint) = &record.entry.endpoint
            {
                record.result = None;
                targets.push((id, endpoint.clone()));
            }
        }
        if targets.is_empty() {
            ui.set_message("proxy.select".into());
            return;
        }
        current.completed = 0;
        current.failed = 0;
        ui.set_total(targets.len() as i32);
        present(&app, &current);
        drop(current);
        ui.set_busy(true);
        ui.set_message("proxy.checking".into());
        let work = stored.clone();
        let results = stored.clone();
        let rounds = targets.len().div_ceil(limit) as u32;
        let budget =
            (check::TIMEOUT * 4 + Duration::from_secs(5)) * rounds + Duration::from_secs(30);
        worker.run_with_timeout(
            JOB,
            budget,
            move |token| {
                tokio::runtime::Handle::current().block_on(batch(targets, limit, work, token))
            },
            move |app, result| {
                let ui = app.global::<ProxyCheck>();
                ui.set_busy(false);
                let current = results.lock().unwrap();
                present(app, &current);
                let message = match result {
                    Err(issue) => issue.key,
                    Ok(()) if current.failed == 0 => "net.done",
                    Ok(()) if current.failed == current.completed => "proxy.all_failed",
                    Ok(()) => "proxy.partial",
                };
                ui.set_message(message.into());
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_row_exposes_proxy_credentials_and_split_address() {
        let valid = Record {
            entry: Entry {
                line: 3,
                endpoint: Ok(Endpoint {
                    protocol: "HTTP",
                    candidates: vec!["HTTP"],
                    address: "proxy.test:8080".into(),
                    username: "name".into(),
                    password: "key".into(),
                }),
            },
            result: None,
        };
        let invalid = Record {
            entry: Entry {
                line: 4,
                endpoint: Err("@proxy.format"),
            },
            result: None,
        };
        let (rows, ok, failed, invalid_count) = rows_and_counts(&[valid, invalid]);
        assert_eq!((rows.len(), ok, failed, invalid_count), (1, 0, 0, 1));
        let row = rows.into_iter().next().unwrap();
        let cell = |index| row.cells.row_data(index).unwrap();

        assert_eq!(row.cells.row_count(), 10);
        assert_eq!(cell(2), "proxy.test");
        assert_eq!(cell(3), "8080");
        assert_eq!(cell(4), "name");
        assert_eq!(cell(5), "key");
        assert_eq!(cell(6), "@proxy.pending");
        assert!(cell(7).is_empty() && cell(8).is_empty());
    }
}
