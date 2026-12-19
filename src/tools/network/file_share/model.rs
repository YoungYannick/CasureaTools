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
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub port: u16,
    pub allow_external: bool,
    pub trusted: Vec<Cidr>,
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

    pub fn to_settings(&self) -> FileShareSettings {
        FileShareSettings {
            port: self.port,
            allow_external: self.allow_external,
            trusted_cidrs: self.trusted.iter().map(ToString::to_string).collect(),
            shares: self
                .shares
                .iter()
                .map(|share| SharedPath {
                    id: share.id.clone(),
                    name: share.name.clone(),
                    path: share.path.to_string_lossy().into_owned(),
                    kind: share.kind,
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
        assert!(config.allows(
            "2409:8a04:5f12:39a0:defe:7ce8:203d:5a59"
                .parse()
                .unwrap()
        ));
        assert!(!config.allows(
            "2409:8a04:5f12:39a0:defe:7ce8:203d:5a58"
                .parse()
                .unwrap()
        ));
        config.allow_external = true;
        assert!(config.allows("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn invalid_rule_does_not_partially_commit() {
        assert!(parse_trusted("10.0.0.0/8\nnot-a-network").is_err());
    }
}
