use crate::{services::jobs::Token, tools::Issue};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub(super) struct Expanded {
    pub paths: Vec<PathBuf>,
    pub issue: Option<Issue>,
}

pub(super) fn expand(paths: Vec<PathBuf>, limit: usize, token: &Token) -> Result<Expanded, Issue> {
    expand_checked(paths, limit, || token.check())
}

fn expand_checked(
    paths: Vec<PathBuf>,
    limit: usize,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Expanded, Issue> {
    expand_with_budget(paths, limit, 100_000, check)
}

fn expand_with_budget(
    paths: Vec<PathBuf>,
    limit: usize,
    entry_limit: usize,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Expanded, Issue> {
    let mut result = Expanded {
        paths: Vec::new(),
        issue: None,
    };
    let mut enumerated = paths.len().min(entry_limit);
    if paths.len() > entry_limit {
        result.issue = Some(Issue::new("image.folder_limit"));
    }
    let mut pending: Vec<(PathBuf, bool)> = paths
        .into_iter()
        .take(entry_limit)
        .rev()
        .map(|p| (p, true))
        .collect();
    let include = |path: PathBuf, result: &mut Expanded| {
        let path = dunce::canonicalize(&path).unwrap_or(path);
        if result.paths.contains(&path) {
            return true;
        }
        if result.paths.len() >= limit {
            result.issue = Some(Issue::new("image.queue_limit").with("max", limit));
            return false;
        }
        result.paths.push(path);
        true
    };
    while let Some((path, explicit)) = pending.pop() {
        check()?;
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => {
                if !include(path, &mut result) {
                    break;
                }
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let directory = match std::fs::read_dir(&path) {
                Ok(directory) => directory,
                Err(_) => {
                    if !include(path, &mut result) {
                        break;
                    }
                    continue;
                }
            };
            let mut entries = Vec::new();
            let mut queue_full = false;
            for entry in directory {
                check()?;
                if enumerated >= entry_limit {
                    result
                        .issue
                        .get_or_insert_with(|| Issue::new("image.folder_limit"));
                    break;
                }
                enumerated += 1;
                match entry {
                    Ok(entry) => entries.push(entry.path()),
                    Err(_) => {
                        if !include(path.clone(), &mut result) {
                            queue_full = true;
                            break;
                        }
                    }
                }
            }
            if queue_full {
                break;
            }
            entries.sort();
            pending.extend(entries.into_iter().rev().map(|p| (p, false)));
        } else if meta.is_file() && (explicit || is_image(&path)) && !include(path, &mut result) {
            break;
        }
    }
    Ok(result)
}

fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "bmp"
                | "ico"
                | "gif"
                | "tif"
                | "tiff"
                | "avif"
                | "heic"
                | "heif"
                | "jxl"
                | "tga"
                | "dds"
                | "qoi"
        )
    })
}

pub(super) fn valid_suffix(s: &str) -> bool {
    s.len() <= 80
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        && !s.ends_with(['.', ' '])
}

pub(super) fn save_unique(
    directory: &Path,
    stem: &str,
    suffix: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<PathBuf, Issue> {
    if !valid_suffix(suffix) || stem.is_empty() || stem.chars().any(|c| matches!(c, '/' | '\\')) {
        return Err(Issue::new("image.suffix_invalid"));
    }
    let mut staged =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| Issue::new("tool.write"))?;
    staged
        .write_all(bytes)
        .and_then(|_| staged.as_file().sync_all())
        .map_err(|_| Issue::new("tool.write"))?;
    for number in 0..10_000 {
        let name = if number == 0 {
            format!("{stem}{suffix}.{extension}")
        } else {
            format!("{stem}{suffix} ({number}).{extension}")
        };
        let path = directory.join(name);
        match staged.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                staged = error.file
            }
            Err(_) => return Err(Issue::new("tool.write")),
        }
    }
    Err(Issue::new("image.names_exhausted"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_without_replacing_sources_or_existing_outputs_and_can_retry() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = tempfile::tempdir_in(root).unwrap();
        let source = dir.path().join("source.png");
        std::fs::write(&source, b"original").unwrap();
        let first = save_unique(dir.path(), "source", "", "png", b"converted").unwrap();
        let second = save_unique(dir.path(), "source", "", "png", b"retry").unwrap();
        assert_ne!(source, first);
        assert_ne!(first, second);
        assert_eq!(std::fs::read(source).unwrap(), b"original");
        assert_eq!(std::fs::read(first).unwrap(), b"converted");
        let missing = dir.path().join("missing");
        assert!(save_unique(&missing, "source", "_out", "png", b"data").is_err());
        std::fs::create_dir(&missing).unwrap();
        assert!(save_unique(&missing, "source", "_out", "png", b"data").is_ok());
        assert!(save_unique(dir.path(), "source", "/escape", "png", b"data").is_err());
    }
    #[test]
    fn folders_are_recursive_deduplicated_bounded_and_ignore_unrelated_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = tempfile::tempdir_in(root).unwrap();
        std::fs::create_dir(dir.path().join("nested")).unwrap();
        let image = dir.path().join("nested/a.png");
        std::fs::write(&image, b"x").unwrap();
        std::fs::write(dir.path().join("other.txt"), b"x").unwrap();
        assert_eq!(
            expand_checked(vec![dir.path().to_owned(), image], 1, || Ok(()))
                .unwrap()
                .paths
                .len(),
            1
        );
        std::fs::write(dir.path().join("b.ico"), b"x").unwrap();
        let partial = expand_checked(vec![dir.path().to_owned()], 1, || Ok(())).unwrap();
        assert_eq!(partial.paths.len(), 1);
        assert!(
            partial
                .issue
                .is_some_and(|issue| issue.key == "image.queue_limit")
        );
    }
    #[test]
    fn unreadable_items_remain_failure_rows_without_discarding_valid_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = tempfile::tempdir_in(root).unwrap();
        let source = dir.path().join("valid.png");
        let missing = dir.path().join("missing.png");
        std::fs::write(&source, b"valid").unwrap();
        let expanded =
            expand_checked(vec![source.clone(), missing.clone()], 128, || Ok(())).unwrap();
        assert_eq!(
            expanded.paths,
            vec![dunce::canonicalize(source).unwrap(), missing]
        );
        assert!(expanded.issue.is_none());
    }
    #[test]
    fn enumeration_budget_keeps_partial_results_and_reports_the_limit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        let dir = tempfile::tempdir_in(root).unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        let expanded = expand_with_budget(vec![dir.path().to_owned()], 128, 3, || Ok(())).unwrap();
        assert_eq!(expanded.paths.len(), 2);
        assert!(
            expanded
                .issue
                .is_some_and(|issue| issue.key == "image.folder_limit")
        );
    }
}
