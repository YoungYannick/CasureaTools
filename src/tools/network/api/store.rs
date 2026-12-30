use super::model::*;
use crate::services::path_service::Paths;
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const FILE: &str = "workspace.json";
const BACKUP: &str = "workspace.json.bak";
const MAX_BYTES: u64 = 32 * MIB;

#[derive(Default)]
struct WorkspaceBytes(Vec<u8>);

impl Write for WorkspaceBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_BYTES as usize - self.0.len() {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn failure(code: &str, field: &str, detail: impl Into<String>) -> ApiError {
    ApiError::new(code, field, detail)
}

fn checked_dir(path: &Path, create: bool) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(failure(
                "api.path",
                "api.error_storage",
                "api.error_path_forbidden",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => {
            fs::create_dir(path).map_err(|_| {
                failure(
                    "api.storage",
                    "api.error_storage",
                    "api.error_storage_create",
                )
            })?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(failure(
                "api.storage",
                "api.error_storage",
                "api.error_storage_missing",
            ));
        }
        Err(_) => {
            return Err(failure(
                "api.storage",
                "api.error_storage",
                "api.error_storage_unavailable",
            ));
        }
    }
    if dunce::canonicalize(path).ok().as_deref() != Some(path) {
        return Err(failure(
            "api.path",
            "api.error_storage",
            "api.error_path_forbidden",
        ));
    }
    Ok(())
}

fn validate(workspace: &Workspace) -> Result<()> {
    if workspace.schema != SCHEMA {
        return Err(failure(
            "api.schema",
            "api.error_workspace",
            "api.error_schema",
        ));
    }
    let mut ids = HashSet::from(["@unfiled", "@up", "@down"]);
    for folder in &workspace.folders {
        if folder.id.trim().is_empty() || !ids.insert(folder.id.as_str()) {
            return Err(failure(
                "api.integrity",
                "api.error_workspace",
                "api.error_duplicate_ids",
            ));
        }
        if folder.name.trim().is_empty()
            || folder.name.chars().count() > 200
            || folder.name.contains('\0')
        {
            return Err(failure(
                "api.name",
                "api.folder",
                "api.error_invalid_folder_name",
            ));
        }
    }
    for saved in &workspace.requests {
        if saved.id.trim().is_empty() || !ids.insert(saved.id.as_str()) {
            return Err(failure(
                "api.integrity",
                "api.error_workspace",
                "api.error_duplicate_ids",
            ));
        }
        if saved.request.name.chars().count() > 200 || saved.request.name.contains('\0') {
            return Err(failure(
                "api.name",
                "api.request",
                "api.error_invalid_request_name",
            ));
        }
        if saved
            .folder_id
            .as_ref()
            .is_some_and(|id| !workspace.folders.iter().any(|folder| &folder.id == id))
        {
            return Err(failure(
                "api.reference",
                "api.folder",
                "api.error_folder_reference",
            ));
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    gate: std::sync::Arc<Mutex<()>>,
}

impl Store {
    pub fn open(paths: &Paths) -> Result<Self> {
        checked_dir(&paths.root, false)?;
        checked_dir(&paths.data, false)?;
        let root = paths.data.join("api");
        checked_dir(&root, true)?;
        Ok(Self {
            root,
            gate: Default::default(),
        })
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.root
    }

    fn check(&self) -> Result<()> {
        checked_dir(
            self.root.parent().ok_or_else(|| {
                failure("api.path", "api.error_storage", "api.error_storage_missing")
            })?,
            false,
        )?;
        checked_dir(&self.root, false)
    }

    fn checked_file(&self, path: &Path) -> Result<()> {
        self.check()?;
        match fs::symlink_metadata(path) {
            Ok(meta)
                if meta.is_file()
                    && !meta.file_type().is_symlink()
                    && dunce::canonicalize(path).ok().as_deref() == Some(path) =>
            {
                Ok(())
            }
            Ok(_) => Err(failure(
                "api.path",
                "api.error_workspace",
                "api.error_path_forbidden",
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(failure(
                "api.storage",
                "api.error_workspace",
                "api.error_workspace_unavailable",
            )),
        }
    }

    pub fn load(&self) -> Result<Workspace> {
        self.check()?;
        let path = self.root.join(FILE);
        self.checked_file(&path)?;
        let mut bytes = Vec::new();
        match fs::File::open(&path) {
            Ok(file) => {
                file.take(MAX_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| {
                        failure(
                            "api.read",
                            "api.error_workspace",
                            "api.error_workspace_read",
                        )
                    })?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Workspace::default());
            }
            Err(_) => {
                return Err(failure(
                    "api.read",
                    "api.error_workspace",
                    "api.error_workspace_read",
                ));
            }
        }
        if bytes.len() as u64 > MAX_BYTES {
            return Err(failure(
                "api.limit",
                "api.error_workspace",
                "api.error_workspace_limit",
            ));
        }
        let mut workspace: Workspace = serde_json::from_slice(&bytes).map_err(|_| {
            failure(
                "api.corrupt",
                "api.error_workspace",
                "api.error_workspace_corrupt",
            )
        })?;
        validate(&workspace)?;
        let tab = Tab::default();
        workspace.active_tab = tab.id.clone();
        workspace.tabs = vec![tab];
        Ok(workspace)
    }

    pub fn save(&self, workspace: &Workspace) -> Result<()> {
        self.check()?;
        validate(workspace)?;
        let _gate = self
            .gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut bytes = WorkspaceBytes::default();
        serde_json::to_writer_pretty(&mut bytes, workspace).map_err(|error| {
            if error.io_error_kind() == Some(std::io::ErrorKind::FileTooLarge) {
                return failure(
                    "api.limit",
                    "api.error_workspace",
                    "api.error_workspace_limit",
                );
            }
            failure(
                "api.write",
                "api.error_workspace",
                "api.error_workspace_write",
            )
        })?;
        let path = self.root.join(FILE);
        let backup = self.root.join(BACKUP);
        self.checked_file(&path)?;
        self.checked_file(&backup)?;
        let mut pending = tempfile::NamedTempFile::new_in(&self.root).map_err(|_| {
            failure(
                "api.write",
                "api.error_workspace",
                "api.error_workspace_write",
            )
        })?;
        pending
            .write_all(&bytes.0)
            .and_then(|_| pending.as_file().sync_all())
            .map_err(|_| {
                failure(
                    "api.write",
                    "api.error_workspace",
                    "api.error_workspace_write",
                )
            })?;
        if path.exists() {
            let mut previous = fs::File::open(&path)
                .map_err(|_| failure("api.read", "api.error_backup", "api.error_backup_read"))?;
            let mut backup_file = tempfile::NamedTempFile::new_in(&self.root)
                .map_err(|_| failure("api.write", "api.error_backup", "api.error_backup_write"))?;
            std::io::copy(&mut previous, &mut backup_file)
                .and_then(|_| backup_file.as_file().sync_all())
                .map_err(|_| failure("api.write", "api.error_backup", "api.error_backup_write"))?;
            backup_file
                .persist(&backup)
                .map_err(|_| failure("api.write", "api.error_backup", "api.error_backup_write"))?;
        }
        pending.persist(&path).map_err(|_| {
            failure(
                "api.write",
                "api.error_workspace",
                "api.error_workspace_write",
            )
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_file_round_trip_keeps_only_folders_and_saved_requests() {
        let (_dir, paths) = crate::services::path_service::fixture();
        let store = Store::open(&paths).unwrap();
        let mut workspace = Workspace::default();
        workspace.folders.push(Folder {
            id: "f".into(),
            name: "Core".into(),
        });
        workspace.requests.push(SavedRequest {
            id: "r".into(),
            folder_id: Some("f".into()),
            request: Request {
                name: "Health".into(),
                url: "https://example.invalid/health".into(),
                ..Request::default()
            },
        });
        workspace.active_tab = "runtime-only".into();
        workspace.tabs[0].draft.url = "https://draft.invalid".into();
        store.save(&workspace).unwrap();
        let raw = fs::read_to_string(store.path().join(FILE)).unwrap();
        assert!(!raw.contains("runtime-only"));
        assert!(!raw.contains("draft.invalid"));
        workspace.requests[0].request.name = "Health updated".into();
        store.save(&workspace).unwrap();
        workspace.requests[0].request.name = "Health third".into();
        store.save(&workspace).unwrap();
        let backup = fs::read_to_string(store.path().join(BACKUP)).unwrap();
        assert!(backup.contains("Health updated"));
        let loaded = store.load().unwrap();
        assert_eq!(loaded.folders[0].name, "Core");
        assert_eq!(loaded.requests[0].request.name, "Health third");
        assert_eq!(loaded.tabs.len(), 1);
        assert!(loaded.tabs[0].draft.url.is_empty());
    }

    #[test]
    fn workspace_rejects_missing_schema_reserved_ids_and_invalid_references() {
        let (_dir, paths) = crate::services::path_service::fixture();
        let store = Store::open(&paths).unwrap();
        let path = store.path().join(FILE);
        fs::write(&path, r#"{"folders":[],"requests":[]}"#).unwrap();
        assert_eq!(store.load().unwrap_err().code, "api.schema");
        let mut workspace = Workspace::default();
        workspace.folders.push(Folder {
            id: "@unfiled".into(),
            name: "中".repeat(200),
        });
        assert_eq!(validate(&workspace).unwrap_err().code, "api.integrity");
        workspace.folders[0].id = "folder".into();
        workspace.requests.push(SavedRequest {
            id: "folder".into(),
            folder_id: Some("missing".into()),
            request: Request::default(),
        });
        assert_eq!(validate(&workspace).unwrap_err().code, "api.integrity");
        workspace.requests[0].id = "request".into();
        assert_eq!(validate(&workspace).unwrap_err().code, "api.reference");
    }

    #[test]
    fn oversized_json_preserves_both_files_and_allows_retry() {
        let (_dir, paths) = crate::services::path_service::fixture();
        let store = Store::open(&paths).unwrap();
        let mut workspace = Workspace::default();
        store.save(&workspace).unwrap();
        let request = Request {
            name: "请".repeat(200),
            auth: Auth::Bearer {
                token: "explicit-value".into(),
            },
            ..Request::default()
        };
        workspace.requests.push(SavedRequest {
            id: id(),
            folder_id: None,
            request,
        });
        store.save(&workspace).unwrap();
        let files = || [FILE, BACKUP].map(|name| fs::read(store.path().join(name)).unwrap());
        let before = files();
        workspace.requests[0].request.body = Body::Raw {
            text: "a".repeat(MAX_BYTES as usize - 1),
        };
        assert_eq!(store.save(&workspace).unwrap_err().code, "api.limit");
        assert_eq!(files(), before);
        workspace.requests[0].request.body = Body::None;
        store.save(&workspace).unwrap();
        assert_eq!(
            store.load().unwrap().requests[0].request,
            workspace.requests[0].request
        );
        assert_eq!(files()[1], before[0]);
    }

    #[test]
    fn stale_schema_is_rejected_without_overwriting_it() {
        let (_dir, paths) = crate::services::path_service::fixture();
        let store = Store::open(&paths).unwrap();
        let path = store.path().join(FILE);
        fs::write(&path, r#"{"schema":1,"collections":[]}"#).unwrap();
        assert_eq!(store.load().unwrap_err().code, "api.schema");
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            r#"{"schema":1,"collections":[]}"#
        );
    }
}
