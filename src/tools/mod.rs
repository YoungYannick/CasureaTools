mod codec;
mod convert;
mod editor;
mod editor_history;
mod generate;
pub(crate) mod image;
pub(crate) mod network;
mod system;
pub(crate) mod text;
mod transform;

use crate::services::capture::CaptureService;
use crate::services::config::{
    Base64Alphabet, FileShareSettings, HashOutput, OpenPortSettings, PortMode, PortProtocol,
    SshAlgorithm, TextEncoding, TimestampZone, ToolPreferences, UrlMode, UuidVersion,
    valid_baseline,
};
use crate::services::locale::LanguageCatalog;
use crate::services::path_service::Paths;
pub use crate::services::{
    encoding::{decode, encode},
    jobs::Jobs,
};
use crate::{
    AppWindow, AsnCidr, Connections, Cron, Diff, Gzip, HashTool, I18n, ImageCodec, Lorem, OpenPort,
    Password, ProxyCheck, QrCode, Radix, Regex, SshKey, Strings, Subnet, Timestamp,
    TimestampAction, Tools, Transform, Units, UuidTool, WindowInspector,
};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{
    cell::RefCell,
    io::{Read, Write},
    path::Path,
    rc::Rc,
};

const TEXT_LIMIT: usize = 4 * 1024 * 1024;
const TEXT_LIMIT_MAX: usize = 8 * 1024 * 1024;

pub(crate) fn clamp_text_limit(limit: i32) -> usize {
    usize::try_from(limit)
        .unwrap_or_default()
        .min(TEXT_LIMIT_MAX)
}

#[derive(Debug, Clone)]
pub struct Issue {
    key: &'static str,
    args: Vec<(&'static str, String)>,
}
impl Issue {
    pub fn new(key: &'static str) -> Self {
        Self { key, args: vec![] }
    }
    pub(crate) fn key(&self) -> &'static str {
        self.key
    }
    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }
    pub fn text(&self, app: &AppWindow) -> SharedString {
        let mut s = tr(app, self.key).to_string();
        for (name, value) in &self.args {
            s = s.replace(&format!("{{{name}}}"), value);
        }
        s.into()
    }
    pub fn line(&self) -> i32 {
        self.args
            .iter()
            .find(|(name, _)| *name == "line")
            .and_then(|(_, value)| value.parse().ok())
            .unwrap_or(0)
    }
    pub(crate) fn arg(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }
    fn show(self, app: &AppWindow) {
        app.global::<Tools>().invoke_issue(self.key.into());
        app.global::<Tools>().invoke_notice(self.text(app));
    }
}

pub fn tr(app: &AppWindow, key: &str) -> SharedString {
    app.global::<I18n>().invoke_tr(key.into())
}
pub fn model<T: Clone + 'static>(vec: Vec<T>) -> ModelRc<T> {
    ModelRc::new(slint::VecModel::from(vec))
}

pub fn read(path: &Path, limit: usize) -> Result<Vec<u8>, Issue> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|_| Issue::new("tool.read"))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Issue::new("tool.read"));
    }
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Issue::new("tool.read"))?;
    if bytes.len() > limit {
        Err(Issue::new("tool.limit"))
    } else {
        Ok(bytes)
    }
}

pub fn save(path: &Path, bytes: &[u8]) -> Result<(), Issue> {
    // 在用户选择的目录写完后再替换，写入失败保留原文件
    let err = || Issue::new("tool.write");
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or_else(err)?).map_err(|_| err())?;
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| err())?;
    file.persist(path).map_err(|_| err())?;
    Ok(())
}

pub(crate) fn write_clipboard(text: &str) -> Result<(), ()> {
    #[cfg(test)]
    {
        TEST_CLIPBOARD.with(|slot| *slot.borrow_mut() = Some(text.to_owned()));
        Ok(())
    }
    #[cfg(not(test))]
    {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(text))
            .map_err(|_| ())
    }
}

fn clipboard_text() -> Result<String, ()> {
    #[cfg(test)]
    {
        TEST_CLIPBOARD.with(|slot| slot.borrow().clone().ok_or(()))
    }
    #[cfg(not(test))]
    {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.get_text())
            .map_err(|_| ())
    }
}

#[cfg(test)]
thread_local! {
    static TEST_CLIPBOARD: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn take_test_clipboard() -> Option<String> {
    TEST_CLIPBOARD.with(|slot| slot.borrow_mut().take())
}

#[cfg(test)]
pub(crate) use editor::drop_file;
#[cfg(test)]
pub(crate) use system::quick_launch::{set_test_launch_result, take_test_launch};

pub(crate) fn save_dialog(
    title: &str,
    directory: Option<&Path>,
    default_name: &str,
    filter: &str,
    extension: &str,
) -> Option<std::path::PathBuf> {
    #[cfg(test)]
    {
        let _ = (title, directory, default_name, filter, extension);
        TEST_SAVE_PATH.lock().ok().and_then(|mut slot| slot.take())
    }
    #[cfg(not(test))]
    {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(default_name)
            .add_filter(filter, &[extension]);
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        dialog.save_file()
    }
}

#[cfg(test)]
static TEST_SAVE_PATH: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

#[cfg(test)]
pub(crate) fn set_test_save_path(path: Option<std::path::PathBuf>) {
    if let Ok(mut slot) = TEST_SAVE_PATH.lock() {
        *slot = path;
    }
}

pub(crate) fn self_check() -> Result<(), &'static str> {
    text::strings::self_check().map_err(|issue| issue.key)?;
    codec::gzip::self_check().map_err(|issue| issue.key)?;
    generate::lorem::self_check().map_err(|issue| issue.key)?;
    generate::ssh_key::self_check().map_err(|issue| issue.key)?;
    network::file_share::self_check()?;
    text::markdown::self_check().map_err(|issue| issue.key)?;
    image::color_picker::self_check()?;
    Ok(())
}

pub struct ToolsSession {
    file_share: network::file_share::Session,
    color_picker: image::color_picker::Session,
}

impl ToolsSession {
    pub fn shutdown(&self) {
        self.color_picker.shutdown();
        self.file_share.shutdown();
    }

    pub fn color_picker(&self) -> image::color_picker::Session {
        self.color_picker.clone()
    }

    pub fn share_control(&self) -> network::file_share::Control {
        self.file_share.control()
    }
}

pub fn install(
    app: &AppWindow,
    jobs: &Jobs,
    preferences: &ToolPreferences,
    share_settings: &FileShareSettings,
    paths: &Paths,
    language: LanguageCatalog,
) -> ToolsSession {
    let api = app.global::<Tools>();
    api.set_encodings(model(
        crate::services::encoding::NAMES
            .into_iter()
            .map(Into::into)
            .collect(),
    ));
    let weak = app.as_weak();
    api.on_copy(move |text| weak.upgrade().is_some_and(|app| app.invoke_copy(text)));
    let weak = app.as_weak();
    api.on_paste(move |limit, error_key| {
        let limit = clamp_text_limit(limit);
        match clipboard_text() {
            Ok(text) if text.len() <= limit => text.into(),
            Ok(_) => {
                if let Some(app) = weak.upgrade() {
                    let key = if error_key.as_str().is_empty() {
                        "tool.limit"
                    } else {
                        error_key.as_str()
                    };
                    app.global::<Tools>().invoke_issue(key.into());
                    app.global::<Tools>().invoke_notice(tr(&app, key));
                }
                SharedString::default()
            }
            Err(()) => {
                if let Some(app) = weak.upgrade() {
                    Issue::new("tool.clipboard").show(&app);
                }
                SharedString::default()
            }
        }
    });
    editor::install(app, jobs);
    transform::install(app, jobs);
    convert::timestamp::install(app, jobs);
    convert::radix::install(app, jobs);
    convert::cron::install(app, jobs);
    convert::units::install(app, jobs);
    generate::hash::install(app, jobs);
    generate::password::install(app, jobs);
    generate::uuid::install(app, jobs);
    generate::lorem::install(app, jobs);
    generate::ssh_key::install(app, jobs);
    codec::gzip::install(app, jobs);
    codec::base64_image::install(app, jobs);
    codec::jwt::install(app, jobs);
    text::diff::install(app, jobs);
    text::strings::install(app, jobs);
    text::markdown::install(app, jobs, &preferences.markdown);
    text::regex::install(app, jobs);
    let file_share = network::install(app, jobs, share_settings, paths, language);
    system::install(app, jobs);
    image::install(app, jobs);
    image::qr_code::install(app, jobs);
    image::exif::install(app, jobs);
    let capture = Rc::new(RefCell::new(CaptureService::new()));
    let color_picker = image::color_picker::install(app, jobs, capture);
    sync_preferences(app, preferences);
    ToolsSession {
        file_share,
        color_picker,
    }
}

pub fn sync_preferences(app: &AppWindow, preferences: &ToolPreferences) {
    let strings = app.global::<Strings>();
    strings.set_category(preferences.strings.category as i32);
    strings.set_operation(preferences.strings.operation as i32);
    strings.set_scope(preferences.strings.scope as i32);
    strings.set_ignore_case(preferences.strings.ignore_case);
    strings.set_encoding(preferences.strings.encoding.index());
    strings.set_distribution_case(preferences.strings.distribution_case);
    let regex = app.global::<Regex>();
    regex.set_case_insensitive(preferences.regex.case_insensitive);
    regex.set_multi_line(preferences.regex.multi_line);
    regex.set_dot_newline(preferences.regex.dot_newline);
    regex.set_ignore_whitespace(preferences.regex.ignore_whitespace);
    let gzip = app.global::<Gzip>();
    gzip.set_encoding(preferences.gzip.encoding.index());
    gzip.set_level(preferences.gzip.level as i32);
    let lorem = app.global::<Lorem>();
    lorem.set_kind(preferences.lorem.kind as i32);
    lorem.set_count(preferences.lorem.count.to_string().into());
    lorem.set_prefix(preferences.lorem.prefix);
    let ssh = app.global::<SshKey>();
    ssh.set_algorithm(preferences.ssh_key.algorithm.index());
    ssh.set_curve(preferences.ssh_key.curve as i32);
    ssh.set_bits(match preferences.ssh_key.bits {
        2048 => 0,
        4096 => 2,
        _ => 1,
    });
    let transform = app.global::<Transform>();
    transform.set_document_indent(match preferences.structured_data.indent {
        4 => 1,
        8 => 2,
        _ => 0,
    });
    transform.set_document_compact(preferences.structured_data.compact);
    transform.set_document_output(preferences.structured_data.output as i32);
    transform.set_url_mode(preferences.url.mode.index());
    transform.set_url_encoding(preferences.url.encoding.index());
    transform.set_base64_mode(preferences.base64_text.alphabet.index());
    transform.set_base64_encoding(preferences.base64_text.encoding.index());
    transform.set_base64_padding(preferences.base64_text.padding);
    transform.set_base64_columns(match preferences.base64_text.columns {
        64 => 1,
        76 => 2,
        _ => 0,
    });
    let units = app.global::<Units>();
    units.set_group(preferences.units.group as i32);
    units.set_unit(preferences.units.unit as i32);
    units.set_root_size(preferences.units.root_size.as_str().into());
    units.set_parent_size(preferences.units.parent_size.as_str().into());
    units.invoke_changed();

    let timestamp = app.global::<Timestamp>();
    timestamp.set_zone(preferences.timestamp.zone.index());
    if !preferences.timestamp.offset.is_empty() {
        timestamp.set_offset(preferences.timestamp.offset.as_str().into());
    }
    timestamp.set_millis(preferences.timestamp.millis);
    timestamp.invoke_update(TimestampAction::Options);

    let radix = app.global::<Radix>();
    radix.set_from_base(preferences.radix.from_base as i32);
    radix.set_to_base(preferences.radix.to_base as i32);
    radix.set_upper(preferences.radix.upper);

    app.global::<Cron>()
        .set_dialect(preferences.cron.dialect as i32);
    app.global::<ImageCodec>()
        .set_uri(preferences.base64_image.data_uri);

    let hash = app.global::<HashTool>();
    hash.set_file_mode(preferences.hash.file_mode);
    hash.set_hmac(preferences.hash.hmac);
    hash.set_encoding(preferences.hash.encoding.index());
    hash.set_output(preferences.hash.output.index());

    let password = app.global::<Password>();
    password.set_size(preferences.password.length.to_string().into());
    password.set_count(preferences.password.count.to_string().into());
    password.set_upper(preferences.password.upper);
    password.set_lower(preferences.password.lower);
    password.set_digits(preferences.password.digits);
    password.set_symbols(preferences.password.symbols);
    password.set_special(preferences.password.special.as_str().into());
    password.set_exclude(preferences.password.exclude.as_str().into());
    password.set_avoid_similar(preferences.password.avoid_similar);
    password.set_require_all(preferences.password.require_all);
    password.set_shown(preferences.password.shown);

    let uuid = app.global::<UuidTool>();
    uuid.set_version(preferences.uuid.version.index());
    uuid.set_count(preferences.uuid.count.to_string().into());
    uuid.set_upper(preferences.uuid.upper);
    uuid.set_hyphens(preferences.uuid.hyphens);
    uuid.set_braces(preferences.uuid.braces);

    let diff = app.global::<Diff>();
    diff.set_encoding(preferences.diff.encoding.index());
    diff.set_ignore_case(preferences.diff.ignore_case);
    diff.set_trim(preferences.diff.trim);
    diff.set_normalize(preferences.diff.normalize);
    diff.set_filtered(preferences.diff.filtered);
    diff.set_sync(preferences.diff.sync);
    text::markdown::sync_preferences(app, &preferences.markdown);

    app.global::<ProxyCheck>()
        .set_concurrency(preferences.proxy.concurrency.to_string().into());
    app.global::<ProxyCheck>()
        .set_timeout(preferences.proxy.timeout_seconds.to_string().into());
    app.global::<AsnCidr>().set_large(preferences.asn.large);
    let open_port = app.global::<OpenPort>();
    open_port.set_mode(preferences.open_port.mode.index());
    open_port.set_protocol(preferences.open_port.protocol.index());
    open_port.set_filter(preferences.open_port.local_ports.as_str().into());
    open_port.set_target(preferences.open_port.target.as_str().into());
    open_port.set_ports(preferences.open_port.ports.as_str().into());
    open_port.set_concurrency(preferences.open_port.concurrency.to_string().into());
    open_port.set_timeout(preferences.open_port.timeout_ms.to_string().into());
    open_port.set_service_type(preferences.open_port.service_type);
    open_port.set_port_description(preferences.open_port.port_description);
    open_port.set_service_version(preferences.open_port.service_version);
    open_port.set_http_status(preferences.open_port.http_status);
    open_port.set_server_header(preferences.open_port.server_header);
    open_port.set_tls_protocol(preferences.open_port.tls_protocol);
    open_port.set_http_features(preferences.open_port.http_features);
    open_port.set_response_summary(preferences.open_port.response_summary);
    open_port.invoke_relabel();
    app.global::<Connections>()
        .set_interval_index(preferences.connections.interval_index());
    app.global::<WindowInspector>()
        .set_top_only(preferences.window_info.top_only);
    app.global::<WindowInspector>()
        .set_hexadecimal(preferences.window_info.hexadecimal);
    image::sync_preferences(app, preferences);
    app.global::<Subnet>()
        .set_full_groups(preferences.subnet.full_groups);
    app.global::<Subnet>().invoke_changed();
    let qr = app.global::<QrCode>();
    qr.set_mode(preferences.qr_code.mode as i32);
    qr.set_level(preferences.qr_code.level as i32);
    qr.set_scale_text(preferences.qr_code.scale.to_string().into());
    qr.set_quiet_text(preferences.qr_code.quiet.to_string().into());
    qr.invoke_changed();
}

pub fn update_preferences(app: &AppWindow, preferences: &mut ToolPreferences) {
    let strings = app.global::<Strings>();
    if (0..=1).contains(&strings.get_category()) {
        preferences.strings.category = strings.get_category() as u8;
    }
    let operation = strings.get_operation();
    if (0..=if preferences.strings.category == 0 {
        12
    } else {
        4
    })
        .contains(&operation)
    {
        preferences.strings.operation = operation as u8;
    }
    if (0..=1).contains(&strings.get_scope()) {
        preferences.strings.scope = strings.get_scope() as u8;
    }
    preferences.strings.ignore_case = strings.get_ignore_case();
    preferences.strings.distribution_case = strings.get_distribution_case();
    let regex = app.global::<Regex>();
    preferences.regex.case_insensitive = regex.get_case_insensitive();
    preferences.regex.multi_line = regex.get_multi_line();
    preferences.regex.dot_newline = regex.get_dot_newline();
    preferences.regex.ignore_whitespace = regex.get_ignore_whitespace();
    if let Some(encoding) = TextEncoding::from_index(strings.get_encoding()) {
        preferences.strings.encoding = encoding;
    }
    let gzip = app.global::<Gzip>();
    if let Some(encoding) = TextEncoding::from_index(gzip.get_encoding()) {
        preferences.gzip.encoding = encoding;
    }
    if (1..=9).contains(&gzip.get_level()) {
        preferences.gzip.level = gzip.get_level() as u8;
    }
    let lorem = app.global::<Lorem>();
    if (0..=2).contains(&lorem.get_kind()) {
        preferences.lorem.kind = lorem.get_kind() as u8;
    }
    preferences.lorem.prefix = lorem.get_prefix();
    let maximum = match preferences.lorem.kind {
        0 => 1000,
        1 => 100_000,
        _ => 10_000,
    };
    let minimum = if preferences.lorem.kind == 1 && preferences.lorem.prefix {
        5
    } else {
        1
    };
    if let Ok(count) = lorem.get_count().trim().parse::<u32>()
        && (minimum..=maximum).contains(&count)
    {
        preferences.lorem.count = count;
    }
    let ssh = app.global::<SshKey>();
    if let Some(algorithm) = SshAlgorithm::from_index(ssh.get_algorithm()) {
        preferences.ssh_key.algorithm = algorithm;
    }
    if (0..=2).contains(&ssh.get_curve()) {
        preferences.ssh_key.curve = ssh.get_curve() as u8;
    }
    if let Some(bits) = [2048, 3072, 4096].get(ssh.get_bits() as usize) {
        preferences.ssh_key.bits = *bits;
    }
    let transform = app.global::<Transform>();
    preferences.structured_data.indent = match transform.get_document_indent() {
        1 => 4,
        2 => 8,
        _ => 2,
    };
    preferences.structured_data.compact = transform.get_document_compact();
    if (0..=2).contains(&transform.get_document_output()) {
        preferences.structured_data.output = transform.get_document_output() as u8;
    }
    if let Some(mode) = UrlMode::from_index(transform.get_url_mode()) {
        preferences.url.mode = mode;
    }
    if let Some(encoding) = TextEncoding::from_index(transform.get_url_encoding()) {
        preferences.url.encoding = encoding;
    }
    if let Some(alphabet) = Base64Alphabet::from_index(transform.get_base64_mode()) {
        preferences.base64_text.alphabet = alphabet;
    }
    if let Some(encoding) = TextEncoding::from_index(transform.get_base64_encoding()) {
        preferences.base64_text.encoding = encoding;
    }
    preferences.base64_text.padding = transform.get_base64_padding();
    preferences.base64_text.columns = match transform.get_base64_columns() {
        1 => 64,
        2 => 76,
        _ => 0,
    };
    let units = app.global::<Units>();
    if (0..=2).contains(&units.get_group()) {
        preferences.units.group = units.get_group() as u8;
    }
    let unit_count = match preferences.units.group {
        0 => 13,
        1 => 14,
        _ => 3,
    };
    let unit = units.get_unit();
    if (0..unit_count).contains(&unit) {
        preferences.units.unit = unit as u8;
    } else if i32::from(preferences.units.unit) >= unit_count {
        preferences.units.unit = 0;
    }
    if valid_baseline(&units.get_root_size()) {
        preferences.units.root_size = units.get_root_size().to_string();
    }
    if valid_baseline(&units.get_parent_size()) {
        preferences.units.parent_size = units.get_parent_size().to_string();
    }

    let timestamp = app.global::<Timestamp>();
    if let Some(zone) = TimestampZone::from_index(timestamp.get_zone()) {
        preferences.timestamp.zone = zone;
    }
    preferences.timestamp.offset = timestamp.get_offset().to_string();
    preferences.timestamp.millis = timestamp.get_millis();

    let radix = app.global::<Radix>();
    preferences.radix.from_base = radix.get_from_base() as u32;
    preferences.radix.to_base = radix.get_to_base() as u32;
    preferences.radix.upper = radix.get_upper();

    let dialect = app.global::<Cron>().get_dialect();
    if (0..=3).contains(&dialect) {
        preferences.cron.dialect = dialect as u8;
    }
    preferences.base64_image.data_uri = app.global::<ImageCodec>().get_uri();

    let hash = app.global::<HashTool>();
    preferences.hash.file_mode = hash.get_file_mode();
    preferences.hash.hmac = hash.get_hmac();
    if let Some(encoding) = TextEncoding::from_index(hash.get_encoding()) {
        preferences.hash.encoding = encoding;
    }
    if let Some(output) = HashOutput::from_index(hash.get_output()) {
        preferences.hash.output = output;
    }

    let password = app.global::<Password>();
    if let Ok(length) = password.get_size().trim().parse::<u16>()
        && (1..=1024).contains(&length)
    {
        preferences.password.length = length;
    }
    if let Ok(count) = password.get_count().trim().parse::<u32>()
        && (1..=10_000).contains(&count)
    {
        preferences.password.count = count;
    }
    preferences.password.upper = password.get_upper();
    preferences.password.lower = password.get_lower();
    preferences.password.digits = password.get_digits();
    preferences.password.symbols = password.get_symbols();
    if password.get_special().len() <= 4096 {
        preferences.password.special = password.get_special().to_string();
    }
    if password.get_exclude().len() <= 4096 {
        preferences.password.exclude = password.get_exclude().to_string();
    }
    preferences.password.avoid_similar = password.get_avoid_similar();
    preferences.password.require_all = password.get_require_all();
    preferences.password.shown = password.get_shown();

    let uuid = app.global::<UuidTool>();
    if let Ok(count) = uuid.get_count().trim().parse::<u32>()
        && (1..=10_000).contains(&count)
    {
        preferences.uuid.count = count;
    }
    if let Some(version) = UuidVersion::from_index(uuid.get_version()) {
        preferences.uuid.version = version;
    }
    preferences.uuid.upper = uuid.get_upper();
    preferences.uuid.hyphens = uuid.get_hyphens();
    preferences.uuid.braces = uuid.get_braces();

    let diff = app.global::<Diff>();
    if let Some(encoding) = TextEncoding::from_index(diff.get_encoding()) {
        preferences.diff.encoding = encoding;
    }
    preferences.diff.ignore_case = diff.get_ignore_case();
    preferences.diff.trim = diff.get_trim();
    preferences.diff.normalize = diff.get_normalize();
    preferences.diff.filtered = diff.get_filtered();
    preferences.diff.sync = diff.get_sync();
    text::markdown::update_preferences(app, &mut preferences.markdown);

    if let Ok(concurrency) = app
        .global::<ProxyCheck>()
        .get_concurrency()
        .trim()
        .parse::<u16>()
        && (1..=256).contains(&concurrency)
    {
        preferences.proxy.concurrency = concurrency;
    }
    if let Ok(timeout) = app
        .global::<ProxyCheck>()
        .get_timeout()
        .trim()
        .parse::<u16>()
        && (1..=120).contains(&timeout)
    {
        preferences.proxy.timeout_seconds = timeout;
    }
    preferences.asn.large = app.global::<AsnCidr>().get_large();
    let open_port = app.global::<OpenPort>();
    if let Some(mode) = PortMode::from_index(open_port.get_mode()) {
        preferences.open_port.mode = mode;
    }
    if let Some(protocol) = PortProtocol::from_index(open_port.get_protocol()) {
        preferences.open_port.protocol = protocol;
    }
    let filter = open_port.get_filter();
    if filter.len() <= OpenPortSettings::MAX_PORTS_LEN {
        preferences.open_port.local_ports = filter.to_string();
    }
    let target = open_port.get_target();
    if target.len() <= OpenPortSettings::MAX_TARGET_LEN {
        preferences.open_port.target = target.to_string();
    }
    let ports = open_port.get_ports();
    if ports.len() <= OpenPortSettings::MAX_PORTS_LEN {
        preferences.open_port.ports = ports.to_string();
    }
    if let Ok(concurrency) = open_port.get_concurrency().trim().parse::<u16>()
        && (1..=OpenPortSettings::MAX_CONCURRENCY).contains(&concurrency)
    {
        preferences.open_port.concurrency = concurrency;
    }
    if let Ok(timeout) = open_port.get_timeout().trim().parse::<u16>()
        && (OpenPortSettings::MIN_TIMEOUT_MS..=OpenPortSettings::MAX_TIMEOUT_MS).contains(&timeout)
    {
        preferences.open_port.timeout_ms = timeout;
    }
    preferences.open_port.service_type = open_port.get_service_type();
    preferences.open_port.port_description = open_port.get_port_description();
    preferences.open_port.service_version = open_port.get_service_version();
    preferences.open_port.http_status = open_port.get_http_status();
    preferences.open_port.server_header = open_port.get_server_header();
    preferences.open_port.tls_protocol = open_port.get_tls_protocol();
    preferences.open_port.http_features = open_port.get_http_features();
    preferences.open_port.response_summary = open_port.get_response_summary();
    preferences
        .connections
        .set_interval_index(app.global::<Connections>().get_interval_index());
    preferences.window_info.top_only = app.global::<WindowInspector>().get_top_only();
    preferences.window_info.hexadecimal = app.global::<WindowInspector>().get_hexadecimal();
    image::update_preferences(app, preferences);
    preferences.subnet.full_groups = app.global::<Subnet>().get_full_groups();
    let qr = app.global::<QrCode>();
    if (0..=1).contains(&qr.get_mode()) {
        preferences.qr_code.mode = qr.get_mode() as u8;
    }
    if (0..=3).contains(&qr.get_level()) {
        preferences.qr_code.level = qr.get_level() as u8;
    }
    if let Ok(scale) = qr.get_scale_text().trim().parse::<u32>()
        && (1..=64).contains(&scale)
    {
        preferences.qr_code.scale = scale;
    }
    if let Ok(quiet) = qr.get_quiet_text().trim().parse::<u32>()
        && quiet <= 16
    {
        preferences.qr_code.quiet = quiet;
    }
}

// Winit 为同一次拖放逐个发送文件事件，合并后再提交给对应页面
#[derive(Default)]
pub struct Drops {
    timer: slint::Timer,
    paths: std::rc::Rc<std::cell::RefCell<Vec<std::path::PathBuf>>>,
    x: f32,
}
impl Drops {
    pub fn handle(
        &mut self,
        app: &AppWindow,
        jobs: &Jobs,
        event: &slint::winit_030::winit::event::WindowEvent,
    ) {
        use slint::winit_030::winit::event::WindowEvent;
        let path = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.x = position.x as f32 / app.window().scale_factor();
                return;
            }
            WindowEvent::DroppedFile(path) => path,
            _ => return,
        };
        let page = app.get_page().id;
        let right = self.x > app.get_split_x();
        let paths = self.paths.clone();
        if paths.borrow().len() <= 256 {
            paths.borrow_mut().push(path.clone());
        }
        let jobs = jobs.clone();
        let weak = app.as_weak();
        self.timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(65),
            move || {
                let files = paths.take();
                let Some(app) = weak.upgrade() else { return };
                if app.get_page().id != page {
                    return;
                }
                let slot = match page.as_str() {
                    "strings" if !right => "strings.source",
                    "diff" if right => "diff-right",
                    "diff" => "diff-left",
                    "regex" => "regex-text",
                    "base64_image"
                        if right
                            && files.iter().all(|p| {
                                p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"))
                            }) =>
                    {
                        "base64_image-text"
                    }
                    id if right && transform::supports(id) => &format!("{id}-result"),
                    id if transform::supports(id) => id,
                    id => {
                        jobs.dispatch(&app, id, files);
                        return;
                    }
                };
                if page == "diff" && files.len() == 2 {
                    editor::drop_file(&app, &jobs, "diff-left", files[0].clone());
                    editor::drop_file(&app, &jobs, "diff-right", files[1].clone());
                } else if let [path] = files.as_slice() {
                    editor::drop_file(&app, &jobs, slot, path.clone());
                } else {
                    Issue::new("tool.single").show(&app);
                }
            },
        );
    }
}
