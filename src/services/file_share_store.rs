use std::{
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{config::FileShareSettings, locale::default_text, path_service::Paths};

const SCHEMA_VERSION: u32 = 1;
const FILE_NAME: &str = "settings.json";
const BACKUP_NAME: &str = "settings.json.bak";
const MAX_SETTINGS_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Document {
    schema: u32,
    settings: FileShareSettings,
}

#[derive(Deserialize)]
struct Schema {
    schema: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadWarning {
    Recovered(String),
    Reset(String),
    InvalidFields,
    NewerVersion(u32),
    Unavailable,
}

enum Parsed {
    Missing,
    Current(Document),
    Invalid,
    Newer(u32),
}

pub fn load(paths: &Paths) -> io::Result<(FileShareSettings, Option<LoadWarning>)> {
    let primary = paths.file_share.join(FILE_NAME);
    let backup = paths.file_share.join(BACKUP_NAME);
    match parse_file(paths, &primary)? {
        Parsed::Missing => return Ok((FileShareSettings::default(), None)),
        Parsed::Newer(schema) => {
            return Ok((
                FileShareSettings::default(),
                Some(LoadWarning::NewerVersion(schema)),
            ));
        }
        Parsed::Current(document) => {
            let mut settings = document.settings;
            let invalid = settings.validate();
            return Ok((settings, invalid.then_some(LoadWarning::InvalidFields)));
        }
        Parsed::Invalid => {}
    }

    let original = paths.read_limited(&primary, MAX_SETTINGS_BYTES)?;
    let preserved = preserve_invalid(&paths.file_share, &original)?;
    let recovered = match parse_file(paths, &backup)? {
        Parsed::Current(mut document) => {
            document.settings.validate();
            Some(document.settings)
        }
        _ => None,
    };
    let from_backup = recovered.is_some();
    let settings = recovered.unwrap_or_default();
    atomic_write(paths, &primary, &serialized(&settings)?)?;
    let name = preserved.file_name().map_or_else(
        || preserved.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let warning = if from_backup {
        LoadWarning::Recovered(name)
    } else {
        LoadWarning::Reset(name)
    };
    Ok((settings, Some(warning)))
}

pub fn save(paths: &Paths, settings: &FileShareSettings) -> io::Result<()> {
    let mut settings = settings.clone();
    if settings.validate() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            default_text("share.error_save"),
        ));
    }
    let bytes = serialized(&settings)?;
    let primary = paths.file_share.join(FILE_NAME);
    let backup = paths.file_share.join(BACKUP_NAME);
    match parse_file(paths, &primary)? {
        Parsed::Missing => {}
        Parsed::Current(_) => {
            let previous = paths.read_limited(&primary, MAX_SETTINGS_BYTES)?;
            atomic_write_bytes(paths, &backup, &previous)?;
        }
        Parsed::Invalid | Parsed::Newer(_) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                default_text("share.error_save"),
            ));
        }
    }
    atomic_write(paths, &primary, &bytes)
}

fn serialized(settings: &FileShareSettings) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(&Document {
        schema: SCHEMA_VERSION,
        settings: settings.clone(),
    })
    .map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            default_text("startup.file_too_large"),
        ));
    }
    Ok(bytes)
}

fn parse_file(paths: &Paths, path: &Path) -> io::Result<Parsed> {
    let bytes = match paths.read_limited(path, MAX_SETTINGS_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Parsed::Missing),
        Err(error) => return Err(error),
    };
    let Ok(header) = serde_json::from_slice::<Schema>(&bytes) else {
        return Ok(Parsed::Invalid);
    };
    if header.schema > SCHEMA_VERSION {
        return Ok(Parsed::Newer(header.schema));
    }
    if header.schema != SCHEMA_VERSION {
        return Ok(Parsed::Invalid);
    }
    Ok(match serde_json::from_slice::<Document>(&bytes) {
        Ok(document) => Parsed::Current(document),
        Err(_) => Parsed::Invalid,
    })
}

fn preserve_invalid(directory: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut staging = tempfile::Builder::new()
        .prefix("settings-damaged-")
        .suffix(".json")
        .tempfile_in(directory)?;
    staging.write_all(bytes)?;
    staging.as_file().sync_all()?;
    staging
        .keep()
        .map(|(_, path)| path)
        .map_err(|error| error.error)
}

fn atomic_write(paths: &Paths, path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_bytes(paths, path, bytes)
}

fn atomic_write_bytes(paths: &Paths, path: &Path, bytes: &[u8]) -> io::Result<()> {
    paths.check_file(path)?;
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "missing parent"))?;
    let mut staging = NamedTempFile::new_in(directory)?;
    staging.write_all(bytes)?;
    staging.as_file().sync_all()?;
    staging.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::config::{SharedPath, SharedPathKind};
    use crate::services::path_service::fixture;
    use std::fs;

    fn settings(port: u16, name: &str) -> FileShareSettings {
        FileShareSettings {
            port,
            allow_external: true,
            trusted_cidrs: vec!["192.168.9.0/24".into()],
            log_limit: 500,
            shares: vec![SharedPath {
                id: "stable-id".into(),
                name: name.into(),
                path: r"D:\不存在但保留的引用".into(),
                kind: SharedPathKind::Directory,
                upload_enabled: false,
                enabled: true,
            }],
            ..FileShareSettings::default()
        }
    }

    #[test]
    fn references_and_policy_round_trip_without_scanning_paths() {
        let (_dir, paths) = fixture();
        let value = settings(9080, "资料");
        save(&paths, &value).unwrap();
        let (loaded, warning) = load(&paths).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded, value);
        assert!(paths.file_share.join(FILE_NAME).is_file());
        assert!(
            !fs::read_to_string(&paths.config)
                .unwrap_or_default()
                .contains("stable-id")
        );
    }

    #[test]
    fn settings_reads_stay_under_the_portable_root() {
        let (_dir, mut paths) = fixture();
        let (_outside_dir, outside) = fixture();
        let original = settings(9080, "外部资料");
        save(&outside, &original).unwrap();
        paths.file_share.clone_from(&outside.file_share);

        assert!(load(&paths).is_err());
        assert!(save(&paths, &settings(9081, "本地资料")).is_err());
        assert_eq!(load(&outside).unwrap(), (original, None));
        assert!(!outside.file_share.join(BACKUP_NAME).exists());
    }

    #[cfg(unix)]
    #[test]
    fn linked_settings_and_backup_cannot_import_external_content() {
        let (_dir, paths) = fixture();
        let (_outside_dir, outside) = fixture();
        let original = settings(9080, "外部资料");
        save(&outside, &original).unwrap();
        let external = outside.file_share.join(FILE_NAME);
        let bytes = fs::read(&external).unwrap();
        let primary = paths.file_share.join(FILE_NAME);
        let backup = paths.file_share.join(BACKUP_NAME);
        std::os::unix::fs::symlink(&external, &primary).unwrap();

        assert!(load(&paths).is_err());
        assert!(save(&paths, &settings(9081, "本地资料")).is_err());
        assert!(!backup.exists());

        fs::remove_file(&primary).unwrap();
        fs::write(&primary, b"{broken").unwrap();
        std::os::unix::fs::symlink(&external, &backup).unwrap();
        assert!(load(&paths).is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"{broken");
        assert_eq!(fs::read(&external).unwrap(), bytes);
    }

    #[test]
    fn display_log_limit_round_trips_every_dropdown_choice() {
        let (_dir, paths) = fixture();
        for (index, limit) in [200, 500, 1000].into_iter().enumerate() {
            let mut value = settings(9080 + index as u16, "日志");
            value.log_limit = limit;
            save(&paths, &value).unwrap();
            let (loaded, warning) = load(&paths).unwrap();
            assert!(warning.is_none());
            assert_eq!(loaded.log_limit, limit);
        }
    }

    #[test]
    fn damaged_file_recovers_backup_and_preserves_original_bytes() {
        let (_dir, paths) = fixture();
        save(&paths, &settings(9080, "旧资料")).unwrap();
        save(&paths, &settings(9081, "新资料")).unwrap();
        let primary = paths.file_share.join(FILE_NAME);
        fs::write(&primary, b"{broken").unwrap();
        let (loaded, warning) = load(&paths).unwrap();
        assert_eq!(loaded.port, 9080);
        let Some(LoadWarning::Recovered(name)) = warning else {
            panic!("应报告备份恢复");
        };
        assert_eq!(fs::read(paths.file_share.join(name)).unwrap(), b"{broken");
        assert_eq!(load(&paths).unwrap().1, None);
    }

    #[test]
    fn oversized_settings_and_backup_are_preserved_without_reset() {
        let (_dir, paths) = fixture();
        let primary = paths.file_share.join(FILE_NAME);
        let backup = paths.file_share.join(BACKUP_NAME);
        fs::File::create(&primary)
            .unwrap()
            .set_len(MAX_SETTINGS_BYTES + 1)
            .unwrap();

        assert_eq!(load(&paths).unwrap_err().kind(), ErrorKind::InvalidData);
        assert_eq!(
            save(&paths, &FileShareSettings::default())
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            fs::metadata(&primary).unwrap().len(),
            MAX_SETTINGS_BYTES + 1
        );
        assert!(!backup.exists());
        assert!(fs::read_dir(&paths.file_share).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("settings-damaged-")
        }));

        fs::write(&primary, b"{broken").unwrap();
        fs::File::create(&backup)
            .unwrap()
            .set_len(MAX_SETTINGS_BYTES + 1)
            .unwrap();
        assert_eq!(load(&paths).unwrap_err().kind(), ErrorKind::InvalidData);
        assert_eq!(fs::read(&primary).unwrap(), b"{broken");
        assert_eq!(fs::metadata(&backup).unwrap().len(), MAX_SETTINGS_BYTES + 1);
    }

    #[test]
    fn newer_schema_is_kept_and_cannot_be_overwritten() {
        let (_dir, paths) = fixture();
        let primary = paths.file_share.join(FILE_NAME);
        let original = br#"{"schema":99,"settings":{"port":8080,"allow_external":false,"trusted_cidrs":[],"shares":[]}}"#;
        fs::write(&primary, original).unwrap();
        let (_, warning) = load(&paths).unwrap();
        assert_eq!(warning, Some(LoadWarning::NewerVersion(99)));
        assert!(save(&paths, &FileShareSettings::default()).is_err());
        assert_eq!(fs::read(primary).unwrap(), original);
    }

    #[test]
    fn newer_schema_with_changed_settings_is_preserved_without_recovery() {
        for original in [
            br#"{"schema":99,"settings":{}}"#.as_slice(),
            br#"{"schema":99,"settings":{"port":"automatic"}}"#.as_slice(),
            br#"{"schema":99,"replacement":["changed document structure"]}"#.as_slice(),
        ] {
            let (_dir, paths) = fixture();
            let primary = paths.file_share.join(FILE_NAME);
            fs::write(&primary, original).unwrap();
            let entries = || {
                fs::read_dir(&paths.file_share)
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name())
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let before = entries();

            let (loaded, warning) = load(&paths).unwrap();
            assert_eq!(loaded, FileShareSettings::default());
            assert_eq!(warning, Some(LoadWarning::NewerVersion(99)));
            assert!(save(&paths, &FileShareSettings::default()).is_err());
            assert_eq!(fs::read(&primary).unwrap(), original);
            assert_eq!(entries(), before);
        }
    }

    #[test]
    fn serialized_settings_cannot_exceed_the_read_limit() {
        let mut value = settings(9080, "资料");
        value.shares[0].path = "\u{1}".repeat(MAX_SETTINGS_BYTES as usize / 6);
        assert_eq!(
            serialized(&value).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }

    #[test]
    fn older_documents_receive_safe_upload_defaults() {
        let (_dir, paths) = fixture();
        let primary = paths.file_share.join(FILE_NAME);
        fs::write(
            &primary,
            br#"{"schema":1,"settings":{"port":8080,"allow_external":false,"trusted_cidrs":[],"shares":[{"id":"docs","name":"docs","path":"D:\\docs","kind":"directory"}]}}"#,
        )
        .unwrap();
        let (loaded, warning) = load(&paths).unwrap();
        assert!(warning.is_none());
        assert!(!loaded.upload_enabled);
        assert!(loaded.upload_allowed_cidrs.is_empty());
        assert_eq!(loaded.upload_file_bytes, 1024 * 1024 * 1024);
        assert_eq!(loaded.upload_concurrency, 3);
        assert_eq!(loaded.log_limit, 200);
        assert!(!loaded.shares[0].upload_enabled);
        assert!(loaded.shares[0].enabled);
    }
}
