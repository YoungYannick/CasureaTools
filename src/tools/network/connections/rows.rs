use super::super::results;
use crate::{
    AppWindow, NetworkRow,
    platform::{LocalPort, ProcessIssue, TcpState},
    tools::{model, tr},
};
use slint::{Model, ModelTracker, SharedString};
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
};

pub(super) struct Labels {
    listening: String,
    established: String,
    closed: String,
    stateless: String,
    denied: String,
    exited: String,
    unavailable: String,
}

impl Labels {
    pub(super) fn new(app: &AppWindow) -> Self {
        Self {
            listening: tr(app, "port.listening").into(),
            established: tr(app, "connections.established").into(),
            closed: tr(app, "connections.closed").into(),
            stateless: tr(app, "connections.stateless").into(),
            denied: tr(app, "connections.denied").into(),
            exited: tr(app, "connections.exited").into(),
            unavailable: tr(app, "connections.unavailable").into(),
        }
    }

    fn cells(&self, port: &LocalPort) -> [String; 10] {
        let fallback = match port.issue {
            Some(ProcessIssue::Denied) => &self.denied,
            Some(ProcessIssue::Exited) => &self.exited,
            _ => &self.unavailable,
        };
        let state = match port.tcp {
            None => self.stateless.clone(),
            Some(TcpState::Listen) => self.listening.clone(),
            Some(TcpState::Established) => self.established.clone(),
            Some(TcpState::Closed) => self.closed.clone(),
            Some(TcpState::Transition(state)) => state.into(),
            Some(TcpState::Unknown(n)) => format!("{} ({n})", self.unavailable),
        };
        let (remote, number) = port.remote.map_or_else(
            || ("—".into(), "—".into()),
            |addr| (results::address(addr), addr.port().to_string()),
        );
        [
            if port.name.is_empty() {
                fallback
            } else {
                &port.name
            }
            .clone(),
            if port.path.is_empty() {
                fallback
            } else {
                &port.path
            }
            .clone(),
            port.pid.to_string(),
            if port.is_udp() { "UDP" } else { "TCP" }.into(),
            if port.address.is_ipv6() {
                "IPv6"
            } else {
                "IPv4"
            }
            .into(),
            results::address(port.address),
            port.address.port().to_string(),
            remote,
            number,
            state,
        ]
    }
}

struct Entry {
    id: i32,
    owner: LocalPort,
    cells: [String; 10],
}

fn stable_id(port: &LocalPort, seen: &mut HashSet<i32>) -> i32 {
    let mut hasher = DefaultHasher::new();
    port.pid.hash(&mut hasher);
    port.started.hash(&mut hasher);
    port.address.hash(&mut hasher);
    port.remote.hash(&mut hasher);
    port.is_udp().hash(&mut hasher);
    let mut id = (hasher.finish() as u32 & 0x7fff_ffff) as i32;
    while !seen.insert(id) {
        id = id.wrapping_add(1) & 0x7fff_ffff;
    }
    id
}

// 视图只保留快照与稳定行标识，筛选、排序和导出由共用结果表处理
#[derive(Clone)]
pub(super) struct View {
    entries: Arc<Vec<Entry>>,
    index: Arc<HashMap<i32, usize>>,
}

impl View {
    pub(super) fn new(ports: Vec<LocalPort>, labels: &Labels) -> Self {
        let mut seen = HashSet::new();
        let entries = ports
            .into_iter()
            .map(|owner| {
                let cells = labels.cells(&owner);
                let id = stable_id(&owner, &mut seen);
                Entry { id, owner, cells }
            })
            .collect::<Vec<_>>();
        let index = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| (entry.id, i))
            .collect();
        Self {
            entries: Arc::new(entries),
            index: Arc::new(index),
        }
    }

    pub(super) fn owner(&self, id: i32) -> Option<&LocalPort> {
        self.index
            .get(&id)
            .and_then(|&i| self.entries.get(i))
            .map(|entry| &entry.owner)
    }

    pub(super) fn relabel(&self, labels: &Labels) -> Self {
        let entries = self
            .entries
            .iter()
            .map(|entry| Entry {
                id: entry.id,
                owner: entry.owner.clone(),
                cells: labels.cells(&entry.owner),
            })
            .collect();
        Self {
            entries: Arc::new(entries),
            index: self.index.clone(),
        }
    }
}

// 只在列表请求可见行时分配 Slint 模型
impl Model for View {
    type Data = NetworkRow;

    fn row_count(&self) -> usize {
        self.entries.len()
    }

    fn row_data(&self, row: usize) -> Option<NetworkRow> {
        let entry = self.entries.get(row)?;
        Some(NetworkRow {
            id: entry.id,
            cells: model(entry.cells.iter().map(SharedString::from).collect()),
            hits: Default::default(),
            can_close: entry.owner.can_terminate(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::refusal;
    use super::*;

    fn labels() -> Labels {
        Labels {
            listening: "监听中".into(),
            established: "已建立".into(),
            closed: "已关闭".into(),
            stateless: "无状态".into(),
            denied: "权限不足".into(),
            exited: "进程已退出".into(),
            unavailable: "不可用".into(),
        }
    }

    fn sample() -> LocalPort {
        LocalPort {
            pid: 12345,
            started: Some(42),
            name: "Web.EXE".into(),
            path: r"C:\Tools, Test\Web.EXE".into(),
            issue: None,
            address: "[fe80::1%7]:8123".parse().unwrap(),
            remote: Some("[2001:db8::8]:443".parse().unwrap()),
            tcp: Some(TcpState::Established),
            service: String::new(),
            description: String::new(),
        }
    }

    #[test]
    fn rows_expose_all_fields_and_stable_ids() {
        let port = sample();
        let mut udp = port.clone();
        udp.tcp = None;
        udp.remote = None;
        let first = View::new(vec![udp.clone(), port.clone()], &labels());
        let second = View::new(vec![udp.clone(), port.clone()], &labels());
        assert_eq!(first.row_count(), 2);
        let row0 = first.row_data(0).unwrap();
        let row1 = first.row_data(1).unwrap();
        assert_eq!(row0.id, second.row_data(0).unwrap().id);
        assert_eq!(row1.id, second.row_data(1).unwrap().id);
        assert_ne!(row0.id, row1.id);
        assert_eq!(row1.cells.row_data(0).unwrap(), "Web.EXE");
        assert_eq!(row1.cells.row_data(1).unwrap(), sample().path);
        assert_eq!(row1.cells.row_data(2).unwrap(), "12345");
        assert_eq!(row1.cells.row_data(3).unwrap(), "TCP");
        assert_eq!(row1.cells.row_data(4).unwrap(), "IPv6");
        assert_eq!(row1.cells.row_data(5).unwrap(), "fe80::1%7");
        assert_eq!(row1.cells.row_data(6).unwrap(), "8123");
        assert_eq!(row1.cells.row_data(7).unwrap(), "2001:db8::8");
        assert_eq!(row1.cells.row_data(8).unwrap(), "443");
        assert_eq!(row1.cells.row_data(9).unwrap(), "已建立");
        assert_eq!(&first.entries[0].cells[7..], ["—", "—", "无状态"]);
        assert_eq!(first.owner(row1.id).unwrap().pid, 12345);
        assert!(first.owner(-1).is_none());
        let mut changed = port.clone();
        changed.pid += 1;
        let third = View::new(vec![changed], &labels());
        assert_ne!(third.row_data(0).unwrap().id, row1.id);
        let duplicate = View::new(vec![port.clone(), port], &labels());
        assert_ne!(
            duplicate.row_data(0).unwrap().id,
            duplicate.row_data(1).unwrap().id
        );
    }

    #[test]
    fn missing_process_info_preserves_the_endpoint_and_blocks_termination() {
        let mut port = sample();
        port.name.clear();
        port.path.clear();
        port.remote = None;
        port.tcp = Some(TcpState::Listen);
        for (issue, text, key) in [
            (ProcessIssue::Denied, "权限不足", "port.denied"),
            (ProcessIssue::Exited, "进程已退出", "connections.exited"),
            (
                ProcessIssue::Unavailable,
                "不可用",
                "connections.unverified",
            ),
        ] {
            port.issue = Some(issue);
            let cells = labels().cells(&port);
            assert_eq!(&cells[..2], [text, text]);
            assert_eq!(&cells[6..], ["8123", "—", "—", "监听中"]);
            assert_eq!(refusal(&port), Some(key));
        }
        let mut protected = sample();
        protected.issue = Some(ProcessIssue::Critical);
        assert_eq!(refusal(&protected), Some("connections.protected"));
        protected.issue = None;
        protected.pid = std::process::id();
        assert_eq!(refusal(&protected), Some("connections.self"));
        protected.pid = 4;
        assert_eq!(refusal(&protected), Some("connections.protected"));
    }

    #[test]
    fn relabel_updates_translated_cells_without_changing_identity() {
        let port = sample();
        let first = View::new(vec![port.clone()], &labels());
        let before = first.row_data(0).unwrap();
        let english = Labels {
            listening: "Listening".into(),
            established: "Established".into(),
            closed: "Closed".into(),
            stateless: "Stateless".into(),
            denied: "Access denied".into(),
            exited: "Process exited".into(),
            unavailable: "Unavailable".into(),
        };
        let relabeled = first.relabel(&english);
        let after = relabeled.row_data(0).unwrap();
        assert_eq!(after.id, before.id);
        assert_eq!(after.cells.row_data(9).unwrap(), "Established");
        assert_eq!(relabeled.owner(after.id).unwrap().pid, 12345);
        let mut denied = port;
        denied.name.clear();
        denied.path.clear();
        denied.issue = Some(ProcessIssue::Denied);
        let with_denied = View::new(vec![denied], &labels()).relabel(&english);
        let row = with_denied.row_data(0).unwrap();
        assert_eq!(row.cells.row_data(0).unwrap(), "Access denied");
        assert_eq!(row.cells.row_data(1).unwrap(), "Access denied");
    }
}
