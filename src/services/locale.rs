use std::collections::BTreeMap;
use std::fs;
use std::sync::LazyLock;

use serde::Deserialize;

use super::path_service::Paths;

const SOURCES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/locales.rs"));
static BUILTINS: LazyLock<Vec<Pack>> =
    LazyLock::new(|| parse_builtins(SOURCES).unwrap_or_else(|error| panic!("{error}")));
type Messages = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Metadata {
    locale: String,
    name: String,
    schema_version: u32,
    #[serde(default)]
    default: bool,
}

#[derive(Clone)]
struct Pack {
    code: String,
    name: String,
    text: Messages,
    default: bool,
}

impl Pack {
    fn parse(source: &str) -> Result<Self, &'static str> {
        Self::parse_with(source, None)
    }

    fn parse_for(source: &str, original: &Messages) -> Result<Self, &'static str> {
        Self::parse_with(source, Some(original))
    }

    fn parse_with(source: &str, original: Option<&Messages>) -> Result<Self, &'static str> {
        let mut document: toml::Table = toml::from_str(source).map_err(|_| "locale.format")?;
        let meta: Metadata = document
            .remove("meta")
            .ok_or("locale.format")?
            .try_into()
            .map_err(|_| "locale.format")?;
        if meta.schema_version != 1 {
            return Err("locale.schema");
        }
        let name = meta.name.trim();
        if name.is_empty() || name.chars().any(char::is_control) || meta.locale.contains('_') {
            return Err("locale.meta");
        }
        let code =
            icu_locale_core::Locale::try_from_str(&meta.locale).map_err(|_| "locale.meta")?;
        let mut text = Messages::new();
        for (group, section) in document {
            if let Some(original) = original {
                let prefix = format!("{group}.");
                if !original.keys().any(|key| key.starts_with(&prefix)) {
                    continue;
                }
            }
            let entries = section.as_table().ok_or("locale.format")?;
            for (entry, value) in entries {
                let key = format!("{group}.{entry}");
                if original.is_some_and(|original| !original.contains_key(&key)) {
                    continue;
                }
                let value = value.as_str().ok_or("locale.format")?;
                if value.trim().is_empty() || value.contains('\0') {
                    return Err("locale.entry");
                }
                text.insert(key, value.to_owned());
            }
        }
        if text.is_empty() {
            return Err("locale.entry");
        }
        Ok(Self {
            code: code.to_string(),
            name: name.to_owned(),
            text,
            default: meta.default,
        })
    }

    fn validate(&self, original: &Messages) -> Result<(), &'static str> {
        for (key, value) in &self.text {
            let base = original.get(key).ok_or("locale.entry")?;
            if placeholders(value)? != placeholders(base)? {
                return Err("locale.placeholder");
            }
        }
        Ok(())
    }
}

fn parse_builtins(sources: &[(&str, &str)]) -> Result<Vec<Pack>, String> {
    let mut by_code = BTreeMap::new();
    let mut default = None;
    for &(file, text) in sources {
        let pack =
            Pack::parse(text).map_err(|key| format!("locale.invalid_builtins:{file}:{key}"))?;
        if let Some((previous, _)) = by_code.get(&pack.code) {
            return Err(format!(
                "locale.duplicate_code:{file}:{previous}:{}",
                pack.code
            ));
        }
        if pack.default && default.replace(file).is_some() {
            return Err("locale.duplicate_default".into());
        }
        by_code.insert(pack.code.clone(), (file, pack));
    }
    let mut packs = by_code.into_values().collect::<Vec<_>>();
    // 默认语言排在首位，其余语言按规范化标识排列，文件名只用于定位错误
    packs.sort_by_key(|(_, pack)| !pack.default);
    let Some((_, base)) = packs.first().filter(|(_, pack)| pack.default) else {
        return Err("locale.missing_default".into());
    };
    for (file, pack) in &packs {
        pack.validate(&base.text)
            .map_err(|key| format!("locale.invalid_builtins:{file}:{key}"))?;
    }
    Ok(packs.into_iter().map(|(_, pack)| pack).collect())
}

pub fn default_locale() -> &'static str {
    &BUILTINS[0].code
}

// 程序目录或配置还不可用时，只根据内置词典生成提示
pub fn default_text(key: &str) -> &str {
    BUILTINS[0].text.get(key).map_or(key, String::as_str)
}

pub fn public_text(language: &str, key: &'static str) -> &'static str {
    let pack = BUILTINS
        .iter()
        .find(|pack| pack.code.eq_ignore_ascii_case(language))
        .unwrap_or(&BUILTINS[0]);
    pack.text
        .get(key)
        .or_else(|| BUILTINS[0].text.get(key))
        .map_or(key, String::as_str)
}

// 语言可以调整参数出现顺序，但不能改名、增删或重复参数
fn placeholders(mut text: &str) -> Result<Vec<&str>, &'static str> {
    let mut names = Vec::new();
    while let Some((prefix, next)) = text.split_once('{') {
        let (name, rest) = next.split_once('}').ok_or("locale.placeholder")?;
        if prefix.contains('}') || name.is_empty() || name.contains('{') {
            return Err("locale.placeholder");
        }
        names.push(name);
        text = rest;
    }
    if text.contains('}') {
        return Err("locale.placeholder");
    }
    names.sort_unstable();
    Ok(names)
}

pub struct Locale {
    packs: Vec<Pack>,
    selected: usize,
}

impl Locale {
    pub fn builtins() -> Self {
        Self {
            packs: BUILTINS.clone(),
            selected: 0,
        }
    }

    pub fn load(paths: &Paths, requested: &str) -> (Self, Vec<String>) {
        let mut locale = Self::builtins();
        let mut issues = Vec::new();
        locale.scan(paths, &mut issues);
        if let Some(index) = locale
            .packs
            .iter()
            .position(|p| p.code.eq_ignore_ascii_case(requested))
        {
            locale.selected = index;
        } else {
            issues.push((requested.to_owned(), "locale.missing"));
        }
        let warnings = issues
            .into_iter()
            .map(|(label, key)| format!("{label}: {}", locale.tr(key)))
            .collect();
        (locale, warnings)
    }

    fn scan(&mut self, paths: &Paths, issues: &mut Vec<(String, &'static str)>) {
        let Ok(entries) = fs::read_dir(&paths.locales) else {
            issues.push(("data/locales".into(), "locale.read"));
            return;
        };
        let mut groups: BTreeMap<String, Vec<(String, Pack)>> = BTreeMap::new();
        for entry in entries {
            let Ok(entry) = entry else {
                issues.push(("data/locales".into(), "locale.read"));
                continue;
            };
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let loaded = paths
                .check_file(&path)
                .and_then(|_| fs::read_to_string(&path))
                .map_err(|_| "locale.read")
                .and_then(|source| Pack::parse_for(&source, &BUILTINS[0].text))
                .and_then(|pack| {
                    pack.validate(&BUILTINS[0].text)?;
                    Ok(pack)
                });
            match loaded {
                Ok(pack) => groups
                    .entry(pack.code.clone())
                    .or_default()
                    .push((name, pack)),
                Err(key) => issues.push((name, key)),
            }
        }
        // 先按规范化标识分组，不能让目录枚举顺序决定覆盖结果
        for (code, mut group) in groups {
            if group.len() > 1 {
                let mut names: Vec<_> = group.into_iter().map(|(name, _)| name).collect();
                names.sort();
                issues.push((format!("{code} ({})", names.join(", ")), "locale.conflict"));
                continue;
            }
            let (_, pack) = group.pop().unwrap();
            if let Some(base) = self.packs.iter_mut().find(|p| p.code == code) {
                base.name = pack.name;
                base.text.extend(pack.text);
            } else {
                self.packs.push(pack);
            }
        }
    }

    pub fn tr(&self, key: &str) -> String {
        self.packs[self.selected]
            .text
            .get(key)
            .map_or_else(|| default_text(key).to_owned(), Clone::clone)
    }

    pub fn translations<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> {
        // 扫描只会覆盖原词典或在末尾追加，搜索仍可命中被覆盖的内置名称
        self.packs
            .iter()
            .enumerate()
            .flat_map(move |(index, pack)| {
                let current = pack.text.get(key);
                let original = BUILTINS.get(index).and_then(|base| base.text.get(key));
                current
                    .into_iter()
                    .chain(original.filter(|&text| Some(text) != current))
                    .map(String::as_str)
            })
    }

    pub fn names(&self) -> Vec<String> {
        self.packs.iter().map(|pack| pack.name.clone()).collect()
    }

    pub fn index(&self) -> i32 {
        self.selected as i32
    }

    pub fn select(&mut self, index: i32) {
        if (index as usize) < self.packs.len() {
            self.selected = index as usize;
        }
    }

    pub fn code(&self) -> &str {
        &self.packs[self.selected].code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::fixture;

    fn external_code() -> String {
        (0..)
            .map(|i| format!("qaa-x-{i}"))
            .find(|code| !BUILTINS.iter().any(|pack| &pack.code == code))
            .unwrap()
    }

    fn dictionary(code: &str, home: &str) -> String {
        format!(
            "[meta]\nlocale = '{code}'\nname = 'Custom'\nschema_version = 1\n[nav]\nhome = '{home}'\n"
        )
    }

    #[test]
    fn builtin_sources_are_selectable_and_searchable() {
        let mut locale = Locale::builtins();
        assert_eq!(locale.code(), default_locale());
        for &(_, text) in SOURCES {
            let pack = Pack::parse(text).unwrap();
            let index = locale
                .packs
                .iter()
                .position(|p| p.code == pack.code)
                .unwrap();
            locale.select(index as i32);
            for (key, value) in &pack.text {
                assert_eq!(locale.tr(key), *value);
                assert!(locale.translations(key).any(|label| label == value));
            }
            for (key, fallback) in &BUILTINS[0].text {
                assert_eq!(&locale.tr(key), pack.text.get(key).unwrap_or(fallback));
            }
        }
    }

    #[test]
    fn default_and_identity_are_declared_in_metadata() {
        let other = dictionary("en-US", "Home");
        let default = dictionary("it-it", "Inizio").replace("[meta]", "[meta]\ndefault = true");
        let packs = parse_builtins(&[("a", &other), ("b", &default)]).unwrap();
        assert_eq!(packs[0].code, "it-IT");
        assert!(parse_builtins(&[("a", &other)]).is_err());
        let second_default = default.replace("it-it", "fr-FR");
        assert!(parse_builtins(&[("a", &default), ("b", &second_default)]).is_err());
        let duplicate = dictionary("it-IT", "Avvio");
        assert!(parse_builtins(&[("a", &default), ("b", &duplicate)]).is_err());
    }

    #[test]
    fn external_partial_pack_overrides_and_falls_back_by_locale() {
        let (_dir, paths) = fixture();
        let code = external_code();
        fs::write(paths.locales.join("extra.toml"), dictionary(&code, "Start")).unwrap();
        let (locale, warnings) = Locale::load(&paths, &code);
        assert!(warnings.is_empty());
        assert_eq!(locale.code(), code);
        assert_eq!(locale.tr("nav.home"), "Start");
        assert_eq!(
            locale.tr("nav.settings"),
            Locale::builtins().tr("nav.settings")
        );
        assert_eq!(locale.names()[locale.index() as usize], "Custom");
        assert!(
            locale
                .translations("nav.home")
                .any(|value| value == "Start")
        );

        fs::remove_file(paths.locales.join("extra.toml")).unwrap();
        let (fallback, warnings) = Locale::load(&paths, &code);
        assert_eq!(fallback.code(), default_locale());
        assert_eq!(fallback.tr("nav.home"), default_text("nav.home"));
        assert!(warnings.iter().any(|warning| {
            warning.contains(&code) && warning.contains(default_text("locale.missing"))
        }));
    }

    #[test]
    fn external_pack_ignores_future_fields_and_keeps_builtin_fallback() {
        let (_dir, paths) = fixture();
        let code = external_code();
        fs::write(
            paths.locales.join("future.toml"),
            format!(
                "[meta]\nlocale = '{code}'\nname = 'Future'\nschema_version = 1\nfuture_flag = true\n[meta.future]\nmode = 2\n[nav]\nhome = 'Start'\nfuture_label = 'Ignored'\nfuture_count = 7\n[future]\nlayout = 'cards'\n"
            ),
        )
        .unwrap();
        let (locale, warnings) = Locale::load(&paths, &code);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(locale.code(), code);
        assert_eq!(locale.tr("nav.home"), "Start");
        assert_eq!(
            locale.tr("nav.settings"),
            Locale::builtins().tr("nav.settings"),
            "缺少的已知词条应继续回退内置语言"
        );
    }

    #[test]
    fn builtin_language_keeps_builtin_entries_not_overridden_by_external_file() {
        let (_dir, paths) = fixture();
        let mut builtin = Locale::builtins();
        if let Some(index) = BUILTINS
            .iter()
            .position(|pack| pack.text.get("nav.settings") != BUILTINS[0].text.get("nav.settings"))
        {
            builtin.select(index as i32);
        }
        fs::write(
            paths.locales.join("custom.toml"),
            dictionary(&builtin.code().to_lowercase(), "Start"),
        )
        .unwrap();
        let (locale, warnings) = Locale::load(&paths, builtin.code());
        assert!(warnings.is_empty());
        assert_eq!(locale.code(), builtin.code());
        assert_eq!(locale.tr("nav.home"), "Start");
        assert_eq!(locale.tr("nav.settings"), builtin.tr("nav.settings"));
        assert_eq!(locale.names()[locale.index() as usize], "Custom");
        let labels = locale.translations("nav.home").collect::<Vec<_>>();
        assert!(labels.contains(&"Start"));
        assert!(labels.contains(&builtin.tr("nav.home").as_str()));
    }

    #[test]
    fn duplicate_and_invalid_packs_are_disabled_with_localized_diagnostics() {
        let (_dir, paths) = fixture();
        let code = external_code();
        fs::write(
            paths.locales.join("one.toml"),
            dictionary(&code, "One custom"),
        )
        .unwrap();
        fs::write(
            paths.locales.join("two.toml"),
            dictionary(&code.to_uppercase(), "Two custom"),
        )
        .unwrap();
        fs::write(
            paths.locales.join("bad.toml"),
            "[meta]\nlocale = 'en-US'\nname = 'Broken'\nschema_version = 1\n[config]\nrecovered = 'No placeholder'\n",
        )
        .unwrap();
        let (locale, warnings) = Locale::load(&paths, &code);
        assert_eq!(locale.code(), default_locale());
        assert_eq!(locale.tr("nav.home"), Locale::builtins().tr("nav.home"));
        for key in ["locale.conflict", "locale.placeholder", "locale.missing"] {
            assert!(
                warnings
                    .iter()
                    .any(|warning| warning.contains(&locale.tr(key)))
            );
        }
        assert!(
            locale
                .translations("nav.home")
                .all(|value| !matches!(value, "One custom" | "Two custom"))
        );
    }

    #[test]
    fn out_of_range_selection_does_not_change_language() {
        let mut locale = Locale::builtins();
        let initial = locale.index();
        locale.select(-1);
        locale.select(locale.names().len() as i32);
        assert_eq!(locale.index(), initial);
        assert_eq!(locale.code(), default_locale());
    }
}
