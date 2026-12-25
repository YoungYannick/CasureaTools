use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileShareSettings {
    pub port: u16,
    pub allow_external: bool,
    pub trusted_cidrs: Vec<String>,
    #[serde(default)]
    pub upload_enabled: bool,
    #[serde(default)]
    pub upload_allowed_cidrs: Vec<String>,
    #[serde(default = "default_upload_file_bytes")]
    pub upload_file_bytes: u64,
    #[serde(default = "default_upload_concurrency")]
    pub upload_concurrency: u8,
    #[serde(default = "default_share_log_limit")]
    pub log_limit: usize,
    pub shares: Vec<SharedPath>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedPath {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: SharedPathKind,
    #[serde(default)]
    pub upload_enabled: bool,
    #[serde(default = "default_share_enabled")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SharedPathKind {
    Directory,
    File,
}

impl Default for FileShareSettings {
    fn default() -> Self {
        Self {
            port: 8080,
            allow_external: false,
            trusted_cidrs: Vec::new(),
            upload_enabled: false,
            upload_allowed_cidrs: Vec::new(),
            upload_file_bytes: default_upload_file_bytes(),
            upload_concurrency: default_upload_concurrency(),
            log_limit: default_share_log_limit(),
            shares: Vec::new(),
        }
    }
}

const fn default_upload_file_bytes() -> u64 {
    1024 * 1024 * 1024
}

const fn default_upload_concurrency() -> u8 {
    3
}

const fn default_share_log_limit() -> usize {
    200
}

const fn default_share_enabled() -> bool {
    true
}

impl FileShareSettings {
    pub(crate) fn validate(&mut self) -> bool {
        let mut invalid = false;
        if self.port == 0 {
            self.port = 8080;
            invalid = true;
        }
        if self.trusted_cidrs.len() > 128
            || self.upload_allowed_cidrs.len() > 128
            || self.shares.len() > 128
        {
            self.trusted_cidrs.truncate(128);
            self.upload_allowed_cidrs.truncate(128);
            self.shares.truncate(128);
            invalid = true;
        }
        if !canonicalize_cidrs(&mut self.trusted_cidrs) {
            invalid = true;
        }
        if !canonicalize_cidrs(&mut self.upload_allowed_cidrs) {
            invalid = true;
        }
        if !(1024 * 1024..=100 * 1024 * 1024 * 1024).contains(&self.upload_file_bytes) {
            self.upload_file_bytes = default_upload_file_bytes();
            invalid = true;
        }
        if !(1..=16).contains(&self.upload_concurrency) {
            self.upload_concurrency = default_upload_concurrency();
            invalid = true;
        }
        if !matches!(self.log_limit, 200 | 500 | 1000) {
            self.log_limit = default_share_log_limit();
            invalid = true;
        }
        let mut ids = std::collections::HashSet::new();
        self.shares.retain(|share| {
            let valid = !share.id.trim().is_empty()
                && share.id.len() <= 128
                && !share.id.chars().any(char::is_control)
                && share
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                && !share.name.trim().is_empty()
                && share.name.len() <= 512
                && !share.name.chars().any(char::is_control)
                && !share.path.is_empty()
                && share.path.len() <= 32_768
                && !share.path.contains('\0')
                && ids.insert(share.id.clone());
            if !valid {
                invalid = true;
            }
            valid
        });
        invalid
    }
}

fn canonicalize_cidrs(values: &mut Vec<String>) -> bool {
    let mut canonical = Vec::new();
    let mut valid = true;
    for text in values.iter() {
        match crate::services::cidr::Cidr::parse(text) {
            Ok(cidr) => {
                let text = cidr.to_string();
                if !canonical.contains(&text) {
                    canonical.push(text);
                }
            }
            Err(()) => valid = false,
        }
    }
    if canonical != *values {
        *values = canonical;
        valid = false;
    }
    valid
}
