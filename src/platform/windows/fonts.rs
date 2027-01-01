use crate::services::config::LogLevel;
use crate::services::log::Logger;
use slint::fontique_012::fontique::{
    self, Blob, Collection, CollectionOptions, FallbackKey, FamilyId, FontWeight, GenericFamily,
    QueryFamily, QueryStatus, Script, SourceCache,
};
use slint::fontique_012::set_shared_collection;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const UI_FAMILY: &str = "Microsoft YaHei UI";
const MONO_FAMILY: &str = "Consolas";
const ICON_FAMILY: &str = "Segoe MDL2 Assets";
const FALLBACK_FAMILY: &str = "Segoe UI";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ui,
    Fallback,
    Mono,
    Icon,
}

struct FontRole {
    family: &'static str,
    files: &'static [&'static str],
    kind: Kind,
}

const ROLES: &[FontRole] = &[
    FontRole {
        family: UI_FAMILY,
        files: &["msyh.ttc", "msyhbd.ttc"],
        kind: Kind::Ui,
    },
    FontRole {
        family: FALLBACK_FAMILY,
        files: &["segoeui.ttf", "segoeuib.ttf"],
        kind: Kind::Fallback,
    },
    FontRole {
        family: MONO_FAMILY,
        files: &[
            "consola.ttf",
            "consolab.ttf",
            "consolai.ttf",
            "consolaz.ttf",
        ],
        kind: Kind::Mono,
    },
    FontRole {
        family: ICON_FAMILY,
        files: &["segmdl2.ttf"],
        kind: Kind::Icon,
    },
];

pub(crate) fn install(logger: &Logger) {
    let mut collection = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: true,
    });
    let registered = ensure_fonts_from(&mut collection, &font_directory());
    if set_shared_collection(collection).is_err() {
        let _ = logger.write(LogLevel::Warn, "fonts.install.failed", &[]);
        return;
    }
    let source = if registered == 0 { "system" } else { "files" };
    let _ = logger.write(
        LogLevel::Info,
        "fonts.loaded",
        &[("source", source), ("registered", &registered.to_string())],
    );
}

fn font_directory() -> PathBuf {
    std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

fn resolves(collection: &mut Collection, cache: &mut SourceCache, family: &str) -> bool {
    let mut query = collection.query(cache);
    query.set_families([QueryFamily::from(family)]);
    query.set_attributes(fontique::Attributes {
        weight: FontWeight::new(400.0),
        ..Default::default()
    });
    let mut found = false;
    query.matches_with(|_| {
        found = true;
        QueryStatus::Stop
    });
    found
}

fn ensure_fonts_from(collection: &mut Collection, directory: &Path) -> usize {
    let mut cache = SourceCache::new_shared();
    let mut registered = 0;
    let mut ui_chain = Vec::new();
    let mut mono_chain = Vec::new();
    for role in ROLES {
        let mut ids = Vec::new();
        if resolves(collection, &mut cache, role.family) {
            ids.extend(collection.family_id(role.family));
        } else {
            for file in role.files {
                let Ok(bytes) = std::fs::read(directory.join(file)) else {
                    continue;
                };
                let fonts = collection.register_fonts(Blob::new(Arc::new(bytes)), None);
                if fonts.is_empty() {
                    continue;
                }
                registered += 1;
                ids.extend(fonts.into_iter().map(|(id, _)| id));
            }
        }
        dedup(&mut ids);
        match role.kind {
            Kind::Ui | Kind::Fallback => ui_chain.extend(ids),
            Kind::Mono => mono_chain.extend(ids),
            Kind::Icon => {}
        }
    }
    dedup(&mut ui_chain);
    dedup(&mut mono_chain);
    if registered > 0 {
        if !ui_chain.is_empty() {
            for generic in [
                GenericFamily::SansSerif,
                GenericFamily::SystemUi,
                GenericFamily::UiSansSerif,
            ] {
                collection.set_generic_families(generic, ui_chain.iter().copied());
            }
            for script in [b"Hani", b"Kana", b"Hang"] {
                collection.append_fallbacks(
                    FallbackKey::new(Script::from_bytes(*script), None),
                    ui_chain.iter().copied(),
                );
            }
        }
        if !mono_chain.is_empty() {
            collection.set_generic_families(GenericFamily::Monospace, mono_chain.iter().copied());
        }
    }
    registered
}

fn dedup(ids: &mut Vec<FamilyId>) {
    let mut seen = Vec::new();
    ids.retain(|id| {
        if seen.contains(id) {
            false
        } else {
            seen.push(*id);
            true
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_system_fonts_are_replaced_by_font_files() {
        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let mut cache = SourceCache::new_shared();
        assert!(!resolves(&mut collection, &mut cache, UI_FAMILY));
        let directory = font_directory();
        let registered = ensure_fonts_from(&mut collection, &directory);
        if registered == 0 {
            return;
        }
        for role in ROLES {
            if role.files.iter().any(|name| directory.join(name).is_file()) {
                assert!(
                    resolves(&mut collection, &mut cache, role.family),
                    "{} 未能从字体文件恢复",
                    role.family
                );
            }
        }
        let mut query = collection.query(&mut cache);
        query.set_families([QueryFamily::Generic(GenericFamily::SansSerif)]);
        let mut found = false;
        query.matches_with(|_| {
            found = true;
            QueryStatus::Stop
        });
        assert!(found);
    }
}
