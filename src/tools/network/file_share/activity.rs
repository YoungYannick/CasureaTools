use super::model::{RuntimeConfig, TransferKind, TransferState, TransferView};
use crate::services::cidr::normalize;
use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const ACTIVE_LIMIT: usize = 16;
const HISTORY_LIMIT: usize = 200;
const VISITOR_LIMIT: usize = 1024;
const VISITOR_TIMEOUT: Duration = Duration::from_secs(45);

struct ActiveTransfer {
    #[cfg(test)]
    generation: u64,
    share_id: String,
    file: String,
    peer: IpAddr,
    sent: u64,
    total: u64,
    speed: u64,
    kind: TransferKind,
    sample_at: Instant,
    sample_bytes: u64,
    last_progress: Instant,
    cancel: Arc<AtomicBool>,
}

struct FinishedTransfer {
    file: String,
    peer: IpAddr,
    sent: u64,
    total: u64,
    speed: u64,
    kind: TransferKind,
    state: TransferState,
}

struct Visitor {
    peer: IpAddr,
    seen: Instant,
}

pub struct TransferHandle {
    pub id: u64,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    active: HashMap<u64, ActiveTransfer>,
    finished: VecDeque<FinishedTransfer>,
    visitors: HashMap<String, Visitor>,
}

#[derive(Clone, Default)]
pub struct Activity {
    inner: Arc<Mutex<Inner>>,
}

impl Activity {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn register(
        &self,
        _generation: u64,
        share_id: &str,
        file: &str,
        peer: IpAddr,
        total: u64,
        kind: TransferKind,
    ) -> Option<TransferHandle> {
        self.register_with_limit(_generation, share_id, file, peer, total, kind, None)
    }

    pub fn register_upload(
        &self,
        generation: u64,
        share_id: &str,
        file: &str,
        peer: IpAddr,
        total: u64,
        limit: u8,
    ) -> Option<TransferHandle> {
        self.register_with_limit(
            generation,
            share_id,
            file,
            peer,
            total,
            TransferKind::Upload,
            Some(limit),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn register_with_limit(
        &self,
        _generation: u64,
        share_id: &str,
        file: &str,
        peer: IpAddr,
        total: u64,
        kind: TransferKind,
        kind_limit: Option<u8>,
    ) -> Option<TransferHandle> {
        let mut inner = self.lock();
        if inner.active.len() >= ACTIVE_LIMIT {
            return None;
        }
        if kind_limit.is_some_and(|limit| {
            inner
                .active
                .values()
                .filter(|transfer| transfer.kind == TransferKind::Upload)
                .count()
                >= limit as usize
        }) {
            return None;
        }
        inner.next = inner.next.wrapping_add(1).max(1);
        let id = inner.next;
        let cancel = Arc::new(AtomicBool::new(false));
        let now = Instant::now();
        inner.active.insert(
            id,
            ActiveTransfer {
                #[cfg(test)]
                generation: _generation,
                share_id: share_id.to_owned(),
                file: file.to_owned(),
                peer,
                sent: 0,
                total,
                speed: 0,
                kind,
                sample_at: now,
                sample_bytes: 0,
                last_progress: now,
                cancel: cancel.clone(),
            },
        );
        Some(TransferHandle { id, cancel })
    }

    pub fn update(&self, id: u64, sent: u64) {
        let mut inner = self.lock();
        let Some(transfer) = inner.active.get_mut(&id) else {
            return;
        };
        let now = Instant::now();
        transfer.sent = sent.min(transfer.total);
        transfer.last_progress = now;
        let elapsed = now.duration_since(transfer.sample_at);
        if elapsed >= Duration::from_millis(500) {
            let bytes = transfer.sent.saturating_sub(transfer.sample_bytes);
            transfer.speed = (bytes as u128 * 1_000_000 / elapsed.as_micros().max(1)) as u64;
            transfer.sample_at = now;
            transfer.sample_bytes = transfer.sent;
        }
    }

    pub fn finish(&self, id: u64, state: TransferState) {
        let mut inner = self.lock();
        if let Some(transfer) = inner.active.remove(&id) {
            push_finished(&mut inner.finished, transfer, state);
        }
    }

    pub fn cancel_share(&self, share_id: &str) {
        let mut inner = self.lock();
        let ids = inner
            .active
            .iter()
            .filter(|(_, transfer)| transfer.share_id == share_id)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            if let Some(transfer) = inner.active.remove(&id) {
                transfer.cancel.store(true, Ordering::Release);
                push_finished(&mut inner.finished, transfer, TransferState::Revoked);
            }
        }
    }

    pub fn revoke(&self, config: &RuntimeConfig) {
        let mut inner = self.lock();
        let ids = inner
            .active
            .iter()
            .filter(|(_, transfer)| {
                if transfer.kind == TransferKind::Upload {
                    !config.allows_upload(transfer.peer, &transfer.share_id)
                } else {
                    !config.allows(transfer.peer)
                        || config
                            .share(&transfer.share_id)
                            .is_none_or(|share| !share.enabled)
                }
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            if let Some(transfer) = inner.active.remove(&id) {
                transfer.cancel.store(true, Ordering::Release);
                push_finished(&mut inner.finished, transfer, TransferState::Revoked);
            }
        }
        inner
            .visitors
            .retain(|_, visitor| config.allows(visitor.peer));
    }

    pub fn stop(&self) {
        let mut inner = self.lock();
        let active = std::mem::take(&mut inner.active);
        for (_, transfer) in active {
            transfer.cancel.store(true, Ordering::Release);
            push_finished(&mut inner.finished, transfer, TransferState::Stopped);
        }
        inner.visitors = HashMap::new();
    }

    pub fn clear(&self) {
        let mut inner = self.lock();
        for transfer in inner.active.values() {
            transfer.cancel.store(true, Ordering::Release);
        }
        inner.active = HashMap::new();
        inner.finished = VecDeque::new();
        inner.visitors = HashMap::new();
    }

    pub fn heartbeat(&self, peer: IpAddr, id: &str) -> bool {
        let mut inner = self.lock();
        let now = Instant::now();
        inner
            .visitors
            .retain(|_, visitor| now.duration_since(visitor.seen) < VISITOR_TIMEOUT);
        let key = format!("{}|{id}", normalize(peer));
        if !inner.visitors.contains_key(&key) && inner.visitors.len() >= VISITOR_LIMIT {
            return false;
        }
        inner.visitors.insert(
            key,
            Visitor {
                peer: normalize(peer),
                seen: now,
            },
        );
        true
    }

    pub fn snapshot(&self) -> (Vec<TransferView>, usize) {
        let mut inner = self.lock();
        let now = Instant::now();
        inner
            .visitors
            .retain(|_, visitor| now.duration_since(visitor.seen) < VISITOR_TIMEOUT);
        let visitors = inner.visitors.len();
        let mut rows = Vec::with_capacity(inner.active.len() + inner.finished.len());
        for transfer in inner.active.values_mut() {
            let elapsed = now.duration_since(transfer.sample_at);
            if elapsed >= Duration::from_millis(500) {
                let bytes = transfer.sent.saturating_sub(transfer.sample_bytes);
                transfer.speed = (bytes as u128 * 1_000_000 / elapsed.as_micros().max(1)) as u64;
                transfer.sample_at = now;
                transfer.sample_bytes = transfer.sent;
            }
            rows.push(TransferView {
                file: transfer.file.clone(),
                source: transfer.peer.to_string(),
                sent: transfer.sent,
                total: transfer.total,
                speed: transfer.speed,
                state: TransferState::Active,
                kind: transfer.kind,
            });
        }
        rows.extend(inner.finished.iter().rev().map(|transfer| TransferView {
            file: transfer.file.clone(),
            source: transfer.peer.to_string(),
            sent: transfer.sent,
            total: transfer.total,
            speed: transfer.speed,
            state: transfer.state,
            kind: transfer.kind,
        }));
        rows.truncate(HISTORY_LIMIT + ACTIVE_LIMIT);
        (rows, visitors)
    }

    pub fn active_transfers(&self) -> usize {
        self.lock().active.len()
    }

    pub fn reserved_upload_bytes(&self) -> u64 {
        self.lock()
            .active
            .values()
            .filter(|transfer| transfer.kind == TransferKind::Upload)
            .map(|transfer| transfer.total.saturating_sub(transfer.sent))
            .sum()
    }

    #[cfg(test)]
    pub fn active_count(&self, generation: u64) -> usize {
        self.lock()
            .active
            .values()
            .filter(|transfer| transfer.generation == generation)
            .count()
    }
}

fn push_finished(
    finished: &mut VecDeque<FinishedTransfer>,
    transfer: ActiveTransfer,
    state: TransferState,
) {
    finished.push_back(FinishedTransfer {
        file: transfer.file,
        peer: transfer.peer,
        sent: transfer.sent,
        total: transfer.total,
        speed: transfer.speed,
        kind: transfer.kind,
        state,
    });
    while finished.len() > HISTORY_LIMIT {
        finished.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::config::{FileShareSettings, SharedPath, SharedPathKind};

    #[test]
    fn stop_and_revocation_cancel_real_tokens_and_clear_visitors() {
        let activity = Activity::default();
        let transfer = activity
            .register(
                1,
                "share",
                "file.txt",
                "192.168.1.5".parse().unwrap(),
                10,
                TransferKind::Download,
            )
            .unwrap();
        assert!(activity.heartbeat("192.168.1.5".parse().unwrap(), "visitor"));
        activity.stop();
        assert!(transfer.cancel.load(Ordering::Acquire));
        assert_eq!(activity.snapshot().1, 0);
        assert_eq!(activity.snapshot().0[0].state, TransferState::Stopped);

        let transfer = activity
            .register(
                2,
                "share",
                "file.txt",
                "203.0.113.9".parse().unwrap(),
                10,
                TransferKind::Download,
            )
            .unwrap();
        let settings = FileShareSettings {
            shares: vec![SharedPath {
                id: "share".into(),
                name: "files".into(),
                path: "unused".into(),
                kind: SharedPathKind::Directory,
                upload_enabled: false,
                enabled: true,
            }],
            ..FileShareSettings::default()
        };
        activity.revoke(&RuntimeConfig::from_settings(&settings));
        assert!(transfer.cancel.load(Ordering::Acquire));
        assert_eq!(activity.active_count(2), 0);

        let transfer = activity
            .register(
                3,
                "share",
                "file.txt",
                "192.168.1.5".parse().unwrap(),
                10,
                TransferKind::Download,
            )
            .unwrap();
        activity.revoke(&RuntimeConfig::from_settings(&settings));
        assert!(!transfer.cancel.load(Ordering::Acquire));

        let mut disabled = settings.clone();
        disabled.shares[0].enabled = false;
        activity.revoke(&RuntimeConfig::from_settings(&disabled));
        assert!(transfer.cancel.load(Ordering::Acquire));
        activity.stop();
    }

    #[test]
    fn clearing_activity_releases_session_storage_and_preserves_transfer_ids() {
        let activity = Activity::default();
        let peer = "192.168.1.5".parse().unwrap();
        let completed = activity
            .register(1, "share", "done.bin", peer, 10, TransferKind::Download)
            .unwrap();
        activity.finish(completed.id, TransferState::Completed);
        let pending = activity
            .register(1, "share", "pending.bin", peer, 10, TransferKind::Download)
            .unwrap();
        assert!(activity.heartbeat(peer, "visitor"));
        {
            let inner = activity.lock();
            assert!(inner.active.capacity() > 0);
            assert!(inner.finished.capacity() > 0);
            assert!(inner.visitors.capacity() > 0);
        }

        activity.clear();
        assert!(pending.cancel.load(Ordering::Acquire));
        {
            let inner = activity.lock();
            assert_eq!(inner.active.capacity(), 0);
            assert_eq!(inner.finished.capacity(), 0);
            assert_eq!(inner.visitors.capacity(), 0);
        }
        let restarted = activity
            .register(2, "share", "new.bin", peer, 10, TransferKind::Download)
            .unwrap();
        assert_ne!(restarted.id, pending.id);
        activity.finish(pending.id, TransferState::Stopped);
        assert_eq!(activity.active_transfers(), 1);
        activity.clear();
    }
}
