use super::*;
use crate::services::locale::default_locale;
use crate::services::path_service::fixture;
use std::fs;

fn load_clean(paths: &Paths) -> Config {
    let (config, warning) = Config::load(paths).unwrap();
    assert!(warning.is_none(), "{warning:?}");
    config
}

fn load_invalid_fields(paths: &Paths, text: &str) -> Config {
    fs::write(&paths.config, text).unwrap();
    let (config, warning) = Config::load(paths).unwrap();
    assert!(matches!(warning, Some(ConfigWarning::InvalidFields)));
    config
}

fn assert_round_trip(paths: &Paths, config: &Config) {
    config.save(paths).unwrap();
    assert_eq!(&load_clean(paths), config);
}

#[test]
fn first_launch_and_preferences_round_trip() {
    let (_dir, paths) = fixture();
    let mut config = load_clean(&paths);
    assert!(paths.config.is_file());
    assert!(config.pure_black);
    assert!(config.tray.enabled);
    assert!(!config.tray.close_to_tray);
    assert_eq!(config.locale, default_locale());
    assert!(config.hotkeys.color_picker.is_empty());
    config.hotkeys.color_picker = "Ctrl+Shift+C".into();
    config.tools.proxy.timeout_seconds = 120;
    config.theme = Theme::Dark;
    config.tray.close_to_tray = true;
    config.window.x = Some(-1340);
    config.window.y = Some(50);
    config.sidebar.collapsed = true;
    config.sidebar.pinned = false;
    config.tools.password.length = 24;
    config.tools.structured_data.output = 2;
    config.tools.regex.case_insensitive = true;
    config.tools.regex.multi_line = true;
    config.tools.regex.dot_newline = true;
    config.tools.regex.ignore_whitespace = true;
    config.tools.units.group = 2;
    config.tools.units.unit = 2;
    config.tools.units.root_size = "18".into();
    config.tools.units.parent_size = "24".into();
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
    config.tools.subnet.full_groups = true;
    config.tools.qr_code.mode = 1;
    config.tools.qr_code.level = 3;
    config.tools.qr_code.scale = 12;
    config.tools.qr_code.quiet = 2;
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
    assert_round_trip(&paths, &config);
}

#[test]
fn port_preferences_round_trip_and_recover_invalid_fields() {
    let (_dir, paths) = fixture();
    let mut config = load_clean(&paths);
    config.tools.open_port.mode = PortMode::Remote;
    config.tools.open_port.protocol = PortProtocol::Tcp;
    config.tools.open_port.local_ports = "80,443,8000-8100".into();
    config.tools.open_port.target = "127.0.0.1, 192.168.1.0/24, example.com".into();
    config.tools.open_port.ports = "22,80,443,8000-8002".into();
    config.tools.open_port.concurrency = OpenPortSettings::MAX_CONCURRENCY;
    config.tools.open_port.timeout_ms = OpenPortSettings::MAX_TIMEOUT_MS;
    config.tools.open_port.service_type = true;
    config.tools.open_port.port_description = false;
    config.tools.open_port.service_version = true;
    config.tools.open_port.http_status = true;
    config.tools.open_port.server_header = true;
    config.tools.open_port.tls_protocol = true;
    config.tools.open_port.http_features = true;
    config.tools.open_port.response_summary = true;
    assert_round_trip(&paths, &config);

    let loaded = load_invalid_fields(
        &paths,
        &format!(
            "[tools.open_port]
mode = 'remote'
protocol = 'udp'
local_ports = '{}'
target = '{}'
ports = '{}'
concurrency = 0
timeout_ms = 99
service_type = true
port_description = false
service_version = false
http_status = true
server_header = false
tls_protocol = true
http_features = false
response_summary = true
",
            "x".repeat(OpenPortSettings::MAX_PORTS_LEN + 1),
            "x".repeat(OpenPortSettings::MAX_TARGET_LEN + 1),
            "x".repeat(OpenPortSettings::MAX_PORTS_LEN + 1),
        ),
    );
    assert_eq!(loaded.tools.open_port.mode, PortMode::Remote);
    assert_eq!(loaded.tools.open_port.protocol, PortProtocol::Udp);
    assert_eq!(loaded.tools.open_port.local_ports, "");
    assert_eq!(loaded.tools.open_port.target, "");
    assert_eq!(
        loaded.tools.open_port.ports,
        OpenPortSettings::DEFAULT_PORTS
    );
    assert_eq!(
        loaded.tools.open_port.concurrency,
        OpenPortSettings::DEFAULT_CONCURRENCY
    );
    assert_eq!(
        loaded.tools.open_port.timeout_ms,
        OpenPortSettings::DEFAULT_TIMEOUT_MS
    );
    assert!(loaded.tools.open_port.service_type);
    assert!(!loaded.tools.open_port.port_description);
    assert!(!loaded.tools.open_port.service_version);
    assert!(loaded.tools.open_port.http_status);
    assert!(!loaded.tools.open_port.server_header);
    assert!(loaded.tools.open_port.tls_protocol);
    assert!(!loaded.tools.open_port.http_features);
    assert!(loaded.tools.open_port.response_summary);
    assert_round_trip(&paths, &loaded);

    let loaded = load_invalid_fields(
        &paths,
        "[tools.open_port]
mode = 'other'
protocol = 'icmp'
",
    );
    assert_eq!(loaded.tools.open_port.mode, PortMode::Local);
    assert_eq!(loaded.tools.open_port.protocol, PortProtocol::All);
    assert!(loaded.tools.open_port.port_description);
    assert_round_trip(&paths, &loaded);
}

#[test]
fn legacy_json_yaml_preferences_migrate_to_structured_data() {
    let (_dir, paths) = fixture();
    fs::write(
        &paths.config,
        "[tools.json_yaml]\nindent = 4\ncompact = true\n",
    )
    .unwrap();
    let config = load_clean(&paths);
    assert_eq!(config.tools.structured_data.indent, 4);
    assert!(config.tools.structured_data.compact);
    assert_round_trip(&paths, &config);
    let saved: toml::Table = fs::read_to_string(&paths.config).unwrap().parse().unwrap();
    let tools = saved["tools"].as_table().unwrap();
    assert!(tools.contains_key("structured_data"));
    assert!(!tools.contains_key("json_yaml"));
}

#[test]
fn regex_and_units_preferences_recover_invalid_values() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
        "[tools.regex]
case_insensitive = 'yes'
multi_line = true
dot_newline = false
ignore_whitespace = true
[tools.units]
group = 3
unit = 99
root_size = '0'
parent_size = 'abc'
",
    );
    assert!(!loaded.tools.regex.case_insensitive);
    assert!(loaded.tools.regex.multi_line);
    assert!(!loaded.tools.regex.dot_newline);
    assert!(loaded.tools.regex.ignore_whitespace);
    assert_eq!(loaded.tools.units.group, 0);
    assert_eq!(loaded.tools.units.unit, 0);
    assert_eq!(loaded.tools.units.root_size, "16");
    assert_eq!(loaded.tools.units.parent_size, "16");
    assert_round_trip(&paths, &loaded);
}

#[test]
fn config_lives_under_data_and_does_not_migrate_root_file() {
    let (_dir, paths) = fixture();
    let legacy = paths.root.join("config.toml");
    fs::write(&legacy, "locale = 'en-US'\n").unwrap();
    let loaded = load_clean(&paths);
    assert_eq!(paths.config, paths.data.join("config.toml"));
    assert!(paths.config.is_file());
    assert_eq!(loaded.locale, default_locale());
    assert_eq!(fs::read_to_string(legacy).unwrap(), "locale = 'en-US'\n");
}

#[test]
fn invalid_fields_are_localized() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
        "theme = 'other'\npure_black = false\nlocale = 'en-US'\n\
         [window]\nwidth = 1\nheight = 880\nx = -30\n\
         [sidebar]\npinned = 1\ncollapsed = true\n\
         [tools.structured_data]\nindent = 3\noutput = 9\n\
         [tools.timestamp]\nzone = 'custom'\noffset = '24:00'\n\
         [tools.radix]\nfrom_base = 1\nto_base = 37\n\
         [tools.password]\nlength = 0\ncount = 10001\n\
         [tools.uuid]\nversion = 'v6'\ncount = 0\n\
         [tools.proxy]\nconcurrency = 300\ntimeout_seconds = 0",
    );
    assert_eq!(loaded.theme, Theme::System);
    assert!(!loaded.pure_black);
    assert_eq!(loaded.locale, "en-US");
    assert_eq!((loaded.window.width, loaded.window.height), (1280, 880));
    assert!(loaded.window.x.is_none());
    assert!(loaded.sidebar.pinned && loaded.sidebar.collapsed);
    assert_eq!(loaded.tools.structured_data.indent, 2);
    assert_eq!(loaded.tools.structured_data.output, 1);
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
fn connections_save_only_refresh_seconds_and_recover_invalid_values() {
    let (_dir, paths) = fixture();
    fs::write(&paths.config, "[tools.proxy]\nconcurrency = 32\n").unwrap();
    let mut config = load_clean(&paths);
    assert_eq!(config.tools.proxy.concurrency, 32);
    assert_eq!(config.tools.proxy.timeout_seconds, 10);
    assert_eq!(config.tools.connections.refresh_seconds, 2);
    for (index, seconds) in [(0, 0), (1, 1), (2, 2), (3, 5), (4, 10)] {
        config.tools.connections.set_interval_index(index);
        config.save(&paths).unwrap();
        let saved: toml::Table = fs::read_to_string(&paths.config).unwrap().parse().unwrap();
        let connections = saved["tools"]["connections"].as_table().unwrap();
        assert_eq!(connections.len(), 1);
        assert_eq!(connections["refresh_seconds"].as_integer(), Some(seconds));
        let loaded = load_clean(&paths);
        assert_eq!(loaded.tools.connections.interval_index(), index);
        assert_eq!(loaded, config);
    }
    for value in ["3", "-1", "'5'"] {
        let loaded = load_invalid_fields(
            &paths,
            &format!(
                "[tools.proxy]\nconcurrency = 32\n[tools.connections]\nrefresh_seconds = {value}\n"
            ),
        );
        assert_eq!(loaded.tools.connections.refresh_seconds, 2);
        assert_eq!(loaded.tools.proxy.concurrency, 32);
    }
}

#[test]
fn sixth_batch_invalid_preferences_fall_back_per_field() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
        "[tools.gzip]\nlevel = 10\nencoding = 'utf16'\nreverse = true\n\
         [tools.strings]\ncategory = 1\noperation = 12\nscope = 3\nignore_case = false\n\
         [tools.lorem]\nkind = 1\ncount = 4\nprefix = true\n",
    );
    assert_eq!(loaded.tools.gzip.level, 6);
    assert_eq!(loaded.tools.gzip.encoding, TextEncoding::Utf16);
    assert_eq!(loaded.tools.strings.category, 1);
    assert_eq!(loaded.tools.strings.operation, 0);
    assert_eq!(loaded.tools.strings.scope, 0);
    assert!(!loaded.tools.strings.ignore_case);
    assert_eq!(loaded.tools.lorem.kind, 1);
    assert_eq!(loaded.tools.lorem.count, 5);
    assert!(loaded.tools.lorem.prefix);
    assert_round_trip(&paths, &loaded);
    let saved: toml::Table = fs::read_to_string(&paths.config).unwrap().parse().unwrap();
    let gzip = saved["tools"]["gzip"].as_table().unwrap();
    assert!(!gzip.contains_key("reverse"));
    assert_eq!(gzip.len(), 2);
}

#[test]
fn subnet_and_qr_preferences_recover_invalid_values() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
        "[tools.subnet]\nfull_groups = 'yes'\n[tools.qr_code]\nmode = 2\nlevel = 9\nscale = 0\nquiet = 17\n",
    );
    assert!(!loaded.tools.subnet.full_groups);
    assert_eq!(loaded.tools.qr_code.mode, 0);
    assert_eq!(loaded.tools.qr_code.level, 1);
    assert_eq!(loaded.tools.qr_code.scale, 8);
    assert_eq!(loaded.tools.qr_code.quiet, 4);
    assert_round_trip(&paths, &loaded);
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
    let mut config = load_clean(&paths);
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
        assert_round_trip(&paths, &config);
        let text = fs::read_to_string(&paths.config).unwrap();
        assert!(!text.contains("unpersisted"));
        let saved: toml::Table = text.parse().unwrap();
        let ssh = saved["tools"]["ssh_key"].as_table().unwrap();
        assert_eq!(ssh.len(), 3);
        assert_eq!(ssh["algorithm"].as_str(), Some(name));
        assert_eq!(ssh["curve"].as_integer(), Some(2));
        assert_eq!(ssh["bits"].as_integer(), Some(4096));
    }
}

#[test]
fn ssh_preferences_recover_only_the_invalid_fields() {
    let (_dir, paths) = fixture();
    for (name, curve, bits, expected) in [
        ("'other'", "2", "4096", (SshAlgorithm::Ed25519, 2, 4096)),
        ("'rsa'", "3", "2048", (SshAlgorithm::Rsa, 0, 2048)),
        ("'ecdsa'", "1", "1024", (SshAlgorithm::Ecdsa, 1, 3072)),
        ("'rsa'", "'bad'", "4096", (SshAlgorithm::Rsa, 0, 4096)),
        ("2", "1", "'bad'", (SshAlgorithm::Ed25519, 1, 3072)),
        ("'ecdsa'", "-1", "-2048", (SshAlgorithm::Ecdsa, 0, 3072)),
    ] {
        let text = format!("[tools.ssh_key]\nalgorithm = {name}\ncurve = {curve}\nbits = {bits}\n");
        let loaded = load_invalid_fields(&paths, &text);
        let ssh = &loaded.tools.ssh_key;
        assert_eq!((ssh.algorithm, ssh.curve, ssh.bits), expected, "{text}");
        assert_round_trip(&paths, &loaded);
    }
}

#[test]
fn configs_without_ssh_preferences_keep_existing_tools_and_ssh_defaults() {
    let (_dir, paths) = fixture();
    fs::write(&paths.config, "[tools.gzip]\nlevel = 9\n").unwrap();
    let loaded = load_clean(&paths);
    assert_eq!(loaded.tools.gzip.level, 9);
    assert_eq!(loaded.tools.ssh_key, ToolPreferences::default().ssh_key);
}

#[test]
fn invalid_image_options_only_reset_the_affected_fields() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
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
    );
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
fn oversized_config_is_preserved_without_recovery_or_overwrite() {
    let (_dir, paths) = fixture();
    fs::File::create(&paths.config)
        .unwrap()
        .set_len(MAX_CONFIG_BYTES + 1)
        .unwrap();

    assert_eq!(
        Config::load(&paths).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        Config::default().save(&paths).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        fs::metadata(&paths.config).unwrap().len(),
        MAX_CONFIG_BYTES + 1
    );
    assert!(fs::read_dir(&paths.data).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".toml.bak")
    }));
}

#[test]
fn serialized_config_limit_counts_escape_bytes_and_preserves_files() {
    let (_dir, paths) = fixture();
    let mut config = Config {
        locale: "\u{0001}".repeat(MAX_CONFIG_BYTES as usize / 12),
        ..Config::default()
    };
    let serialized = toml::to_string_pretty(&config).unwrap();
    assert!((serialized.len() as u64) < MAX_CONFIG_BYTES);
    config
        .locale
        .push_str(&"a".repeat(MAX_CONFIG_BYTES as usize - serialized.len()));
    assert_eq!(
        toml::to_string_pretty(&config).unwrap().len() as u64,
        MAX_CONFIG_BYTES
    );

    let mut oversized = config.clone();
    oversized.locale.push('界');
    assert!((oversized.locale.len() as u64) < MAX_CONFIG_BYTES);
    assert_eq!(
        toml::to_string_pretty(&oversized).unwrap().len() as u64,
        MAX_CONFIG_BYTES + 3
    );
    let error = oversized.save(&paths).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), default_text("startup.file_too_large"));
    assert!(!paths.config.exists());

    config.save(&paths).unwrap();
    let original = fs::read(&paths.config).unwrap();
    assert_eq!(original.len() as u64, MAX_CONFIG_BYTES);
    assert_eq!(Config::load(&paths).unwrap().0, config);
    assert_eq!(
        oversized.save(&paths).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(fs::read(&paths.config).unwrap(), original);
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

#[test]
fn invalid_hotkeys_preserve_other_preferences() {
    let (_dir, paths) = fixture();
    let loaded = load_invalid_fields(
        &paths,
        "theme = 'dark'\n[hotkeys]\ncolor_picker = 'A'\nocr = 'shift+ctrl+f9'\n",
    );
    assert_eq!(loaded.theme, Theme::Dark);
    assert!(loaded.hotkeys.color_picker.is_empty());
}
