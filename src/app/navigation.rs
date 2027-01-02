use super::{AppWindow, DeviceRow, Locale, model};
use crate::platform::tray::{TrayCategory, TrayPage};
use crate::services::search::Index;
use crate::{NavGroup, NavPage};
use serde::Deserialize;
use slint::ComponentHandle;
use std::{collections::BTreeSet, sync::LazyLock};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Navigation {
    main: Vec<Page>,
    #[serde(default)]
    group: Vec<Group>,
    #[serde(default)]
    footer: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    icon: String,
    pages: Vec<Page>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    id: String,
    icon: String,
    #[serde(default)]
    related: Vec<String>,
    #[serde(default)]
    devices: bool,
    #[serde(skip)]
    group_key: String,
}

static NAVIGATION: LazyLock<Navigation> = LazyLock::new(|| {
    let mut nav: Navigation = toml::from_str(include_str!("../../assets/navigation.toml"))
        .unwrap_or_else(|_| {
            eprintln!("navigation.invalid");
            panic!("navigation.invalid");
        });
    for group in &mut nav.group {
        for page in &mut group.pages {
            page.group_key = format!("nav.{}", group.id);
        }
    }
    nav
});

impl Page {
    fn item(&self) -> NavPage {
        NavPage {
            id: self.id.as_str().into(),
            icon: self.icon.as_str().into(),
            title_key: format!("nav.{}", self.id).into(),
            group_key: self.group_key.as_str().into(),
        }
    }
}

impl Navigation {
    fn pages(&self) -> impl Iterator<Item = &Page> {
        self.main
            .iter()
            .chain(self.group.iter().flat_map(|g| &g.pages))
            .chain(&self.footer)
    }

    fn valid(&self, locale: &Locale) -> bool {
        let mut ids = BTreeSet::new();
        !self.main.is_empty()
            && self.group.iter().all(|g| {
                !g.pages.is_empty()
                    && !g.icon.is_empty()
                    && ids.insert(&g.id)
                    && locale
                        .translations(&format!("nav.{}", g.id))
                        .next()
                        .is_some()
            })
            && self.pages().all(|page| {
                !page.id.is_empty()
                    && ids.insert(&page.id)
                    && !page.icon.is_empty()
                    && locale.translations(&page.item().title_key).next().is_some()
                    && page
                        .related
                        .iter()
                        .all(|key| locale.translations(key).next().is_some())
            })
    }

    fn index(&self, locale: &Locale) -> Index<NavPage> {
        let mut index = Index::default();
        for page in self.pages() {
            let item = page.item();
            let mut terms = vec![page.id.as_str()];
            terms.extend(locale.translations(&item.title_key));
            for key in &page.related {
                terms.extend(locale.translations(key));
            }
            // 只索引类别名称，不读取本机硬件数据
            let categories = page.devices.then(DeviceRow::placeholders);
            for row in categories.iter().flatten() {
                terms.extend(locale.translations(&row.label_key));
                if let Some((_, name)) = row.label_key.split_once('.') {
                    terms.push(name);
                }
            }
            index.add(item.clone(), terms);
        }
        index
    }
}

pub(super) fn valid() -> bool {
    NAVIGATION.valid(&Locale::builtins())
}

pub(super) fn install(app: &AppWindow) {
    app.set_groups(model(
        NAVIGATION
            .group
            .iter()
            .map(|g| NavGroup {
                title_key: format!("nav.{}", g.id).into(),
                icon: g.icon.as_str().into(),
                pages: model(g.pages.iter().map(Page::item).collect()),
            })
            .collect(),
    ));
    app.set_main_pages(model(NAVIGATION.main.iter().map(Page::item).collect()));
    app.set_footer_pages(model(NAVIGATION.footer.iter().map(Page::item).collect()));
    app.set_page(NAVIGATION.main[0].item());
}

pub(super) fn sync_search(app: &AppWindow, locale: &Locale) {
    let index = NAVIGATION.index(locale);
    let weak = app.as_weak();
    app.on_query(move |query| {
        if let Some(app) = weak.upgrade() {
            app.set_results(model(index.search(&query)));
        }
    });
}

pub(super) fn navigate(app: &AppWindow, id: &str) -> bool {
    let Some(page) = NAVIGATION.pages().find(|page| page.id == id) else {
        return false;
    };
    app.set_page(page.item());
    true
}

pub(super) fn tray_categories(locale: &Locale) -> Vec<TrayCategory> {
    NAVIGATION
        .group
        .iter()
        .map(|group| TrayCategory {
            label: locale.tr(&format!("nav.{}", group.id)),
            pages: group
                .pages
                .iter()
                .map(|page| TrayPage {
                    id: page.id.clone(),
                    label: locale.tr(&format!("nav.{}", page.id)),
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_all_languages_in_navigation_order() {
        assert!(valid());
        let index = NAVIGATION.index(&Locale::builtins());
        for (query, expected) in [
            ("设置", "settings"),
            ("SETTNGS", "settings"),
            ("shezhi", "settings"),
            ("sz", "settings"),
            ("GPU", "home"),
            ("处理器", "home"),
            ("clq", "home"),
            ("gy", "about"),
            ("changelog", "about"),
            ("SSH", "ssh_key"),
            ("Ed25519", "ssh_key"),
            ("ECDSA", "ssh_key"),
            ("RSA", "ssh_key"),
            ("保存请求", "api"),
            ("连接状态", "connections"),
            ("連線狀態", "connections"),
            ("Connections", "connections"),
            ("TCP", "connections"),
            ("颜色", "color_picker"),
            ("HEX", "color_picker"),
            ("正则", "regex"),
            ("JWT", "jwt"),
            ("单位", "units"),
            ("TOML", "structured_data"),
            ("快捷入口", "system_shortcuts"),
            ("控制面板", "system_shortcuts"),
            ("设备管理器", "system_shortcuts"),
            ("组策略", "system_shortcuts"),
            ("防火墙", "system_shortcuts"),
            ("任务管理器", "system_shortcuts"),
            ("系统还原", "system_shortcuts"),
        ] {
            assert_eq!(index.search(query)[0].id, expected, "{query}");
        }
        for query in ["集合", "环境", "历史", "cURL"] {
            assert!(
                !index.search(query).iter().any(|item| item.id == "api"),
                "{query}"
            );
        }
        assert_eq!(
            index.search(""),
            NAVIGATION.pages().map(Page::item).collect::<Vec<_>>()
        );
    }

    #[test]
    fn new_pages_use_the_registered_name_and_id() {
        let nav: Navigation = toml::from_str("[[main]]\nid = 'search'\nicon = 'x'").unwrap();
        let locale = Locale::builtins();
        assert!(nav.valid(&locale));
        let index = nav.index(&locale);
        assert_eq!(index.search(&locale.tr("nav.search"))[0].id, "search");
        assert!(index.search("设置").is_empty());
    }

    #[test]
    fn tray_categories_follow_sidebar_groups_and_tools() {
        let locale = Locale::builtins();
        let categories = tray_categories(&locale);
        assert_eq!(categories.len(), 7);
        assert_eq!(
            categories
                .iter()
                .map(|category| category.label.as_str())
                .collect::<Vec<_>>(),
            [
                "nav.convert",
                "nav.codec",
                "nav.generate",
                "nav.text",
                "nav.network",
                "nav.system",
                "nav.image"
            ]
            .into_iter()
            .map(|key| locale.tr(key))
            .collect::<Vec<_>>()
        );
        let network = &categories[4];
        assert_eq!(
            network
                .pages
                .iter()
                .map(|page| page.id.as_str())
                .collect::<Vec<_>>(),
            [
                "proxy_check",
                "asn_cidr",
                "subnet",
                "open_port",
                "connections",
                "api",
                "file_share"
            ]
        );
        assert_eq!(network.pages[2].label, locale.tr("nav.subnet"));
        assert_eq!(network.pages[5].label, locale.tr("nav.api"));
        assert_eq!(network.pages[6].label, locale.tr("nav.file_share"));
        let system = &categories[5];
        assert_eq!(
            system
                .pages
                .iter()
                .map(|page| page.id.as_str())
                .collect::<Vec<_>>(),
            ["window_info", "system_shortcuts"]
        );
    }
}
