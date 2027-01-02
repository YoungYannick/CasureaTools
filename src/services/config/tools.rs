use serde::{Deserialize, Serialize};

use super::{valid_baseline, valid_offset};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolPreferences {
    pub strings: StringsSettings,
    pub regex: RegexSettings,
    pub gzip: GzipSettings,
    pub lorem: LoremSettings,
    pub ssh_key: SshKeySettings,
    pub structured_data: StructuredDataSettings,
    pub units: UnitsSettings,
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
    pub connections: ConnectionsSettings,
    pub window_info: WindowInfoSettings,
    pub image_compress: ImageSettings,
    pub image_convert: ImageSettings,
    pub subnet: SubnetSettings,
    pub qr_code: QrCodeSettings,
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
pub struct RegexSettings {
    pub case_insensitive: bool,
    pub multi_line: bool,
    pub dot_newline: bool,
    pub ignore_whitespace: bool,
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
pub struct StructuredDataSettings {
    pub indent: u8,
    pub compact: bool,
    pub output: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnitsSettings {
    pub group: u8,
    pub unit: u8,
    pub root_size: String,
    pub parent_size: String,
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
pub struct SubnetSettings {
    pub full_groups: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QrCodeSettings {
    pub mode: u8,
    pub level: u8,
    pub scale: u32,
    pub quiet: u32,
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
    pub mode: PortMode,
    pub protocol: PortProtocol,
    pub local_ports: String,
    pub target: String,
    pub ports: String,
    pub concurrency: u16,
    pub timeout_ms: u16,
    pub service_type: bool,
    pub port_description: bool,
    pub service_version: bool,
    pub http_status: bool,
    pub server_header: bool,
    pub tls_protocol: bool,
    pub http_features: bool,
    pub response_summary: bool,
}

impl OpenPortSettings {
    pub const DEFAULT_PORTS: &'static str = "1-65535";
    pub const DEFAULT_CONCURRENCY: u16 = 200;
    pub const MAX_CONCURRENCY: u16 = 1024;
    pub const DEFAULT_TIMEOUT_MS: u16 = 350;
    pub const MIN_TIMEOUT_MS: u16 = 100;
    pub const MAX_TIMEOUT_MS: u16 = 5000;
    pub const MAX_TARGET_LEN: usize = 4096;
    pub const MAX_PORTS_LEN: usize = 8192;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectionsSettings {
    pub refresh_seconds: u8,
}

impl ConnectionsSettings {
    // 0 表示暂停，配置保存实际秒数而不是下拉框下标
    pub const INTERVALS: [u8; 5] = [0, 1, 2, 5, 10];

    pub fn interval_index(&self) -> i32 {
        Self::INTERVALS
            .iter()
            .position(|&s| s == self.refresh_seconds)
            .unwrap_or(2) as i32
    }

    pub fn set_interval_index(&mut self, index: i32) {
        if let Some(&seconds) = Self::INTERVALS.get(index as usize) {
            self.refresh_seconds = seconds;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowInfoSettings {
    pub top_only: bool,
    pub hexadecimal: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortMode {
    #[default]
    Local,
    Remote,
}

impl PortMode {
    pub fn index(self) -> i32 {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
        }
    }

    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Local),
            1 => Some(Self::Remote),
            _ => None,
        }
    }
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
            regex: RegexSettings {
                case_insensitive: false,
                multi_line: false,
                dot_newline: false,
                ignore_whitespace: false,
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
            structured_data: StructuredDataSettings {
                indent: 2,
                compact: false,
                output: 1,
            },
            units: UnitsSettings {
                group: 0,
                unit: 0,
                root_size: "16".into(),
                parent_size: "16".into(),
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
                mode: PortMode::Local,
                protocol: PortProtocol::All,
                local_ports: String::new(),
                target: String::new(),
                ports: OpenPortSettings::DEFAULT_PORTS.into(),
                concurrency: OpenPortSettings::DEFAULT_CONCURRENCY,
                timeout_ms: OpenPortSettings::DEFAULT_TIMEOUT_MS,
                service_type: true,
                port_description: true,
                service_version: true,
                http_status: true,
                server_header: true,
                tls_protocol: true,
                http_features: true,
                response_summary: true,
            },
            connections: ConnectionsSettings { refresh_seconds: 2 },
            window_info: WindowInfoSettings {
                top_only: false,
                hexadecimal: true,
            },
            image_compress: ImageSettings::new("_compressed"),
            image_convert: ImageSettings::new("_converted"),
            subnet: SubnetSettings { full_groups: false },
            qr_code: QrCodeSettings {
                mode: 0,
                level: 1,
                scale: 8,
                quiet: 4,
            },
        }
    }
}

impl ToolPreferences {
    pub(super) fn validate(&mut self) -> bool {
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
        if !matches!(self.structured_data.indent, 2 | 4 | 8) {
            self.structured_data.indent = defaults.structured_data.indent;
            invalid = true;
        }
        if self.structured_data.output > 2 {
            self.structured_data.output = defaults.structured_data.output;
            invalid = true;
        }
        if self.units.group > 2 {
            self.units.group = defaults.units.group;
            invalid = true;
        }
        let unit_count = match self.units.group {
            0 => 13,
            1 => 14,
            _ => 3,
        };
        if self.units.unit >= unit_count {
            self.units.unit = defaults.units.unit;
            invalid = true;
        }
        if !valid_baseline(&self.units.root_size) {
            self.units.root_size = defaults.units.root_size.clone();
            invalid = true;
        }
        if !valid_baseline(&self.units.parent_size) {
            self.units.parent_size = defaults.units.parent_size.clone();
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
        if !(1..=OpenPortSettings::MAX_CONCURRENCY).contains(&self.open_port.concurrency) {
            self.open_port.concurrency = defaults.open_port.concurrency;
            invalid = true;
        }
        if !(OpenPortSettings::MIN_TIMEOUT_MS..=OpenPortSettings::MAX_TIMEOUT_MS)
            .contains(&self.open_port.timeout_ms)
        {
            self.open_port.timeout_ms = defaults.open_port.timeout_ms;
            invalid = true;
        }
        if self.open_port.local_ports.len() > OpenPortSettings::MAX_PORTS_LEN {
            self.open_port.local_ports = defaults.open_port.local_ports.clone();
            invalid = true;
        }
        if self.open_port.target.len() > OpenPortSettings::MAX_TARGET_LEN {
            self.open_port.target = defaults.open_port.target.clone();
            invalid = true;
        }
        if self.open_port.ports.len() > OpenPortSettings::MAX_PORTS_LEN {
            self.open_port.ports = defaults.open_port.ports.clone();
            invalid = true;
        }
        if !ConnectionsSettings::INTERVALS.contains(&self.connections.refresh_seconds) {
            self.connections.refresh_seconds = defaults.connections.refresh_seconds;
            invalid = true;
        }
        invalid |= self.image_compress.validate(&defaults.image_compress);
        invalid |= self.image_convert.validate(&defaults.image_convert);
        if self.qr_code.mode > 1 {
            self.qr_code.mode = defaults.qr_code.mode;
            invalid = true;
        }
        if self.qr_code.level > 3 {
            self.qr_code.level = defaults.qr_code.level;
            invalid = true;
        }
        if !(1..=64).contains(&self.qr_code.scale) {
            self.qr_code.scale = defaults.qr_code.scale;
            invalid = true;
        }
        if self.qr_code.quiet > 16 {
            self.qr_code.quiet = defaults.qr_code.quiet;
            invalid = true;
        }
        invalid
    }
}
