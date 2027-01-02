mod remote;
mod service;

use self::{remote::RemoteResult, service::Options};
use super::Jobs;
use crate::{
    AppWindow, NetworkRow, OpenPort, Tools,
    platform::{self, LocalPort, TerminateError},
    services::{
        config::{LogLevel, OpenPortSettings, PortMode},
        lock_unpoisoned,
    },
    tools::{Issue, model, tr},
};
use slint::{ComponentHandle, SharedString};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const LOCAL_TASK: &str = "open_port.local";
const REMOTE_TASK: &str = "open_port.remote";

// 布尔表限制最坏情况下的查询开销，重叠区间不会重复输出端点
fn parse(text: &str) -> Result<Vec<bool>, Issue> {
    let err = || Issue::new("port.invalid");
    if text.len() > 8192 {
        return Err(Issue::new("tool.limit"));
    }
    let text = text.trim();
    let mut ports = vec![text.is_empty(); 65536];
    if !text.is_empty() {
        let number = |s: &str| {
            let s = s.trim();
            if !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(err());
            }
            s.parse::<u16>().ok().filter(|v| *v > 0).ok_or_else(err)
        };
        for item in text.split([',', '，']) {
            let (lo, hi) = item.split_once('-').unwrap_or((item, item));
            let (lo, hi) = (number(lo)?, number(hi)?);
            if lo > hi {
                return Err(err());
            }
            ports[lo as usize..=hi as usize].fill(true);
        }
    }
    Ok(ports)
}

fn row(app: &AppWindow, id: usize, port: &LocalPort) -> NetworkRow {
    NetworkRow {
        id: id as i32,
        can_close: port.can_terminate(),
        cells: model(vec![
            port.address.port().to_string().into(),
            tr(
                app,
                if port.is_udp() {
                    "port.bound"
                } else {
                    "port.listening"
                },
            ),
            if port.is_udp() { "UDP" } else { "TCP" }.into(),
            super::results::address(port.address).into(),
            port.pid.to_string().into(),
            port.name.as_str().into(),
            port.service.as_str().into(),
            port.description.as_str().into(),
            port.path.as_str().into(),
        ]),
        ..Default::default()
    }
}

fn remote_row(app: &AppWindow, id: usize, result: &RemoteResult, options: Options) -> NetworkRow {
    let mut cells: Vec<SharedString> = vec![
        result.port.to_string().into(),
        tr(app, "port.open"),
        "TCP".into(),
        result.address.to_string().into(),
    ];
    if options.service_type {
        cells.push(result.info.kind.clone().into());
    }
    if options.port_description {
        cells.push(result.info.description().into());
    }
    if options.service_version {
        cells.push(result.info.version.clone().into());
    }
    if options.http_status {
        cells.push(result.info.http_status.clone().into());
    }
    if options.server_header {
        cells.push(result.info.server.clone().into());
    }
    if options.tls_protocol {
        cells.push(result.info.tls_protocol.clone().into());
    }
    if options.http_features {
        cells.push(result.info.http_features.clone().into());
    }
    if options.response_summary {
        cells.push(result.info.summary.clone().into());
    }
    NetworkRow {
        id: id as i32,
        can_close: false,
        cells: model(cells),
        ..Default::default()
    }
}

fn mode(app: &AppWindow) -> PortMode {
    PortMode::from_index(app.global::<OpenPort>().get_mode()).unwrap_or_default()
}

fn options(app: &AppWindow) -> Options {
    let api = app.global::<OpenPort>();
    Options {
        service_type: api.get_service_type(),
        port_description: api.get_port_description(),
        service_version: api.get_service_version(),
        http_status: api.get_http_status(),
        server_header: api.get_server_header(),
        tls_protocol: api.get_tls_protocol(),
        http_features: api.get_http_features(),
        response_summary: api.get_response_summary(),
    }
}

fn header_min_width(text: &str) -> f32 {
    let width: f32 = text
        .chars()
        .map(|ch| match ch {
            ' ' => 3.5,
            ch if ch.is_ascii_uppercase() || ch.is_ascii_digit() => 8.0,
            ch if ch.is_ascii() => 6.5,
            _ => 13.2,
        })
        .sum();
    (width + 20.0).ceil().max(52.0)
}

fn column_header(app: &AppWindow, key: &str) -> SharedString {
    if key == "PID" {
        SharedString::from(key)
    } else {
        tr(app, key)
    }
}

fn push_remote_column(
    app: &AppWindow,
    headers: &mut Vec<SharedString>,
    widths: &mut Vec<f32>,
    minimum: &mut f32,
    key: &str,
) {
    let header = column_header(app, key);
    let min = header_min_width(&header);
    headers.push(header);
    widths.push((min + 1.0) * 1.2);
    *minimum += min + 1.0;
}

fn columns(
    app: &AppWindow,
    mode: PortMode,
    options: Options,
) -> (Vec<SharedString>, Vec<f32>, f32) {
    let mut headers = Vec::new();
    let mut widths = Vec::new();
    let mut minimum = 0.0_f32;
    match mode {
        PortMode::Local => {
            for (key, width) in [
                ("port.number", 72.0),
                ("port.state", 86.0),
                ("port.protocol", 80.0),
                ("port.address", 128.0),
                ("PID", 72.0),
                ("port.process", 142.0),
                ("port.service", 116.0),
                ("port.description", 136.0),
                ("port.path", 128.0),
            ] {
                headers.push(column_header(app, key));
                widths.push(width);
            }
        }
        PortMode::Remote => {
            for key in ["port.number", "port.state", "port.protocol", "port.host"] {
                push_remote_column(app, &mut headers, &mut widths, &mut minimum, key);
            }
            if options.service_type {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.service_type",
                );
            }
            if options.port_description {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.port_description",
                );
            }
            if options.service_version {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.service_version",
                );
            }
            if options.http_status {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.http_status",
                );
            }
            if options.server_header {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.server_header",
                );
            }
            if options.tls_protocol {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.tls_protocol",
                );
            }
            if options.http_features {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.http_features",
                );
            }
            if options.response_summary {
                push_remote_column(
                    app,
                    &mut headers,
                    &mut widths,
                    &mut minimum,
                    "port.response_summary",
                );
            }
        }
    }
    (headers, widths, minimum)
}

fn update_columns(app: &AppWindow) {
    let api = app.global::<OpenPort>();
    let (headers, widths, minimum) = columns(app, mode(app), options(app));
    api.set_headers(model(headers));
    api.set_widths(model(widths));
    api.set_minimum_columns_width(minimum);
}

#[derive(Default)]
struct State {
    owners: Vec<LocalPort>,
    remote: Vec<RemoteResult>,
    remote_completed: usize,
    remote_total: usize,
    local_message: String,
    remote_message: String,
    mode: PortMode,
    local_busy: bool,
    local_closing: bool,
    remote_busy: bool,
}

type Shared = Arc<Mutex<State>>;

fn present(app: &AppWindow, state: &State) {
    let api = app.global::<OpenPort>();
    let current = mode(app);
    let options = options(app);
    api.set_busy(match current {
        PortMode::Local => state.local_busy,
        PortMode::Remote => state.remote_busy,
    });
    api.set_closing(current == PortMode::Local && state.local_closing);
    match current {
        PortMode::Local => {
            let rows = state
                .owners
                .iter()
                .enumerate()
                .map(|(id, port)| row(app, id, port))
                .collect::<Vec<_>>();
            let tcp = state.owners.iter().filter(|port| !port.is_udp()).count();
            api.set_rows(model(rows));
            api.set_tcp(tcp as i32);
            api.set_udp((state.owners.len() - tcp) as i32);
            api.set_completed(0);
            api.set_total(0);
            api.set_message(state.local_message.as_str().into());
        }
        PortMode::Remote => {
            let rows = state
                .remote
                .iter()
                .enumerate()
                .map(|(id, result)| remote_row(app, id, result, options))
                .collect::<Vec<_>>();
            api.set_rows(model(rows));
            api.set_tcp(state.remote.len() as i32);
            api.set_udp(0);
            api.set_completed(state.remote_completed as i32);
            api.set_total(state.remote_total as i32);
            api.set_message(state.remote_message.as_str().into());
        }
    }
}

fn present_progress(app: &AppWindow, state: &State) {
    let api = app.global::<OpenPort>();
    api.set_completed(state.remote_completed as i32);
    api.set_total(state.remote_total as i32);
    api.set_message(state.remote_message.as_str().into());
}

fn reject_remote(app: &AppWindow, jobs: &Jobs, shared: &Shared, key: &'static str) {
    jobs.log(LogLevel::Warn, "port.scan.rejected", &[("reason", key)]);
    let mut state = lock_unpoisoned(shared);
    state.mode = PortMode::Remote;
    state.remote_busy = false;
    state.remote_message = key.into();
    present(app, &state);
}

fn refresh_local(app: &AppWindow, jobs: &Jobs, shared: &Shared, target: Option<LocalPort>) {
    let api = app.global::<OpenPort>();
    if lock_unpoisoned(shared).local_busy {
        return;
    }
    let filter = parse(&api.get_filter());
    let protocol = api.get_protocol();
    api.set_rows(Default::default());
    api.set_tcp(0);
    api.set_udp(0);
    api.set_completed(0);
    api.set_total(0);
    let ports = match filter {
        Ok(ports) => ports,
        Err(e) => {
            jobs.log(LogLevel::Warn, "port.scan.rejected", &[("reason", e.key)]);
            let mut state = lock_unpoisoned(shared);
            state.mode = PortMode::Local;
            state.local_message = e.key.into();
            present(app, &state);
            return;
        }
    };
    {
        let mut state = lock_unpoisoned(shared);
        state.mode = PortMode::Local;
        state.owners = Vec::new();
        state.local_message = if target.is_some() {
            "port.closing"
        } else {
            "port.scanning"
        }
        .into();
        state.local_busy = true;
        state.local_closing = target.is_some();
    }
    api.set_busy(true);
    api.set_closing(target.is_some());
    api.set_message(
        if target.is_some() {
            "port.closing"
        } else {
            "port.scanning"
        }
        .into(),
    );
    let logger = jobs.clone();
    let termination_log = jobs.clone();
    let done_state = shared.clone();
    jobs.run(
        LOCAL_TASK,
        move |token| {
            let outcome = target.map(|owner| {
                let key = match platform::terminate_owner(&owner) {
                    Ok(()) => "port.closed",
                    Err(TerminateError::Changed) => "port.changed",
                    Err(TerminateError::Denied) => "port.denied",
                    Err(TerminateError::Failed) => "port.failed",
                };
                termination_log.log(
                    if key == "port.closed" {
                        LogLevel::Info
                    } else {
                        LogLevel::Warn
                    },
                    "port.termination.completed",
                    &[("status", key)],
                );
                key
            });
            token.check()?;
            let snapshot = platform::local_ports().map(|(mut rows, partial)| {
                rows.retain(|p| {
                    ports[p.address.port() as usize]
                        && match protocol {
                            1 => !p.is_udp(),
                            2 => p.is_udp(),
                            _ => true,
                        }
                });
                (rows, partial)
            });
            Ok((outcome, snapshot))
        },
        move |app, result| {
            let (outcome, snapshot) = match result {
                Ok(value) => value,
                Err(err) => {
                    let mut state = lock_unpoisoned(&done_state);
                    state.local_busy = false;
                    state.local_closing = false;
                    state.local_message = err.key().into();
                    present(app, &state);
                    return;
                }
            };
            if let Some(key) = outcome {
                app.global::<Tools>().invoke_notice(tr(app, key));
            }
            let Ok((ports, partial)) = snapshot else {
                logger.log(
                    LogLevel::Warn,
                    "port.scan.failed",
                    &[("reason", "port.read")],
                );
                let mut state = lock_unpoisoned(&done_state);
                state.local_busy = false;
                state.local_closing = false;
                state.local_message = "port.read".into();
                present(app, &state);
                return;
            };
            let tcp = ports.iter().filter(|p| !p.is_udp()).count();
            let status = if partial {
                "port.partial"
            } else if ports.is_empty() {
                "port.none"
            } else {
                "net.done"
            };
            logger.log(
                if partial {
                    LogLevel::Warn
                } else {
                    LogLevel::Info
                },
                "port.scan.completed",
                &[
                    ("status", status),
                    ("tcp", &tcp.to_string()),
                    ("udp", &(ports.len() - tcp).to_string()),
                    (
                        "protocol",
                        match protocol {
                            1 => "TCP",
                            2 => "UDP",
                            _ => "TCP+UDP",
                        },
                    ),
                ],
            );
            let mut state = lock_unpoisoned(&done_state);
            state.local_busy = false;
            state.local_closing = false;
            state.owners = ports;
            state.local_message = status.into();
            present(app, &state);
        },
    );
}

fn refresh_remote(app: &AppWindow, jobs: &Jobs, shared: &Shared) {
    let api = app.global::<OpenPort>();
    if lock_unpoisoned(shared).remote_busy {
        return;
    }
    let concurrency_text = api.get_concurrency();
    let timeout_text = api.get_timeout();
    let target_text = api.get_target();
    let ports_text = api.get_ports();
    let options = options(app);
    {
        let mut state = lock_unpoisoned(shared);
        state.mode = PortMode::Remote;
        state.remote = Vec::new();
        state.remote_completed = 0;
        state.remote_total = 0;
        state.remote_message = "port.remote_scanning".into();
    }
    api.set_rows(Default::default());
    api.set_tcp(0);
    api.set_udp(0);
    api.set_completed(0);
    api.set_total(0);
    let Ok(concurrency) = concurrency_text.trim().parse::<u16>() else {
        reject_remote(app, jobs, shared, "port.concurrency_error");
        return;
    };
    if !(1..=OpenPortSettings::MAX_CONCURRENCY).contains(&concurrency) {
        reject_remote(app, jobs, shared, "port.concurrency_error");
        return;
    }
    let concurrency = usize::from(concurrency);
    let Ok(timeout_ms) = timeout_text.trim().parse::<u16>() else {
        reject_remote(app, jobs, shared, "port.timeout_error");
        return;
    };
    if !(OpenPortSettings::MIN_TIMEOUT_MS..=OpenPortSettings::MAX_TIMEOUT_MS).contains(&timeout_ms)
    {
        reject_remote(app, jobs, shared, "port.timeout_error");
        return;
    }
    let target = match remote::parse_target(&target_text) {
        Ok(target) => target,
        Err(issue) => {
            reject_remote(app, jobs, shared, issue.key());
            return;
        }
    };
    let ports = match remote::parse_ports(&ports_text) {
        Ok(ports) => ports,
        Err(issue) => {
            reject_remote(app, jobs, shared, issue.key());
            return;
        }
    };
    let fixed = target.fixed_count() as usize;
    if fixed > 0 {
        let probes = match remote::total_probes(fixed, ports.len()) {
            Ok(probes) => probes,
            Err(issue) => {
                reject_remote(app, jobs, shared, issue.key());
                return;
            }
        };
        if !target.has_domains()
            && let Err(issue) = remote::check_budget(probes, concurrency, timeout_ms, options.any())
        {
            reject_remote(app, jobs, shared, issue.key());
            return;
        }
    }
    lock_unpoisoned(shared).remote_busy = true;
    api.set_busy(true);
    api.set_closing(false);
    api.set_message("port.remote_scanning".into());
    let logger = jobs.clone();
    let progress_state = shared.clone();
    let done_state = shared.clone();
    jobs.run_with_timeout(
        REMOTE_TASK,
        remote::JOB_TIMEOUT,
        move |token| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| Issue::new("tool.failed"))?;
            runtime.block_on(async move {
                let addresses = remote::resolve_target(&target, remote::RESOLVE_TIMEOUT).await?;
                let probes = remote::total_probes(addresses.len(), ports.len())?;
                remote::check_budget(probes, concurrency, timeout_ms, options.any())?;
                let tls = if options.any() {
                    service::connector()
                } else {
                    None
                };
                let request = remote::Request {
                    addresses,
                    ports,
                    concurrency,
                    timeout: Duration::from_millis(u64::from(timeout_ms)),
                    options,
                };
                let check_token = token.clone();
                let progress_token = token.clone();
                let results = remote::scan(
                    &request,
                    tls,
                    move || check_token.check(),
                    move |snapshot, completed, total| {
                        let snapshot = snapshot.to_vec();
                        let state = progress_state.clone();
                        progress_token.update(move |app| {
                            let mut state = lock_unpoisoned(&state);
                            let changed = state.remote.len() != snapshot.len();
                            state.remote = snapshot;
                            state.remote_completed = completed;
                            state.remote_total = total;
                            state.remote_message = "port.remote_scanning".into();
                            if mode(app) == PortMode::Remote {
                                if changed {
                                    present(app, &state);
                                } else {
                                    present_progress(app, &state);
                                }
                            }
                        });
                    },
                )
                .await?;
                token.check()?;
                Ok((results, probes))
            })
        },
        move |app, result| {
            let mut state = lock_unpoisoned(&done_state);
            state.remote_busy = false;
            match result {
                Ok((results, total)) => {
                    let open = results.len();
                    state.remote_completed = total;
                    state.remote_total = total;
                    state.remote = results;
                    let status = if open == 0 {
                        "port.remote_none"
                    } else {
                        "net.done"
                    };
                    state.remote_message = status.into();
                    logger.log(
                        LogLevel::Info,
                        "port.scan.completed",
                        &[
                            ("status", status),
                            ("total", &total.to_string()),
                            ("open", &open.to_string()),
                            ("protocol", "TCP"),
                        ],
                    );
                }
                Err(issue) => {
                    let key = issue.key();
                    state.remote_message = key.into();
                    if key != "tool.cancelled" {
                        logger.log(LogLevel::Warn, "port.scan.failed", &[("reason", key)]);
                    }
                }
            }
            present(app, &state);
        },
    );
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let api = app.global::<OpenPort>();
    let shared: Shared = Arc::new(Mutex::new(State::default()));
    {
        let mut state = lock_unpoisoned(&shared);
        state.mode = mode(app);
        update_columns(app);
        present(app, &state);
    }
    let weak = app.as_weak();
    let state = shared.clone();
    api.on_relabel(move || {
        let Some(app) = weak.upgrade() else { return };
        let mut state = lock_unpoisoned(&state);
        state.mode = mode(&app);
        update_columns(&app);
        present(&app, &state);
    });
    let weak = app.as_weak();
    let state = shared.clone();
    api.on_mode_changed(move |new_mode| {
        let Some(app) = weak.upgrade() else { return };
        let Some(new) = PortMode::from_index(new_mode) else {
            return;
        };
        let api = app.global::<OpenPort>();
        let mut state = lock_unpoisoned(&state);
        if state.mode != new {
            state.mode = new;
            api.set_columns_revision(api.get_columns_revision().wrapping_add(1));
        }
        update_columns(&app);
        present(&app, &state);
    });
    let weak = app.as_weak();
    let state = shared.clone();
    api.on_options_changed(move || {
        let Some(app) = weak.upgrade() else { return };
        let mut state = lock_unpoisoned(&state);
        state.mode = mode(&app);
        let api = app.global::<OpenPort>();
        api.set_columns_revision(api.get_columns_revision().wrapping_add(1));
        update_columns(&app);
        present(&app, &state);
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let state = shared.clone();
    api.on_run(move || {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let api = app.global::<OpenPort>();
        if api.get_closing() {
            return;
        }
        if api.get_busy() {
            let current = mode(&app);
            pool.cancel(match current {
                PortMode::Local => LOCAL_TASK,
                PortMode::Remote => REMOTE_TASK,
            });
            let mut state = lock_unpoisoned(&state);
            state.mode = current;
            match current {
                PortMode::Local => {
                    state.local_busy = false;
                    state.local_closing = false;
                    state.local_message = "tool.cancelled".into();
                }
                PortMode::Remote => {
                    state.remote_busy = false;
                    state.remote_message = "tool.cancelled".into();
                }
            }
            present(&app, &state);
        } else {
            match mode(&app) {
                PortMode::Local => refresh_local(&app, &pool, &state, None),
                PortMode::Remote => refresh_remote(&app, &pool, &state),
            }
        }
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let state = shared.clone();
    api.on_clear(move || {
        let Some(app) = weak.upgrade() else { return };
        let api = app.global::<OpenPort>();
        if api.get_closing() {
            return;
        }
        let current = mode(&app);
        let cancelled = api.get_busy();
        if cancelled {
            pool.cancel(match current {
                PortMode::Local => LOCAL_TASK,
                PortMode::Remote => REMOTE_TASK,
            });
        }
        let mut state = lock_unpoisoned(&state);
        state.mode = current;
        match current {
            PortMode::Local => {
                state.local_busy = false;
                state.local_closing = false;
                state.owners = Vec::new();
                state.local_message = if cancelled { "tool.cancelled" } else { "" }.into();
            }
            PortMode::Remote => {
                state.remote_busy = false;
                state.remote = Vec::new();
                state.remote_completed = 0;
                state.remote_total = 0;
                state.remote_message = if cancelled { "tool.cancelled" } else { "" }.into();
            }
        }
        present(&app, &state);
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let state = shared.clone();
    api.on_confirm(move |id| {
        let Some(app) = weak.upgrade() else { return };
        if mode(&app) != PortMode::Local {
            return;
        }
        let target = lock_unpoisoned(&state).owners.get(id as usize).cloned();
        if let Some(owner) = target.filter(LocalPort::can_terminate) {
            refresh_local(&app, &pool, &state, Some(owner));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_all_specific_mixed_repeated_and_invalid() {
        assert!(parse(" ").unwrap()[1..].iter().all(|v| *v));
        let selection = parse("1, 80，443, 8080 - 8082,8081-8083,65535").unwrap();
        assert_eq!(selection.iter().filter(|&&b| b).count(), 8);
        assert!(selection[80] && selection[8083] && !selection[8084]);
        for bad in [
            "+1",
            "65536",
            "1-0",
            "0",
            "5-2",
            "1,,2",
            "80-",
            "localhost",
            "127.0.0.1:80",
            "[::1]",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
