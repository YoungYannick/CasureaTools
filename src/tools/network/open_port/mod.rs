use super::Jobs;
use crate::{
    AppWindow, NetworkRow, OpenPort, Tools,
    platform::{self, LocalPort, TerminateError},
    services::{config::LogLevel, lock_unpoisoned},
    tools::{Issue, model, tr},
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

const TASK: &str = "open_port";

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

type Owners = Arc<Mutex<Vec<LocalPort>>>;

fn refresh(app: &AppWindow, jobs: &Jobs, owners: &Owners, target: Option<LocalPort>) {
    let api = app.global::<OpenPort>();
    if api.get_busy() {
        return;
    }
    let filter = parse(&api.get_filter());
    let protocol = api.get_protocol();
    let owners = owners.clone();
    api.set_rows(Default::default());
    api.set_tcp(0);
    api.set_udp(0);
    *lock_unpoisoned(&owners) = Vec::new();
    let ports = match filter {
        Ok(ports) => ports,
        Err(e) => {
            jobs.log(LogLevel::Warn, "port.scan.rejected", &[("reason", e.key)]);
            api.set_message(e.key.into());
            return;
        }
    };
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
    jobs.run(
        TASK,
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
            let api = app.global::<OpenPort>();
            api.set_busy(false);
            api.set_closing(false);
            let (outcome, snapshot) = match result {
                Ok(value) => value,
                Err(err) => {
                    api.set_message(err.key.into());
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
                api.set_message("port.read".into());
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
            api.set_tcp(tcp as i32);
            api.set_udp((ports.len() - tcp) as i32);
            api.set_message(status.into());
            api.set_rows(model(
                ports
                    .iter()
                    .enumerate()
                    .map(|(id, p)| row(app, id, p))
                    .collect(),
            ));
            *lock_unpoisoned(&owners) = ports;
        },
    );
}

pub(super) fn install(app: &AppWindow, jobs: &Jobs) {
    let api = app.global::<OpenPort>();
    let owners = Owners::default();
    let weak = app.as_weak();
    let state = owners.clone();
    api.on_relabel(move || {
        let Some(app) = weak.upgrade() else { return };
        let ports = lock_unpoisoned(&state).clone();
        let api = app.global::<OpenPort>();
        api.set_rows(model(
            ports
                .iter()
                .enumerate()
                .map(|(id, p)| row(&app, id, p))
                .collect(),
        ));
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let state = owners.clone();
    api.on_run(move || {
        let Some(app) = weak.upgrade() else { return };
        app.global::<Tools>().invoke_settings();
        let api = app.global::<OpenPort>();
        if api.get_closing() {
            return;
        }
        if api.get_busy() {
            pool.cancel(TASK);
            api.set_busy(false);
            api.set_message("tool.cancelled".into());
        } else {
            refresh(&app, &pool, &state, None);
        }
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    let state = owners.clone();
    api.on_clear(move || {
        let Some(app) = weak.upgrade() else { return };
        let api = app.global::<OpenPort>();
        if api.get_closing() {
            return;
        }
        let cancelled = api.get_busy();
        if cancelled {
            pool.cancel(TASK);
        }
        api.set_busy(false);
        api.set_rows(Default::default());
        api.set_tcp(0);
        api.set_udp(0);
        api.set_message(if cancelled { "tool.cancelled" } else { "" }.into());
        *lock_unpoisoned(&state) = Vec::new();
    });
    let weak = app.as_weak();
    let pool = jobs.clone();
    api.on_confirm(move |id| {
        let Some(app) = weak.upgrade() else { return };
        let target = lock_unpoisoned(&owners).get(id as usize).cloned();
        if let Some(owner) = target.filter(LocalPort::can_terminate) {
            refresh(&app, &pool, &owners, Some(owner));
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
