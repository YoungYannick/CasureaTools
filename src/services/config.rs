use super::locale::{default_locale, default_text};
use super::path_service::Paths;
use chrono::FixedOffset;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

const VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Config {
    version: i64,
    pub theme: Theme,
    pub pure_black: bool,
    pub locale: String,
    pub log_level: LogLevel,
    pub window: Window,
    pub tray: Tray,
    pub sidebar: Sidebar,
    pub tools: ToolPreferences,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub remember: bool,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sidebar {
    pub pinned: bool,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tray {
    pub enabled: bool,
    pub close_to_tray: bool,
}

impl Default for Tray {
    fn default() -> Self {
        Self {
            enabled: true,
            close_to_tray: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolPreferences {
    pub strings: StringsSettings,
    pub gzip: GzipSettings,
    pub lorem: LoremSettings,
    pub ssh_key: SshKeySettings,
    pub json_yaml: JsonYamlSettings,
    pub timestamp: TimestampSettings,
    pub radix: RadixSettings,
    pub cron: CronSettings,
    pub url: UrlSettings,
    pub base64_text: Base64TextSettings,
    pub base64_image: Base64ImageSettings,
    pub hash: HashSettings,
    pub password: PasswordSettings,
    pub uuid: UuidSettings,
    pub diff: DiffSettings,
    pub markdown: MarkdownSettings,
    pub proxy: ProxySettings,
    pub asn: AsnSettings,
    pub open_port: OpenPortSettings,
    pub window_info: WindowInfoSettings,
    pub image_compress: ImageSettings,
    pub image_convert: ImageSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StringsSettings {
    pub category: u8,
    pub operation: u8,
    pub scope: u8,
    pub ignore_case: bool,
    pub encoding: TextEncoding,
    pub distribution_case: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GzipSettings {
    pub encoding: TextEncoding,
    pub level: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoremSettings {
    pub kind: u8,
    pub count: u32,
    pub prefix: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SshKeySettings {
    pub algorithm: SshAlgorithm,
    pub curve: u8,
    pub bits: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SshAlgorithm {
    #[default]
    Ed25519,
    Ecdsa,
    Rsa,
}

impl SshAlgorithm {
    pub fn index(self) -> i32 {
        match self {
            Self::Ed25519 => 0,
            Self::Ecdsa => 1,
            Self::Rsa => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Ed25519),
            1 => Some(Self::Ecdsa),
            2 => Some(Self::Rsa),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsonYamlSettings {
    pub indent: u8,
    pub compact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimestampSettings {
    pub zone: TimestampZone,
    pub offset: String,
    pub millis: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimestampZone {
    #[default]
    Local,
    Utc,
    Custom,
}

impl TimestampZone {
    pub fn index(self) -> i32 {
        match self {
            Self::Local => 0,
            Self::Utc => 1,
            Self::Custom => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Local),
            1 => Some(Self::Utc),
            2 => Some(Self::Custom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RadixSettings {
    pub from_base: u32,
    pub to_base: u32,
    pub upper: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CronSettings {
    pub dialect: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UrlSettings {
    pub mode: UrlMode,
    pub encoding: TextEncoding,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UrlMode {
    #[default]
    Full,
    Component,
    Form,
}

impl UrlMode {
    pub fn index(self) -> i32 {
        match self {
            Self::Full => 0,
            Self::Component => 1,
            Self::Form => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Full),
            1 => Some(Self::Component),
            2 => Some(Self::Form),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Base64TextSettings {
    pub alphabet: Base64Alphabet,
    pub encoding: TextEncoding,
    pub padding: bool,
    pub columns: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Base64Alphabet {
    #[default]
    Standard,
    UrlSafe,
}

impl Base64Alphabet {
    pub fn index(self) -> i32 {
        match self {
            Self::Standard => 0,
            Self::UrlSafe => 1,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Standard),
            1 => Some(Self::UrlSafe),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextEncoding {
    #[default]
    Utf8,
    Gbk,
    Gb18030,
    Utf16,
}

impl TextEncoding {
    pub fn index(self) -> i32 {
        match self {
            Self::Utf8 => 0,
            Self::Gbk => 1,
            Self::Gb18030 => 2,
            Self::Utf16 => 3,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Utf8),
            1 => Some(Self::Gbk),
            2 => Some(Self::Gb18030),
            3 => Some(Self::Utf16),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Base64ImageSettings {
    pub data_uri: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageSettings {
    pub format: u8,
    pub quality: u8,
    pub compression: u8,
    pub resize: bool,
    pub width: u32,
    pub height: u32,
    pub keep_ratio: bool,
    pub background: u8,
    pub keep_metadata: bool,
    pub suffix: String,
    pub same_directory: bool,
    pub ico_sizes: Vec<u16>,
    pub custom_sizes: String,
}

impl ImageSettings {
    fn new(suffix: &str) -> Self {
        Self {
            format: 1,
            quality: 80,
            compression: 1,
            resize: false,
            width: 0,
            height: 0,
            keep_ratio: true,
            background: 0,
            keep_metadata: false,
            suffix: suffix.into(),
            same_directory: true,
            ico_sizes: vec![16, 32, 48, 256],
            custom_sizes: String::new(),
        }
    }

    fn validate(&mut self, defaults: &Self) -> bool {
        let mut invalid = false;
        macro_rules! checked {
            ($field:ident, $valid:expr) => {
                if !$valid {
                    self.$field.clone_from(&defaults.$field);
                    invalid = true;
                }
            };
        }
        checked!(format, self.format <= 8);
        checked!(quality, (1..=100).contains(&self.quality));
        checked!(compression, self.compression <= 2);
        checked!(width, self.width <= 8_192);
        checked!(height, self.height <= 8_192);
        checked!(background, self.background <= 1);
        checked!(
            suffix,
            self.suffix.len() <= 80
                && !self.suffix.ends_with('.')
                && !self.suffix.ends_with(' ')
                && !self
                    .suffix
                    .chars()
                    .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        );
        checked!(
            ico_sizes,
            self.ico_sizes.len() <= 256
                && self.ico_sizes.iter().all(|size| (1..=256).contains(size))
        );
        checked!(
            custom_sizes,
            self.custom_sizes.len() <= 1024
                && self
                    .custom_sizes
                    .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                    .filter(|part| !part.is_empty())
                    .all(|part| part
                        .parse::<u16>()
                        .is_ok_and(|size| (1..=256).contains(&size)))
        );
        self.ico_sizes.sort_unstable();
        self.ico_sizes.dedup();
        invalid
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HashSettings {
    pub file_mode: bool,
    pub hmac: bool,
    pub encoding: TextEncoding,
    pub output: HashOutput,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HashOutput {
    #[default]
    LowerHex,
    UpperHex,
    Base64,
}

impl HashOutput {
    pub fn index(self) -> i32 {
        match self {
            Self::LowerHex => 0,
            Self::UpperHex => 1,
            Self::Base64 => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::LowerHex),
            1 => Some(Self::UpperHex),
            2 => Some(Self::Base64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PasswordSettings {
    pub length: u16,
    pub count: u32,
    pub upper: bool,
    pub lower: bool,
    pub digits: bool,
    pub symbols: bool,
    pub special: String,
    pub exclude: String,
    pub avoid_similar: bool,
    pub require_all: bool,
    pub shown: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UuidSettings {
    pub version: UuidVersion,
    pub count: u32,
    pub upper: bool,
    pub hyphens: bool,
    pub braces: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UuidVersion {
    #[default]
    V4,
    V5,
    V7,
}

impl UuidVersion {
    pub fn index(self) -> i32 {
        match self {
            Self::V4 => 0,
            Self::V5 => 1,
            Self::V7 => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::V4),
            1 => Some(Self::V5),
            2 => Some(Self::V7),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffSettings {
    pub encoding: TextEncoding,
    pub ignore_case: bool,
    pub trim: bool,
    pub normalize: bool,
    pub filtered: bool,
    pub sync: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarkdownSettings {
    pub view: u8,
    pub forum: bool,
    pub ansi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProxySettings {
    pub concurrency: u16,
    pub timeout_seconds: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AsnSettings {
    pub large: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenPortSettings {
    pub protocol: PortProtocol,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowInfoSettings {
    pub top_only: bool,
    pub hexadecimal: bool,
}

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
        match super::cidr::Cidr::parse(text) {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortProtocol {
    #[default]
    All,
    Tcp,
    Udp,
}

impl PortProtocol {
    pub fn index(self) -> i32 {
        match self {
            Self::All => 0,
            Self::Tcp => 1,
            Self::Udp => 2,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::All),
            1 => Some(Self::Tcp),
            2 => Some(Self::Udp),
            _ => None,
        }
    }
}

impl Window {
    pub const DEFAULT_WIDTH: u32 = 1280;
    pub const DEFAULT_HEIGHT: u32 = 720;
    pub const MIN_WIDTH: u32 = 960;
    pub const MIN_HEIGHT: u32 = 600;
    pub const MAX_SIZE: u32 = 65_535;
}

impl Default for Window {
    fn default() -> Self {
        Self {
            remember: true,
            width: Self::DEFAULT_WIDTH,
            height: Self::DEFAULT_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            theme: Theme::System,
            pure_black: true,
            locale: default_locale().into(),
            log_level: LogLevel::Info,
            window: Window::default(),
            tray: Tray::default(),
            sidebar: Sidebar {
                pinned: true,
                collapsed: false,
            },
            tools: ToolPreferences::default(),
        }
    }
}

impl Default for ToolPreferences {
    fn default() -> Self {
        Self {
            strings: StringsSettings {
                category: 0,
                operation: 0,
                scope: 0,
                ignore_case: true,
                encoding: TextEncoding::Utf8,
                distribution_case: false,
            },
            gzip: GzipSettings {
                encoding: TextEncoding::Utf8,
                level: 6,
            },
            lorem: LoremSettings {
                kind: 0,
                count: 3,
                prefix: true,
            },
            ssh_key: SshKeySettings {
                algorithm: SshAlgorithm::Ed25519,
                curve: 0,
                bits: 3072,
            },
            json_yaml: JsonYamlSettings {
                indent: 2,
                compact: false,
            },
            timestamp: TimestampSettings {
                zone: TimestampZone::Local,
                offset: String::new(),
                millis: true,
            },
            radix: RadixSettings {
                from_base: 10,
                to_base: 36,
                upper: true,
            },
            cron: CronSettings { dialect: 0 },
            url: UrlSettings {
                mode: UrlMode::Full,
                encoding: TextEncoding::Utf8,
            },
            base64_text: Base64TextSettings {
                alphabet: Base64Alphabet::Standard,
                encoding: TextEncoding::Utf8,
                padding: true,
                columns: 0,
            },
            base64_image: Base64ImageSettings { data_uri: true },
            hash: HashSettings {
                file_mode: false,
                hmac: false,
                encoding: TextEncoding::Utf8,
                output: HashOutput::LowerHex,
            },
            password: PasswordSettings {
                length: 16,
                count: 12,
                upper: true,
                lower: true,
                digits: true,
                symbols: true,
                special: "!@#$%^&*()-_=+".into(),
                exclude: String::new(),
                avoid_similar: true,
                require_all: true,
                shown: false,
            },
            uuid: UuidSettings {
                version: UuidVersion::V4,
                count: 8,
                upper: false,
                hyphens: true,
                braces: false,
            },
            diff: DiffSettings {
                encoding: TextEncoding::Utf8,
                ignore_case: false,
                trim: false,
                normalize: true,
                filtered: false,
                sync: true,
            },
            markdown: MarkdownSettings {
                view: 0,
                forum: false,
                ansi: false,
            },
            proxy: ProxySettings {
                concurrency: 16,
                timeout_seconds: 10,
            },
            asn: AsnSettings { large: false },
            open_port: OpenPortSettings {
                protocol: PortProtocol::All,
            },
            window_info: WindowInfoSettings {
                top_only: false,
                hexadecimal: true,
            },
            image_compress: ImageSettings::new("_compressed"),
            image_convert: ImageSettings::new("_converted"),
        }
    }
}

impl ToolPreferences {
    fn validate(&mut self) -> bool {
        let defaults = Self::default();
        let mut invalid = false;
        if self.strings.category > 1 {
            self.strings.category = 0;
            invalid = true;
        }
        if self.strings.operation > if self.strings.category == 0 { 12 } else { 4 } {
            self.strings.operation = 0;
            invalid = true;
        }
        if self.strings.scope > 1 {
            self.strings.scope = 0;
            invalid = true;
        }
        if self.markdown.view > 2 {
            self.markdown.view = 0;
            invalid = true;
        }
        if !(1..=9).contains(&self.gzip.level) {
            self.gzip.level = 6;
            invalid = true;
        }
        if self.lorem.kind > 2 {
            self.lorem.kind = 0;
            invalid = true;
        }
        let maximum = match self.lorem.kind {
            0 => 1000,
            1 => 100_000,
            _ => 10_000,
        };
        let minimum = if self.lorem.kind == 1 && self.lorem.prefix {
            5
        } else {
            1
        };
        if !(minimum..=maximum).contains(&self.lorem.count) {
            self.lorem.count = 3.max(minimum);
            invalid = true;
        }
        if self.ssh_key.curve > 2 {
            self.ssh_key.curve = defaults.ssh_key.curve;
            invalid = true;
        }
        if !matches!(self.ssh_key.bits, 2048 | 3072 | 4096) {
            self.ssh_key.bits = defaults.ssh_key.bits;
            invalid = true;
        }
        if !matches!(self.json_yaml.indent, 2 | 4 | 8) {
            self.json_yaml.indent = defaults.json_yaml.indent;
            invalid = true;
        }
        if self.timestamp.zone == TimestampZone::Custom && !valid_offset(&self.timestamp.offset) {
            self.timestamp.zone = TimestampZone::Local;
            self.timestamp.offset.clear();
            invalid = true;
        } else if !self.timestamp.offset.is_empty() && !valid_offset(&self.timestamp.offset) {
            self.timestamp.offset.clear();
            invalid = true;
        }
        if !(2..=36).contains(&self.radix.from_base) {
            self.radix.from_base = defaults.radix.from_base;
            invalid = true;
        }
        if !(2..=36).contains(&self.radix.to_base) {
            self.radix.to_base = defaults.radix.to_base;
            invalid = true;
        }
        if self.cron.dialect > 3 {
            self.cron.dialect = defaults.cron.dialect;
            invalid = true;
        }
        if !matches!(self.base64_text.columns, 0 | 64 | 76) {
            self.base64_text.columns = defaults.base64_text.columns;
            invalid = true;
        }
        if !(1..=1024).contains(&self.password.length) {
            self.password.length = defaults.password.length;
            invalid = true;
        }
        if !(1..=10_000).contains(&self.password.count) {
            self.password.count = defaults.password.count;
            invalid = true;
        }
        if self.password.special.len() > 4096 {
            self.password.special = defaults.password.special;
            invalid = true;
        }
        if self.password.exclude.len() > 4096 {
            self.password.exclude = defaults.password.exclude;
            invalid = true;
        }
        if !(1..=10_000).contains(&self.uuid.count) {
            self.uuid.count = defaults.uuid.count;
            invalid = true;
        }
        if !(1..=256).contains(&self.proxy.concurrency) {
            self.proxy.concurrency = defaults.proxy.concurrency;
            invalid = true;
        }
        if !(1..=120).contains(&self.proxy.timeout_seconds) {
            self.proxy.timeout_seconds = defaults.proxy.timeout_seconds;
            invalid = true;
        }
        invalid |= self.image_compress.validate(&defaults.image_compress);
        invalid |= self.image_convert.validate(&defaults.image_convert);
        invalid
    }
}

fn valid_offset(text: &str) -> bool {
    let [sign @ (b'+' | b'-'), h, hh, b':', m, mm] = *text.as_bytes() else {
        return false;
    };
    if ![h, hh, m, mm].iter().all(u8::is_ascii_digit) || m >= b'6' {
        return false;
    }
    let hours = i32::from((h - b'0') * 10 + hh - b'0');
    let minutes = i32::from((m - b'0') * 10 + mm - b'0');
    let direction = if sign == b'-' { -1 } else { 1 };
    FixedOffset::east_opt(direction * (hours * 3600 + minutes * 60)).is_some()
}

#[derive(Debug)]
pub enum ConfigWarning {
    Recovered(PathBuf),
    NewerVersion(i64),
    InvalidFields,
}

enum ConfigFile {
    Missing,
    Valid(toml::Table),
    Damaged(Vec<u8>),
}

fn read_table(paths: &Paths) -> io::Result<ConfigFile> {
    paths.check_file(&paths.config)?;
    let bytes = match fs::read(&paths.config) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(ConfigFile::Missing),
        Err(e) => return Err(e),
    };
    let parsed = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| toml::from_str::<toml::Table>(s).ok());
    Ok(match parsed {
        Some(table) => ConfigFile::Valid(table),
        None => ConfigFile::Damaged(bytes),
    })
}

impl Config {
    pub fn load(paths: &Paths) -> io::Result<(Self, Option<ConfigWarning>)> {
        let mut config = Self::default();
        let warning = match read_table(paths)? {
            ConfigFile::Missing => None,
            ConfigFile::Valid(table) => {
                let mut invalid = false;
                let version = table.get("version").and_then(toml::Value::as_integer);
                if let Some(v) = version.filter(|&v| v > VERSION) {
                    config.version = v;
                    return Ok((config, Some(ConfigWarning::NewerVersion(v))));
                }
                if table.contains_key("version") && version != Some(VERSION) {
                    invalid = true;
                }

                // 每个字段独立读取，错误类型只使该项恢复默认值
                macro_rules! read {
                    ($section:expr, $target:expr, $($field:ident),+) => {
                        $(if let Some(value) = $section.get(stringify!($field)) {
                            match value.clone().try_into() {
                                Ok(value) => $target.$field = value,
                                Err(_) => invalid = true,
                            }
                        })+
                    };
                    ($group:ident => $($field:ident),+) => {
                        if let Some(section) = table.get(stringify!($group)) {
                            if let Some(section) = section.as_table() {
                                read!(section, config.$group, $($field),+);
                            } else {
                                invalid = true;
                            }
                        }
                    };
                }
                macro_rules! read_tool {
                    ($tools:expr, $group:ident => $($field:ident),+) => {
                        if let Some(section) = $tools.get(stringify!($group)) {
                            if let Some(section) = section.as_table() {
                                read!(section, config.tools.$group, $($field),+);
                            } else {
                                invalid = true;
                            }
                        }
                    };
                }
                read!(table, config, theme, pure_black, locale, log_level);
                read!(window => remember, width, height, x, y, maximized);
                read!(tray => enabled, close_to_tray);
                read!(sidebar => pinned, collapsed);
                if let Some(tools) = table.get("tools") {
                    if let Some(tools) = tools.as_table() {
                        read_tool!(tools, strings => category, operation, scope, ignore_case, encoding, distribution_case);
                        read_tool!(tools, gzip => encoding, level);
                        read_tool!(tools, lorem => kind, count, prefix);
                        read_tool!(tools, ssh_key => algorithm, curve, bits);
                        read_tool!(tools, json_yaml => indent, compact);
                        read_tool!(tools, timestamp => zone, offset, millis);
                        read_tool!(tools, radix => from_base, to_base, upper);
                        read_tool!(tools, cron => dialect);
                        read_tool!(tools, url => mode, encoding);
                        read_tool!(tools, base64_text => alphabet, encoding, padding, columns);
                        read_tool!(tools, base64_image => data_uri);
                        read_tool!(tools, hash => file_mode, hmac, encoding, output);
                        read_tool!(tools, password => length, count, upper, lower, digits, symbols, special, exclude, avoid_similar, require_all, shown);
                        read_tool!(tools, uuid => version, count, upper, hyphens, braces);
                        read_tool!(tools, diff => encoding, ignore_case, trim, normalize, filtered, sync);
                        read_tool!(tools, markdown => view, forum, ansi);
                        read_tool!(tools, proxy => concurrency, timeout_seconds);
                        read_tool!(tools, asn => large);
                        read_tool!(tools, open_port => protocol);
                        read_tool!(tools, window_info => top_only, hexadecimal);
                        read_tool!(tools, image_compress => format, quality, compression, resize, width, height, keep_ratio, background, keep_metadata, suffix, same_directory, ico_sizes, custom_sizes);
                        read_tool!(tools, image_convert => format, quality, compression, resize, width, height, keep_ratio, background, keep_metadata, suffix, same_directory, ico_sizes, custom_sizes);
                    } else {
                        invalid = true;
                    }
                }
                invalid |= config.tools.validate();
                if config.locale.trim().is_empty() {
                    config.locale = Self::default().locale;
                    invalid = true;
                }
                let window = &mut config.window;
                if !(Window::MIN_WIDTH..=Window::MAX_SIZE).contains(&window.width) {
                    window.width = Window::DEFAULT_WIDTH;
                    invalid = true;
                }
                if !(Window::MIN_HEIGHT..=Window::MAX_SIZE).contains(&window.height) {
                    window.height = Window::DEFAULT_HEIGHT;
                    invalid = true;
                }
                if window.x.is_some() != window.y.is_some() {
                    window.x = None;
                    window.y = None;
                    invalid = true;
                }
                return Ok((config, invalid.then_some(ConfigWarning::InvalidFields)));
            }
            ConfigFile::Damaged(original) => {
                let mut backup = tempfile::Builder::new()
                    .prefix("config-")
                    .suffix(".toml.bak")
                    .tempfile_in(&paths.data)?;
                backup.write_all(&original)?;
                backup.as_file().sync_all()?;
                let (_, name) = backup.keep().map_err(|e| e.error)?;
                Some(ConfigWarning::Recovered(name))
            }
        };
        config.write(paths)?;
        Ok((config, warning))
    }

    pub fn save(&self, paths: &Paths) -> io::Result<()> {
        // 用户可能在程序运行时替换文件，重置设置也不得绕过版本保护
        let version = match read_table(paths)? {
            ConfigFile::Valid(table) => table.get("version").and_then(toml::Value::as_integer),
            ConfigFile::Damaged(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    default_text("config.damaged"),
                ));
            }
            ConfigFile::Missing => None,
        };
        if self.version > VERSION || version.is_some_and(|v| v > VERSION) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                default_text("config.unsupported"),
            ));
        }
        self.write(paths)
    }

    fn write(&self, paths: &Paths) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        paths.check_file(&paths.config)?;
        let mut staging = tempfile::NamedTempFile::new_in(&paths.data)?;
        staging.write_all(text.as_bytes())?;
        staging.as_file().sync_all()?;
        staging.persist(&paths.config).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;

    #[test]
    fn first_launch_and_preferences_round_trip() {
        let (_dir, paths) = fixture();
        let (mut config, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert!(paths.config.is_file());
        assert!(config.pure_black);
        assert!(config.tray.enabled);
        assert!(!config.tray.close_to_tray);
        assert_eq!(config.locale, default_locale());
        config.theme = Theme::Dark;
        config.tray.close_to_tray = true;
        config.window.x = Some(-1340);
        config.window.y = Some(50);
        config.sidebar.collapsed = true;
        config.sidebar.pinned = false;
        config.tools.password.length = 24;
        config.tools.url.mode = UrlMode::Form;
        config.tools.uuid.version = UuidVersion::V5;
        config.tools.window_info.top_only = true;
        config.tools.window_info.hexadecimal = false;
        config.tools.image_compress.quality = 65;
        config.tools.image_compress.resize = true;
        config.tools.image_compress.width = 1920;
        config.tools.image_convert.format = 4;
        config.tools.image_convert.ico_sizes = vec![24, 64];
        config.tools.image_convert.custom_sizes = "20,40".into();
        config.tools.image_convert.keep_metadata = true;
        config.tools.gzip.level = 9;
        config.tools.gzip.encoding = TextEncoding::Utf16;
        config.tools.lorem.kind = 1;
        config.tools.lorem.count = 25;
        config.tools.lorem.prefix = false;
        config.tools.ssh_key.algorithm = SshAlgorithm::Rsa;
        config.tools.ssh_key.curve = 2;
        config.tools.ssh_key.bits = 4096;
        config.tools.strings.category = 1;
        config.tools.strings.operation = 4;
        config.tools.strings.scope = 1;
        config.tools.strings.distribution_case = true;
        config.save(&paths).unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded, config);
    }

    #[test]
    fn config_lives_under_data_and_does_not_migrate_root_file() {
        let (_dir, paths) = fixture();
        let legacy = paths.root.join("config.toml");
        fs::write(&legacy, "locale = 'en-US'\n").unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(paths.config, paths.data.join("config.toml"));
        assert!(paths.config.is_file());
        assert_eq!(loaded.locale, default_locale());
        assert_eq!(fs::read_to_string(legacy).unwrap(), "locale = 'en-US'\n");
    }

    #[test]
    fn invalid_fields_are_localized() {
        let (_dir, paths) = fixture();
        fs::write(&paths.config, "theme = 'other'\npure_black = false\nlocale = 'en-US'\n[window]\nwidth = 1\nheight = 880\nx = -30\n[sidebar]\npinned = 1\ncollapsed = true\n[tools.json_yaml]\nindent = 3\n[tools.timestamp]\nzone = 'custom'\noffset = '24:00'\n[tools.radix]\nfrom_base = 1\nto_base = 37\n[tools.password]\nlength = 0\ncount = 10001\n[tools.uuid]\nversion = 'v6'\ncount = 0\n[tools.proxy]\nconcurrency = 300\ntimeout_seconds = 0").unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
        assert_eq!(loaded.theme, Theme::System);
        assert!(!loaded.pure_black);
        assert_eq!(loaded.locale, "en-US");
        assert_eq!((loaded.window.width, loaded.window.height), (1280, 880));
        assert!(loaded.window.x.is_none());
        assert!(loaded.sidebar.pinned && loaded.sidebar.collapsed);
        assert_eq!(loaded.tools.json_yaml.indent, 2);
        assert_eq!(loaded.tools.timestamp.zone, TimestampZone::Local);
        assert_eq!(loaded.tools.radix.from_base, 10);
        assert_eq!(loaded.tools.radix.to_base, 36);
        assert_eq!(loaded.tools.password.length, 16);
        assert_eq!(loaded.tools.password.count, 12);
        assert_eq!(loaded.tools.uuid.version, UuidVersion::V4);
        assert_eq!(loaded.tools.uuid.count, 8);
        assert_eq!(loaded.tools.proxy.concurrency, 16);
        assert_eq!(loaded.tools.proxy.timeout_seconds, 10);
    }

    #[test]
    fn proxy_timeout_round_trips_with_custom_seconds() {
        let (_dir, paths) = fixture();
        fs::write(&paths.config, "[tools.proxy]\nconcurrency = 32\n").unwrap();
        let (legacy, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(legacy.tools.proxy.concurrency, 32);
        assert_eq!(legacy.tools.proxy.timeout_seconds, 10);

        let mut config = Config::default();
        config.tools.proxy.timeout_seconds = 120;
        config.save(&paths).unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded.tools.proxy.timeout_seconds, 120);
    }

    #[test]
    fn sixth_batch_invalid_preferences_fall_back_per_field() {
        let (_dir, paths) = fixture();
        fs::write(&paths.config, "[tools.gzip]\nlevel = 10\nencoding = 'utf16'\nreverse = true\n[tools.strings]\ncategory = 1\noperation = 12\nscope = 3\nignore_case = false\n[tools.lorem]\nkind = 1\ncount = 4\nprefix = true\n").unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
        assert_eq!(loaded.tools.gzip.level, 6);
        assert_eq!(loaded.tools.gzip.encoding, TextEncoding::Utf16);
        assert_eq!(loaded.tools.strings.category, 1);
        assert_eq!(loaded.tools.strings.operation, 0);
        assert_eq!(loaded.tools.strings.scope, 0);
        assert!(!loaded.tools.strings.ignore_case);
        assert_eq!(loaded.tools.lorem.kind, 1);
        assert_eq!(loaded.tools.lorem.count, 5);
        assert!(loaded.tools.lorem.prefix);
        loaded.save(&paths).unwrap();
        let saved: toml::Table = fs::read_to_string(&paths.config).unwrap().parse().unwrap();
        let gzip = saved["tools"]["gzip"].as_table().unwrap();
        assert!(!gzip.contains_key("reverse"));
        assert_eq!(gzip.len(), 2);
        let (restored, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(restored, loaded);
    }

    #[test]
    fn ssh_preferences_save_only_algorithm_and_independent_parameters() {
        let (_dir, paths) = fixture();
        fs::write(
            &paths.config,
            r#"[tools.ssh_key]
algorithm = 'ecdsa'
curve = 2
bits = 4096
comment = 'unpersisted comment fixture'
public_key = 'unpersisted public fixture'
private_key = 'unpersisted private fixture'
passphrase = 'unpersisted passphrase fixture'
confirmation = 'unpersisted confirmation fixture'
private_shown = true
passphrase_shown = true
"#,
        )
        .unwrap();
        let (mut config, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(
            config.tools.ssh_key,
            SshKeySettings {
                algorithm: SshAlgorithm::Ecdsa,
                curve: 2,
                bits: 4096,
            }
        );
        for (algorithm, name) in [
            (SshAlgorithm::Ed25519, "ed25519"),
            (SshAlgorithm::Ecdsa, "ecdsa"),
            (SshAlgorithm::Rsa, "rsa"),
        ] {
            config.tools.ssh_key.algorithm = algorithm;
            config.save(&paths).unwrap();
            let text = fs::read_to_string(&paths.config).unwrap();
            assert!(!text.contains("unpersisted"));
            let saved: toml::Table = text.parse().unwrap();
            let ssh = saved["tools"]["ssh_key"].as_table().unwrap();
            assert_eq!(ssh.len(), 3);
            assert_eq!(ssh["algorithm"].as_str(), Some(name));
            assert_eq!(ssh["curve"].as_integer(), Some(2));
            assert_eq!(ssh["bits"].as_integer(), Some(4096));
            let (loaded, warning) = Config::load(&paths).unwrap();
            assert!(warning.is_none());
            assert_eq!(loaded, config);
        }
    }

    #[test]
    fn ssh_preferences_recover_only_the_invalid_fields() {
        let (_dir, paths) = fixture();
        for (fields, algorithm, curve, bits) in [
            (
                "algorithm = 'other'\ncurve = 2\nbits = 4096",
                SshAlgorithm::Ed25519,
                2,
                4096,
            ),
            (
                "algorithm = 'rsa'\ncurve = 3\nbits = 2048",
                SshAlgorithm::Rsa,
                0,
                2048,
            ),
            (
                "algorithm = 'ecdsa'\ncurve = 1\nbits = 1024",
                SshAlgorithm::Ecdsa,
                1,
                3072,
            ),
            (
                "algorithm = 'rsa'\ncurve = 'bad'\nbits = 4096",
                SshAlgorithm::Rsa,
                0,
                4096,
            ),
            (
                "algorithm = 2\ncurve = 1\nbits = 'bad'",
                SshAlgorithm::Ed25519,
                1,
                3072,
            ),
            (
                "algorithm = 'ecdsa'\ncurve = -1\nbits = -2048",
                SshAlgorithm::Ecdsa,
                0,
                3072,
            ),
        ] {
            fs::write(&paths.config, format!("[tools.ssh_key]\n{fields}\n")).unwrap();
            let (loaded, warning) = Config::load(&paths).unwrap();
            assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
            assert_eq!(
                loaded.tools.ssh_key,
                SshKeySettings {
                    algorithm,
                    curve,
                    bits
                }
            );
            loaded.save(&paths).unwrap();
            let (restored, warning) = Config::load(&paths).unwrap();
            assert!(warning.is_none());
            assert_eq!(restored, loaded);
        }
    }

    #[test]
    fn configs_without_ssh_preferences_keep_existing_tools_and_ssh_defaults() {
        let (_dir, paths) = fixture();
        fs::write(&paths.config, "[tools.gzip]\nlevel = 9\n").unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded.tools.gzip.level, 9);
        assert_eq!(loaded.tools.ssh_key, ToolPreferences::default().ssh_key);
    }

    #[test]
    fn invalid_image_options_only_reset_the_affected_fields() {
        let (_dir, paths) = fixture();
        fs::write(
            &paths.config,
            r#"[tools.image_compress]
quality = 0
compression = 2
resize = true
width = 20000
height = 1080
suffix = '../replace'
ico_sizes = [16, 16, 64]
custom_sizes = '20,300'
[tools.image_convert]
format = 9
quality = 'bad'
background = 2
keep_ratio = false
ico_sizes = [0, 257]
"#,
        )
        .unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
        let compress = loaded.tools.image_compress;
        assert_eq!(compress.quality, 80);
        assert_eq!(compress.compression, 2);
        assert!(compress.resize);
        assert_eq!((compress.width, compress.height), (0, 1080));
        assert_eq!(compress.suffix, "_compressed");
        assert_eq!(compress.ico_sizes, vec![16, 64]);
        assert!(compress.custom_sizes.is_empty());
        let convert = loaded.tools.image_convert;
        assert_eq!(
            (convert.format, convert.quality, convert.background),
            (1, 80, 0)
        );
        assert!(!convert.keep_ratio);
        assert_eq!(convert.ico_sizes, vec![16, 32, 48, 256]);
    }

    #[test]
    fn corrupted_config_keeps_exact_backup_before_reset() {
        let (_dir, paths) = fixture();
        for original in [&b"[window"[..], &[0xff, 0xfe, 0x80]] {
            fs::write(&paths.config, original).unwrap();
            let (_, Some(ConfigWarning::Recovered(path))) = Config::load(&paths).unwrap() else {
                panic!("缺少原始文件备份");
            };
            assert_eq!(fs::read(path).unwrap(), original);
            assert_eq!(Config::load(&paths).unwrap().0, Config::default());
        }
    }

    #[test]
    fn resetting_or_saving_cannot_overwrite_newer_schema() {
        let (_dir, paths) = fixture();
        let text = "version = 2\nnew_setting = true";
        fs::write(&paths.config, text).unwrap();
        let (loaded, warning) = Config::load(&paths).unwrap();
        assert!(matches!(warning, Some(ConfigWarning::NewerVersion(2))));
        assert!(loaded.save(&paths).is_err());
        assert!(Config::default().save(&paths).is_err());
        assert_eq!(fs::read_to_string(&paths.config).unwrap(), text);
    }
}
