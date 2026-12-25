use crate::services::{
    cidr::Cidr,
    config::{FileShareSettings, SharedPath, SharedPathKind},
};
use std::{collections::HashSet, net::IpAddr, path::PathBuf};

pub const SHARE_LIMIT: usize = 128;
pub const CIDR_LIMIT: usize = 128;

#[derive(Debug, Clone)]
pub struct Share {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub kind: SharedPathKind,
    pub upload_enabled: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub port: u16,
    pub allow_external: bool,
    pub trusted: Vec<Cidr>,
    pub upload_enabled: bool,
    pub upload_allowed: Vec<Cidr>,
    pub upload_file_bytes: u64,
    pub upload_concurrency: u8,
    pub log_limit: usize,
    pub shares: Vec<Share>,
}

impl RuntimeConfig {
    pub fn from_settings(settings: &FileShareSettings) -> Self {
        let mut trusted = Vec::new();
        for text in &settings.trusted_cidrs {
            if let Ok(cidr) = Cidr::parse(text)
                && !trusted.contains(&cidr)
            {
                trusted.push(cidr);
            }
        }
        trusted.truncate(CIDR_LIMIT);
        let mut upload_allowed = Vec::new();
        for text in &settings.upload_allowed_cidrs {
            if let Ok(cidr) = Cidr::parse(text)
                && !upload_allowed.contains(&cidr)
            {
                upload_allowed.push(cidr);
            }
        }
        upload_allowed.truncate(CIDR_LIMIT);
        let mut ids = HashSet::new();
        let mut shares = Vec::new();
        for share in &settings.shares {
            if shares.len() == SHARE_LIMIT
                || share.id.trim().is_empty()
                || share.name.trim().is_empty()
                || share.path.is_empty()
                || share.path.contains('\0')
                || !share
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                || !ids.insert(share.id.clone())
            {
                continue;
            }
            shares.push(Share {
                id: share.id.clone(),
                name: share.name.clone(),
                path: PathBuf::from(&share.path),
                kind: share.kind,
                upload_enabled: share.kind == SharedPathKind::Directory && share.upload_enabled,
                enabled: share.enabled,
            });
        }
        Self {
            port: if settings.port == 0 {
                8080
            } else {
                settings.port
            },
            allow_external: settings.allow_external,
            trusted,
            upload_enabled: settings.upload_enabled,
            upload_allowed,
            upload_file_bytes: if (1..=100 * 1024 * 1024 * 1024)
                .contains(&settings.upload_file_bytes)
            {
                settings.upload_file_bytes
            } else {
                1024 * 1024 * 1024
            },
            upload_concurrency: if (1..=16).contains(&settings.upload_concurrency) {
                settings.upload_concurrency
            } else {
                3
            },
            log_limit: if matches!(settings.log_limit, 200 | 500 | 1000) {
                settings.log_limit
            } else {
                200
            },
            shares,
        }
    }

    pub fn allows(&self, address: IpAddr) -> bool {
        self.allow_external
            || crate::services::cidr::default_networks().any(|network| network.contains(address))
            || self.trusted.iter().any(|network| network.contains(address))
    }

    pub fn share(&self, id: &str) -> Option<&Share> {
        self.shares.iter().find(|share| share.id == id)
    }

    pub fn enabled_share(&self, id: &str) -> Option<&Share> {
        self.shares
            .iter()
            .find(|share| share.id == id && share.enabled)
    }

    pub fn allows_upload(&self, address: IpAddr, share_id: &str) -> bool {
        let Some(share) = self.enabled_share(share_id) else {
            return false;
        };
        self.allows(address)
            && self.upload_enabled
            && share.kind == SharedPathKind::Directory
            && share.upload_enabled
            && self
                .upload_allowed
                .iter()
                .any(|network| network.contains(address))
    }

    pub fn to_settings(&self) -> FileShareSettings {
        FileShareSettings {
            port: self.port,
            allow_external: self.allow_external,
            trusted_cidrs: self.trusted.iter().map(ToString::to_string).collect(),
            upload_enabled: self.upload_enabled,
            upload_allowed_cidrs: self
                .upload_allowed
                .iter()
                .map(ToString::to_string)
                .collect(),
            upload_file_bytes: self.upload_file_bytes,
            upload_concurrency: self.upload_concurrency,
            log_limit: self.log_limit,
            shares: self
                .shares
                .iter()
                .map(|share| SharedPath {
                    id: share.id.clone(),
                    name: share.name.clone(),
                    path: share.path.to_string_lossy().into_owned(),
                    kind: share.kind,
                    upload_enabled: share.upload_enabled,
                    enabled: share.enabled,
                })
                .collect(),
        }
    }
}

pub fn parse_trusted(text: &str) -> Result<Vec<Cidr>, &'static str> {
    let mut result = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if result.len() == CIDR_LIMIT {
            return Err("share.rules_limit");
        }
        let network = Cidr::parse(line).map_err(|()| "share.rules_invalid")?;
        if !result.contains(&network) {
            result.push(network);
        }
    }
    Ok(result)
}

pub fn trusted_text(networks: &[Cidr]) -> String {
    networks
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_upload_allowed(text: &str) -> Result<Vec<Cidr>, &'static str> {
    let mut result = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if result.len() == CIDR_LIMIT {
            return Err("share.upload_whitelist_limit");
        }
        let network = Cidr::parse(line).map_err(|()| "share.upload_whitelist_invalid")?;
        if !result.contains(&network) {
            result.push(network);
        }
    }
    Ok(result)
}

pub fn upload_allowed_text(networks: &[Cidr]) -> String {
    trusted_text(networks)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
}

impl ServiceStatus {
    pub fn index(self) -> i32 {
        match self {
            Self::Stopped => 0,
            Self::Starting => 1,
            Self::Running => 2,
            Self::Stopping => 3,
            Self::Failed => 4,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub family: &'static str,
    pub url: String,
    pub address: IpAddr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Download,
    Preview,
    Upload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Active,
    Completed,
    Disconnected,
    Stopped,
    Revoked,
    Failed,
}

impl TransferState {
    pub fn key(self) -> &'static str {
        match self {
            Self::Active => "share.transfer_active",
            Self::Completed => "share.transfer_completed",
            Self::Disconnected => "share.transfer_disconnected",
            Self::Stopped => "share.transfer_stopped",
            Self::Revoked => "share.transfer_revoked",
            Self::Failed => "share.transfer_failed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransferView {
    pub file: String,
    pub source: String,
    pub sent: u64,
    pub total: u64,
    pub speed: u64,
    pub state: TransferState,
    pub kind: TransferKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_keeps_the_exact_lan_allowlist_and_custom_networks() {
        let mut config = RuntimeConfig::from_settings(&FileShareSettings::default());
        assert!(config.allows("192.168.1.2".parse().unwrap()));
        assert!(!config.allows("100.64.1.2".parse().unwrap()));
        config.trusted = parse_trusted(
            "100.64.1.7/24\n::ffff:203.0.113.9/120\n2409:8a04:5f12:39a0:defe:7ce8:203d:5a59",
        )
        .unwrap();
        assert!(config.allows("100.64.1.200".parse().unwrap()));
        assert!(config.allows("203.0.113.4".parse().unwrap()));
        assert!(config.allows("2409:8a04:5f12:39a0:defe:7ce8:203d:5a59".parse().unwrap()));
        assert!(!config.allows("2409:8a04:5f12:39a0:defe:7ce8:203d:5a58".parse().unwrap()));
        config.allow_external = true;
        assert!(config.allows("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn invalid_rule_does_not_partially_commit() {
        assert!(parse_trusted("10.0.0.0/8\nnot-a-network").is_err());
    }

    #[test]
    fn upload_requires_master_directory_and_source_allowlists() {
        let settings = FileShareSettings {
            upload_enabled: true,
            upload_allowed_cidrs: vec!["127.0.0.0/8".into()],
            shares: vec![SharedPath {
                id: "docs".into(),
                name: "资料".into(),
                path: "unused".into(),
                kind: SharedPathKind::Directory,
                upload_enabled: true,
                enabled: true,
            }],
            ..FileShareSettings::default()
        };
        let mut config = RuntimeConfig::from_settings(&settings);
        let local = "127.0.0.1".parse().unwrap();
        assert!(config.allows_upload(local, "docs"));
        assert!(!config.allows_upload("192.168.1.2".parse().unwrap(), "docs"));
        config.upload_enabled = false;
        assert!(!config.allows_upload(local, "docs"));
        config.upload_enabled = true;
        config.shares[0].upload_enabled = false;
        assert!(!config.allows_upload(local, "docs"));
        config.shares[0].upload_enabled = true;
        config.shares[0].kind = SharedPathKind::File;
        assert!(!config.allows_upload(local, "docs"));
        config.shares[0].kind = SharedPathKind::Directory;
        config.shares[0].enabled = false;
        assert!(!config.allows_upload(local, "docs"));
        assert!(config.enabled_share("docs").is_none());
    }
}
