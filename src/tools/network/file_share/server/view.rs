use super::super::{
    model::{RuntimeConfig, Share},
    path,
};
use super::http::Request;
use crate::services::{
    config::SharedPathKind,
    locale::{LanguageCatalog, LanguageText},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::{cmp::Ordering, time::SystemTime};

#[derive(Clone, Copy)]
pub(super) struct WebText<'a>(LanguageText<'a>);

impl<'a> WebText<'a> {
    pub(super) fn from_request(request: &Request, language: &'a LanguageCatalog) -> Self {
        Self(language.resolve(request.header("accept-language")))
    }

    pub(super) fn code(self) -> &'a str {
        self.0.code()
    }

    pub(super) fn get(self, key: &'static str) -> &'a str {
        self.0.get(key)
    }

    pub(super) fn format(self, key: &'static str, name: &str, value: impl ToString) -> String {
        self.get(key)
            .replace(&format!("{{{name}}}"), &value.to_string())
    }
}

pub(super) struct PageData {
    pub(super) title: String,
    pub(super) summary: String,
    pub(super) content: String,
}
const DEFAULT_DIRECTORY_PAGE_SIZE: usize = 50;
const SEARCH_QUERY_LIMIT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirectorySort {
    Name,
    Size,
    Modified,
}

impl DirectorySort {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "name" => Some(Self::Name),
            "size" => Some(Self::Size),
            "modified" => Some(Self::Modified),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "asc" => Some(Self::Ascending),
            "desc" => Some(Self::Descending),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Ascending => "asc",
            Self::Descending => "desc",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DirectoryQuery {
    page: usize,
    size: usize,
    search: String,
    sort: DirectorySort,
    direction: SortDirection,
}

impl DirectoryQuery {
    const SIZES: [usize; 4] = [20, 50, 100, path::DIRECTORY_PAGE_SIZE];

    pub(super) fn parse(query: &str) -> Self {
        let mut parsed = Self {
            page: 1,
            size: DEFAULT_DIRECTORY_PAGE_SIZE,
            search: String::new(),
            sort: DirectorySort::Name,
            direction: SortDirection::Ascending,
        };
        for part in query.split('&') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            let key = decode_query_component(key);
            let value = decode_query_component(value);
            match key.as_str() {
                "page" => {
                    if let Ok(page) = value.parse::<usize>()
                        && page > 0
                    {
                        parsed.page = page;
                    }
                }
                "size" => {
                    if let Ok(size) = value.parse::<usize>()
                        && Self::SIZES.contains(&size)
                    {
                        parsed.size = size;
                    }
                }
                "q" => {
                    parsed.search = value
                        .chars()
                        .take(SEARCH_QUERY_LIMIT)
                        .collect::<String>()
                        .trim()
                        .to_owned();
                }
                "sort" => {
                    if let Some(sort) = DirectorySort::parse(&value) {
                        parsed.sort = sort;
                    }
                }
                "dir" => {
                    if let Some(direction) = SortDirection::parse(&value) {
                        parsed.direction = direction;
                    }
                }
                _ => {}
            }
        }
        parsed
    }
}

fn decode_query_component(value: &str) -> String {
    let value = value.replace('+', " ");
    percent_decode_str(&value).decode_utf8_lossy().into_owned()
}

fn compare_name(left: &path::DirectoryEntry, right: &path::DirectoryEntry) -> Ordering {
    left.name
        .to_lowercase()
        .cmp(&right.name.to_lowercase())
        .then_with(|| left.name.cmp(&right.name))
}

fn sort_entries(entries: &mut [path::DirectoryEntry], query: &DirectoryQuery) {
    let descending = query.direction == SortDirection::Descending;
    entries.sort_by(|left, right| {
        let group = right.directory.cmp(&left.directory);
        if group != Ordering::Equal {
            return group;
        }
        let order = match query.sort {
            DirectorySort::Name => {
                let order = compare_name(left, right);
                if descending { order.reverse() } else { order }
            }
            DirectorySort::Size => {
                if left.directory && right.directory {
                    Ordering::Equal
                } else if descending {
                    right.size.cmp(&left.size)
                } else {
                    left.size.cmp(&right.size)
                }
            }
            DirectorySort::Modified => match (left.modified, right.modified) {
                (Some(a), Some(b)) => {
                    if descending {
                        b.cmp(&a)
                    } else {
                        a.cmp(&b)
                    }
                }
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            },
        };
        if query.sort == DirectorySort::Name {
            order.then_with(|| left.name.cmp(&right.name))
        } else {
            order.then_with(|| compare_name(left, right))
        }
    });
}

fn directory_href(current: &str, query: &DirectoryQuery, page: usize) -> String {
    let mut parts = vec![format!("page={page}"), format!("size={}", query.size)];
    if query.sort != DirectorySort::Name {
        parts.push(format!("sort={}", query.sort.key()));
    }
    if query.direction != SortDirection::Ascending {
        parts.push(format!("dir={}", query.direction.key()));
    }
    if !query.search.is_empty() {
        parts.push(format!(
            "q={}",
            utf8_percent_encode(&query.search, URL_COMPONENT)
        ));
    }
    format!("{current}?{}", parts.join("&"))
}

fn sort_state_inputs(query: &DirectoryQuery) -> String {
    let mut inputs = String::new();
    if query.sort != DirectorySort::Name {
        inputs.push_str(&format!(
            "<input type=\"hidden\" name=\"sort\" value=\"{}\">",
            query.sort.key()
        ));
    }
    if query.direction != SortDirection::Ascending {
        inputs.push_str(&format!(
            "<input type=\"hidden\" name=\"dir\" value=\"{}\">",
            query.direction.key()
        ));
    }
    if !query.search.is_empty() {
        inputs.push_str(&format!(
            "<input type=\"hidden\" name=\"q\" value=\"{}\">",
            escape(&query.search)
        ));
    }
    inputs
}
pub(super) fn home_page(config: &RuntimeConfig, text: WebText<'_>) -> PageData {
    let title = text.get("share.web_home_title");
    let active = config
        .shares
        .iter()
        .filter(|share| share.enabled)
        .collect::<Vec<_>>();
    let directories = active
        .iter()
        .filter(|share| share.kind == SharedPathKind::Directory)
        .count();
    let files = active.len() - directories;
    let summary = count_summary(directories, files, text);
    let mut content = format!(
        "<div class=\"page-head\"><h1>{}</h1>{}</div>",
        escape(text.get("share.web_all_shares")),
        action_link("/", text.get("share.web_refresh"), "refresh", "icon-button")
    );
    if active.is_empty() {
        content.push_str(&format!(
            "<section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
            escape(text.get("share.web_no_shares_title"))
        ));
    } else {
        content.push_str(&format!(
            "<section class=\"panel\"><table class=\"listing\"><thead><tr><th>{}</th><th class=\"type\">{}</th><th class=\"actions\"></th></tr></thead><tbody>",
            escape(text.get("share.web_name")),
            escape(text.get("share.web_type"))
        ));
        for share in active {
            let available = path::recheck(&share.path, share.kind);
            let kind = if share.kind == SharedPathKind::Directory {
                text.get("share.web_kind_directory")
            } else {
                text.get("share.web_kind_file")
            };
            content.push_str("<tr>");
            if available {
                let source_name = share
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&share.name);
                let preview = preview_kind(source_name);
                let previewable = !matches!(preview, PreviewKind::Unsupported(_));
                let view = format!("/view/{}/", share.id);
                let download = format!("/d/{}/", share.id);
                let name_target = if share.kind == SharedPathKind::Directory || previewable {
                    view.as_str()
                } else {
                    download.as_str()
                };
                let file_icon = file_icon(share.kind == SharedPathKind::Directory, source_name);
                let actions = if share.kind == SharedPathKind::Directory {
                    action_link(
                        &view,
                        text.get("share.web_open"),
                        "chevron-right",
                        "row-action",
                    )
                } else if previewable {
                    format!(
                        "{}{}",
                        action_link(&view, text.get("share.web_preview"), "eye", "row-action"),
                        action_link(
                            &download,
                            text.get("share.web_download_file"),
                            "download",
                            "row-action"
                        )
                    )
                } else {
                    action_link(
                        &download,
                        text.get("share.web_download_file"),
                        "download",
                        "row-action",
                    )
                };
                content.push_str(&format!(
                    "<td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"type\">{}</td><td class=\"actions\">{}</td>",
                    icon(file_icon),
                    name_target,
                    escape(&share.name),
                    escape(kind),
                    escape(kind),
                    actions
                ));
            } else {
                content.push_str(&format!(
                    "<td><div class=\"file-cell unavailable\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><span class=\"file-name\">{}</span><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"type\">{}</td><td class=\"actions\"></td>",
                    icon(file_icon(
                        share.kind == SharedPathKind::Directory,
                        &share.name
                    )),
                    escape(&share.name),
                    escape(text.get("share.web_unavailable")),
                    escape(kind)
                ));
            }
            content.push_str("</tr>");
        }
        content.push_str("</tbody></table></section>");
    }
    PageData {
        title: title.to_owned(),
        summary,
        content,
    }
}

pub(super) fn directory_page(
    share: &Share,
    relative: &[String],
    mut entries: Vec<path::DirectoryEntry>,
    query: DirectoryQuery,
    text: WebText<'_>,
    can_upload: bool,
) -> PageData {
    let had_entries = !entries.is_empty();
    sort_entries(&mut entries, &query);
    if !query.search.is_empty() {
        let needle = query.search.to_lowercase();
        entries.retain(|entry| entry.name.to_lowercase().contains(&needle));
    }
    let directories = entries.iter().filter(|entry| entry.directory).count();
    let files = entries.len() - directories;
    let summary = count_summary(directories, files, text);
    let pages = entries.len().div_ceil(query.size).max(1);
    let page = query.page.clamp(1, pages);
    let start = (page - 1) * query.size;
    let end = (start + query.size).min(entries.len());
    let encoded_current = encoded_relative(relative);
    let current = if encoded_current.is_empty() {
        format!("/view/{}/", share.id)
    } else {
        format!("/view/{}/{}/", share.id, encoded_current)
    };
    let refresh_href = directory_href(&current, &query, page);
    let mut content = format!(
        "<div class=\"page-head\"><nav class=\"crumbs\"><a href=\"/\">{}</a>",
        escape(text.get("share.web_all_shares"))
    );
    content.push_str("<span>/</span>");
    let mut path = Vec::new();
    if relative.is_empty() {
        content.push_str(&format!(
            "<span aria-current=\"page\">{}</span>",
            escape(&share.name)
        ));
    } else {
        content.push_str(&format!(
            "<a href=\"/view/{}/\">{}</a>",
            share.id,
            escape(&share.name)
        ));
    }
    for (index, component) in relative.iter().enumerate() {
        path.push(component.clone());
        content.push_str("<span>/</span>");
        if index + 1 == relative.len() {
            content.push_str(&format!(
                "<span aria-current=\"page\">{}</span>",
                escape(component)
            ));
        } else {
            content.push_str(&format!(
                "<a href=\"/view/{}/{}/\">{}</a>",
                share.id,
                encoded_relative(&path),
                escape(component)
            ));
        }
    }
    content.push_str(&format!(
        "</nav>{}</div>",
        action_link(
            &refresh_href,
            text.get("share.web_refresh"),
            "refresh",
            "icon-button"
        )
    ));
    if had_entries || !query.search.is_empty() {
        content.push_str("<div class=\"pagination-bar\">");
        content.push_str(&search_form(&current, &query, text));
        if !entries.is_empty() {
            content.push_str("<div class=\"list-controls\">");
            content.push_str(&page_size_form(&current, &query, text));
            if pages > 1 {
                content.push_str(&pagination(&current, &query, page, pages, text));
            }
            content.push_str("</div>");
        }
        content.push_str("</div>");
    }
    if entries.is_empty() {
        content.push_str(&format!(
            "<section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
            escape(text.get(if query.search.is_empty() {
                "share.web_empty_directory"
            } else {
                "share.web_search_empty"
            }))
        ));
    } else {
        content.push_str("<section class=\"panel\"><table class=\"listing\"><thead><tr>");
        content.push_str(&sort_header(
            &current,
            &query,
            DirectorySort::Name,
            "share.web_name",
            "",
            text,
        ));
        content.push_str(&sort_header(
            &current,
            &query,
            DirectorySort::Size,
            "share.web_size",
            "size",
            text,
        ));
        content.push_str(&sort_header(
            &current,
            &query,
            DirectorySort::Modified,
            "share.web_modified",
            "modified",
            text,
        ));
        content.push_str("<th class=\"actions\"></th></tr></thead><tbody>");
        if !relative.is_empty() {
            let mut parent = relative.to_vec();
            parent.pop();
            let parent_url = if parent.is_empty() {
                format!("/view/{}/", share.id)
            } else {
                format!("/view/{}/{}/", share.id, encoded_relative(&parent))
            };
            content.push_str(&format!(
                "<tr><td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a></div></div></td><td class=\"size\">—</td><td class=\"modified\">—</td><td class=\"actions\">{}</td></tr>",
                icon("corner-up-left"),
                parent_url,
                escape(text.get("share.web_parent_directory")),
                action_link(
                    &parent_url,
                    text.get("share.web_open"),
                    "chevron-right",
                    "row-action"
                )
            ));
        }
        for entry in &entries[start..end] {
            let mut child = relative.to_vec();
            child.push(entry.name.clone());
            let encoded = encoded_relative(&child);
            let view = format!(
                "/view/{}/{}{}",
                share.id,
                encoded,
                if entry.directory { "/" } else { "" }
            );
            let download = format!("/d/{}/{}", share.id, encoded);
            let kind = if entry.directory {
                text.get("share.web_kind_directory")
            } else {
                preview_label(&preview_kind(&entry.name), text)
            };
            let previewable = entry.directory
                || !matches!(preview_kind(&entry.name), PreviewKind::Unsupported(_));
            let name_target = if previewable {
                view.as_str()
            } else {
                download.as_str()
            };
            let actions = if entry.directory {
                action_link(
                    &view,
                    text.get("share.web_open"),
                    "chevron-right",
                    "row-action",
                )
            } else if previewable {
                format!(
                    "{}{}",
                    action_link(&view, text.get("share.web_preview"), "eye", "row-action"),
                    action_link(
                        &download,
                        text.get("share.web_download_file"),
                        "download",
                        "row-action"
                    )
                )
            } else {
                action_link(
                    &download,
                    text.get("share.web_download_file"),
                    "download",
                    "row-action",
                )
            };
            let size = if entry.directory {
                "—".to_owned()
            } else {
                human_size(entry.size)
            };
            let mobile_meta = if entry.directory {
                kind.to_owned()
            } else {
                format!("{kind} · {size}")
            };
            content.push_str(&format!(
                "<tr><td><div class=\"file-cell\"><span class=\"file-icon\">{}</span><div class=\"file-copy\"><a class=\"file-name\" href=\"{}\">{}</a><span class=\"mobile-meta\">{}</span></div></div></td><td class=\"size\">{}</td><td class=\"modified\">{}</td><td class=\"actions\">{}</td></tr>",
                icon(file_icon(entry.directory, &entry.name)),
                name_target,
                escape(&entry.name),
                escape(&mobile_meta),
                escape(&size),
                escape(&human_modified(entry.modified)),
                actions
            ));
        }
        content.push_str("</tbody></table></section>");
        if pages > 1 {
            content.push_str(&pagination(&current, &query, page, pages, text));
        }
    }
    if can_upload {
        let upload_url = if encoded_current.is_empty() {
            format!("/api/upload/{}/", share.id)
        } else {
            format!("/api/upload/{}/{}/", share.id, encoded_current)
        };
        content.push_str(&format!(
            "<section class=\"upload-panel\" data-upload-url=\"{}\" data-uploading=\"{}\" data-completed=\"{}\" data-failed=\"{}\" data-cancelled=\"{}\" data-forbidden=\"{}\" data-too-large=\"{}\" data-busy=\"{}\" data-no-space=\"{}\" data-bad-name=\"{}\"><div class=\"upload-head\"><h2>{}</h2><div class=\"upload-actions\"><input id=\"upload-input\" class=\"sr-only\" type=\"file\" multiple><button class=\"button\" id=\"upload-select\" type=\"button\">{}</button><button class=\"button upload-cancel\" id=\"upload-cancel\" type=\"button\" hidden>{}</button></div></div><div id=\"upload-status\" class=\"upload-status\" aria-live=\"polite\"></div></section>",
            escape(&upload_url),
            escape(text.get("share.web_uploading")),
            escape(text.get("share.web_upload_completed")),
            escape(text.get("share.web_upload_failed")),
            escape(text.get("share.web_upload_cancelled")),
            escape(text.get("share.web_upload_forbidden")),
            escape(text.get("share.web_upload_too_large")),
            escape(text.get("share.web_upload_busy")),
            escape(text.get("share.web_upload_no_space")),
            escape(text.get("share.web_upload_bad_name")),
            escape(text.get("share.web_upload_title")),
            escape(text.get("share.web_upload_select")),
            escape(text.get("share.web_upload_cancel"))
        ));
    }
    PageData {
        title: share.name.clone(),
        summary,
        content,
    }
}

pub(super) fn text_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    body: &str,
    size: u64,
    download: &str,
    text: WebText<'_>,
) -> PageData {
    let crumbs = preview_crumbs(share, relative, name, text);
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel\"><div class=\"panel-head\"><h1>{}</h1><span>UTF-8 · {}</span></div><pre class=\"text-preview\">{}</pre></section>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        escape(text.get("share.web_kind_text")),
        escape(&human_size(size)),
        escape(body)
    );
    PageData {
        title: name.to_owned(),
        summary: text.get("share.web_read_only_preview").to_owned(),
        content,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn media_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    raw: &str,
    size: u64,
    download: &str,
    tag: &str,
    mime: &str,
    text: WebText<'_>,
) -> PageData {
    let kind = match tag {
        "img" => text.get("share.web_kind_image"),
        "audio" => text.get("share.web_kind_audio"),
        _ => text.get("share.web_kind_video"),
    };
    let crumbs = preview_crumbs(share, relative, name, text);
    let media = match tag {
        "img" => format!("<img src=\"{raw}\" alt=\"{}\">", escape(name)),
        "audio" => format!("<audio controls preload=\"metadata\" src=\"{raw}\"></audio>"),
        _ => format!("<video controls preload=\"metadata\" src=\"{raw}\"></video>"),
    };
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel media\" data-kind=\"{}\">{}</section><p class=\"media-meta\">{} · {}</p>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        mime,
        media,
        escape(kind),
        escape(&human_size(size))
    );
    PageData {
        title: name.to_owned(),
        summary: text.get("share.web_read_only_preview").to_owned(),
        content,
    }
}

pub(super) fn unsupported_preview_page(
    share: &Share,
    relative: &[String],
    name: &str,
    reason: &str,
    download: &str,
    text: WebText<'_>,
) -> PageData {
    let crumbs = preview_crumbs(share, relative, name, text);
    let content = format!(
        "<div class=\"page-head\">{crumbs}<a class=\"button\" href=\"{}\">{}<span>{}</span></a></div><section class=\"panel\"><div class=\"empty\"><p>{}</p></div></section>",
        escape(download),
        icon("download"),
        escape(text.get("share.web_download_file")),
        escape(reason),
    );
    PageData {
        title: name.to_owned(),
        summary: text.get("share.web_read_only_preview").to_owned(),
        content,
    }
}

pub(super) fn spa_shell(text: WebText<'_>) -> Vec<u8> {
    let version = env!("CTS_VERSION");
    let loading = escape(text.get("share.web_loading"));
    let load_failed = escape(text.get("share.web_load_failed"));
    let theme = escape(text.get("share.web_theme"));
    format!(
        r#"<!doctype html><html lang="{lang}" data-theme="light"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light dark"><title>{home} · Casurea Tools</title><link rel="icon" href="/assets/app.ico?v={version}"><link rel="stylesheet" href="/assets/file-share.css?v={version}"><script src="/assets/file-share.js?v={version}"></script></head><body data-loading="{loading}" data-load-failed="{load_failed}"><div class="route-progress" aria-hidden="true"></div><header class="topbar"><div class="topbar-inner"><a class="brand" href="/"><img class="brand-logo" src="/assets/app-mark.png?v={version}" width="28" height="28" alt=""><span>Casurea Tools</span></a><div class="top-actions"><div class="theme-controls"><div class="select-control"><label class="sr-only" for="theme-select">{theme}</label><select id="theme-select" aria-label="{theme}"><option value="system">{system}</option><option value="light">{light}</option><option value="dark">{dark}</option></select><svg class="select-chevron" viewBox="0 0 16 16" aria-hidden="true" focusable="false"><path d="M4.25 6.25 8 10l3.75-3.75"></path></svg></div><label class="switch-control" for="pure-black"><input id="pure-black" class="switch-input" type="checkbox" role="switch" checked><span class="switch-track" aria-hidden="true"><span class="switch-thumb"></span></span><span>{pure_black}</span></label></div></div></div></header><main id="app" tabindex="-1" aria-live="polite" aria-busy="true"><div class="route-loading" role="status"><span class="loading-mark" aria-hidden="true"></span><span>{loading}</span></div></main><footer class="site-footer"><span id="page-summary"></span><span>Casurea Tools <span class="version">v{version}</span></span></footer></body></html>"#,
        lang = text.code(),
        home = escape(text.get("share.web_home_title")),
        theme = theme,
        system = escape(text.get("share.web_theme_system")),
        light = escape(text.get("share.web_theme_light")),
        dark = escape(text.get("share.web_theme_dark")),
        pure_black = escape(text.get("share.web_pure_black")),
        loading = loading,
        load_failed = load_failed,
    )
    .into_bytes()
}

fn count_summary(directories: usize, files: usize, text: WebText<'_>) -> String {
    format!(
        "{} · {}",
        text.format("share.web_directory_count", "count", directories),
        text.format("share.web_file_count", "count", files)
    )
}

fn sort_header(
    current: &str,
    query: &DirectoryQuery,
    field: DirectorySort,
    label_key: &'static str,
    class: &str,
    text: WebText<'_>,
) -> String {
    let active = query.sort == field;
    let next_direction = if active && query.direction == SortDirection::Ascending {
        SortDirection::Descending
    } else {
        SortDirection::Ascending
    };
    let mut next = query.clone();
    next.sort = field;
    next.direction = next_direction;
    next.page = 1;
    let href = directory_href(current, &next, 1);
    let aria_sort = if active {
        match query.direction {
            SortDirection::Ascending => "ascending",
            SortDirection::Descending => "descending",
        }
    } else {
        "none"
    };
    let direction = match (active, query.direction) {
        (true, SortDirection::Ascending) => text.get("share.web_sort_asc"),
        (true, SortDirection::Descending) => text.get("share.web_sort_desc"),
        (false, _) => text.get("share.web_sort_asc"),
    };
    let label = text.get(label_key);
    let aria_label = format!(
        "{label} · {direction} · {}",
        text.get("share.web_sort_toggle")
    );
    let icon_name = match (active, query.direction) {
        (true, SortDirection::Ascending) => "arrow-up",
        (true, SortDirection::Descending) => "arrow-down",
        _ => "sort",
    };
    let class = if class.is_empty() {
        String::new()
    } else {
        format!(" class=\"{class}\"")
    };
    format!(
        "<th{class} aria-sort=\"{aria_sort}\"><a class=\"sort-link\" href=\"{}\" aria-label=\"{}\" title=\"{}\"><span>{}</span>{}</a><span class=\"sort-mobile\">{}</span></th>",
        escape(&href),
        escape(&aria_label),
        escape(&aria_label),
        escape(label),
        icon(icon_name),
        escape(label)
    )
}

fn search_form(current: &str, query: &DirectoryQuery, text: WebText<'_>) -> String {
    let placeholder = escape(text.get("share.web_search_placeholder"));
    let search_label = escape(text.get("share.web_search"));
    let mut form = format!(
        "<form class=\"search-form\" action=\"{}\" method=\"get\" role=\"search\"><input type=\"hidden\" name=\"size\" value=\"{}\">",
        escape(current),
        query.size
    );
    if query.sort != DirectorySort::Name {
        form.push_str(&format!(
            "<input type=\"hidden\" name=\"sort\" value=\"{}\">",
            query.sort.key()
        ));
    }
    if query.direction != SortDirection::Ascending {
        form.push_str(&format!(
            "<input type=\"hidden\" name=\"dir\" value=\"{}\">",
            query.direction.key()
        ));
    }
    form.push_str(&format!(
        "<div class=\"search-control\"><input type=\"search\" name=\"q\" value=\"{}\" placeholder=\"{}\" aria-label=\"{}\" maxlength=\"{}\" autocomplete=\"off\"><button class=\"page-button search-submit\" type=\"submit\" aria-label=\"{}\" title=\"{}\">{}</button></div>",
        escape(&query.search),
        placeholder,
        placeholder,
        SEARCH_QUERY_LIMIT,
        search_label,
        search_label,
        icon("search")
    ));
    if !query.search.is_empty() {
        let mut cleared = query.clone();
        cleared.search.clear();
        cleared.page = 1;
        let clear_label = escape(text.get("share.web_search_clear"));
        form.push_str(&format!(
            "<a class=\"page-button search-clear\" href=\"{}\" aria-label=\"{}\" title=\"{}\">{}</a>",
            escape(&directory_href(current, &cleared, 1)),
            clear_label,
            clear_label,
            icon("x")
        ));
    }
    form.push_str("</form>");
    form
}

fn pagination(
    current: &str,
    query: &DirectoryQuery,
    page: usize,
    pages: usize,
    text: WebText<'_>,
) -> String {
    let previous = if page > 1 {
        action_link(
            &directory_href(current, query, page - 1),
            text.get("share.web_previous_page"),
            "arrow-left",
            "page-button",
        )
    } else {
        format!(
            "<span class=\"page-button disabled\">{}<span>{}</span></span>",
            icon("arrow-left"),
            escape(text.get("share.web_previous_page"))
        )
    };
    let next = if page < pages {
        action_link(
            &directory_href(current, query, page + 1),
            text.get("share.web_next_page"),
            "arrow-right",
            "page-button",
        )
    } else {
        format!(
            "<span class=\"page-button disabled\"><span>{}</span>{}</span>",
            escape(text.get("share.web_next_page")),
            icon("arrow-right")
        )
    };
    let jump_label = escape(text.get("share.web_go_to_page"));
    let jump = format!(
        "<form class=\"page-jump\" action=\"{}\" method=\"get\"><input type=\"number\" name=\"page\" min=\"1\" max=\"{pages}\" value=\"{page}\" step=\"1\" inputmode=\"numeric\" required aria-label=\"{}\"><input type=\"hidden\" name=\"size\" value=\"{}\">{}<button class=\"page-button\" type=\"submit\" aria-label=\"{jump_label}\" title=\"{jump_label}\">{}</button></form>",
        escape(current),
        escape(text.get("share.web_page_number")),
        query.size,
        sort_state_inputs(query),
        icon("arrow-right"),
    );
    format!(
        "<nav class=\"pager\">{}<span class=\"page-status\">{}</span>{jump}{}</nav>",
        previous,
        escape(
            &text
                .format("share.web_page_status", "page", page)
                .replace("{pages}", &pages.to_string())
        ),
        next
    )
}

fn page_size_form(current: &str, query: &DirectoryQuery, text: WebText<'_>) -> String {
    let mut form = format!(
        "<form class=\"page-size\" action=\"{}\" method=\"get\"><label for=\"page-size\">{}</label><span class=\"page-size-control\"><select id=\"page-size\" name=\"size\" data-page-size aria-label=\"{}\">",
        escape(current),
        escape(text.get("share.web_per_page")),
        escape(text.get("share.web_per_page"))
    );
    for option in DirectoryQuery::SIZES {
        form.push_str(&format!(
            "<option value=\"{option}\"{}>{option}</option>",
            if option == query.size {
                " selected"
            } else {
                ""
            }
        ));
    }
    form.push_str(&format!(
        "</select><svg class=\"select-chevron\" viewBox=\"0 0 16 16\" aria-hidden=\"true\" focusable=\"false\"><path d=\"M4.25 6.25 8 10l3.75-3.75\"></path></svg></span>{}<noscript><button class=\"page-size-submit\" type=\"submit\" aria-label=\"{}\">{}</button></noscript></form>",
        sort_state_inputs(query),
        escape(text.get("share.web_apply_page_size")),
        icon("refresh")
    ));
    form
}

fn action_link(href: &str, label: &str, icon_name: &str, class: &str) -> String {
    let label = escape(label);
    format!(
        "<a class=\"{class}\" href=\"{}\" aria-label=\"{label}\" title=\"{label}\">{}</a>",
        escape(href),
        icon(icon_name)
    )
}

fn file_icon(directory: bool, name: &str) -> &'static str {
    if directory {
        "folder"
    } else {
        match preview_kind(name) {
            PreviewKind::Text => "file-text",
            PreviewKind::Image(_) => "image",
            PreviewKind::Video(_) => "video",
            PreviewKind::Audio(_) => "audio",
            PreviewKind::Unsupported(_) => "file",
        }
    }
}

fn icon(name: &str) -> &'static str {
    macro_rules! svg {
        ($body:literal) => {
            concat!(
                "<svg class=\"icon\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\" focusable=\"false\">",
                $body,
                "</svg>"
            )
        };
    }
    match name {
        "refresh" => {
            svg!(
                "<path d=\"M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8\"/><path d=\"M21 3v5h-5\"/>"
            )
        }
        "chevron-right" => svg!("<path d=\"m9 18 6-6-6-6\"/>"),
        "eye" => svg!(
            "<path d=\"M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z\"/><circle cx=\"12\" cy=\"12\" r=\"3\"/>"
        ),
        "download" => svg!(
            "<path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><path d=\"m7 10 5 5 5-5\"/><path d=\"M12 15V3\"/>"
        ),
        "arrow-left" => svg!("<path d=\"m12 19-7-7 7-7\"/><path d=\"M19 12H5\"/>"),
        "arrow-right" => svg!("<path d=\"M5 12h14\"/><path d=\"m12 5 7 7-7 7\"/>"),
        "arrow-up" => svg!("<path d=\"m5 12 7-7 7 7\"/><path d=\"M12 19V5\"/>"),
        "arrow-down" => svg!("<path d=\"M12 5v14\"/><path d=\"m19 12-7 7-7-7\"/>"),
        "sort" => svg!(
            "<path d=\"m3 16 4 4 4-4\"/><path d=\"M7 20V4\"/><path d=\"m21 8-4-4-4 4\"/><path d=\"M17 4v16\"/>"
        ),
        "search" => svg!("<circle cx=\"11\" cy=\"11\" r=\"8\"/><path d=\"m21 21-4.3-4.3\"/>"),
        "x" => svg!("<path d=\"M18 6 6 18\"/><path d=\"m6 6 12 12\"/>"),
        "corner-up-left" => {
            svg!("<path d=\"M20 20v-7a4 4 0 0 0-4-4H4\"/><path d=\"m9 14-5-5 5-5\"/>")
        }
        "folder" => svg!(
            "<path d=\"M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2h8.5A1.5 1.5 0 0 1 21 9.5v8A1.5 1.5 0 0 1 19.5 19h-15A1.5 1.5 0 0 1 3 17.5Z\"/>"
        ),
        "file-text" => svg!(
            "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/><path d=\"M10 9H8\"/><path d=\"M16 13H8\"/><path d=\"M16 17H8\"/>"
        ),
        "image" => svg!(
            "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><circle cx=\"9\" cy=\"9\" r=\"2\"/><path d=\"m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21\"/>"
        ),
        "video" => svg!(
            "<path d=\"m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5\"/><rect x=\"2\" y=\"6\" width=\"14\" height=\"12\" rx=\"2\"/>"
        ),
        "audio" => svg!(
            "<path d=\"M9 18V5l12-2v13\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><circle cx=\"18\" cy=\"16\" r=\"3\"/>"
        ),
        _ => svg!(
            "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/>"
        ),
    }
}

fn preview_label<'a>(kind: &PreviewKind, text: WebText<'a>) -> &'a str {
    match kind {
        PreviewKind::Text => text.get("share.web_kind_text"),
        PreviewKind::Image(_) => text.get("share.web_kind_image"),
        PreviewKind::Video(_) => text.get("share.web_kind_video"),
        PreviewKind::Audio(_) => text.get("share.web_kind_audio"),
        PreviewKind::Unsupported(_) => text.get("share.web_kind_download"),
    }
}

fn preview_crumbs(share: &Share, relative: &[String], current: &str, text: WebText<'_>) -> String {
    let mut crumbs = format!(
        "<nav class=\"crumbs\"><a href=\"/\">{}</a>",
        escape(text.get("share.web_all_shares"))
    );
    crumbs.push_str("<span>/</span>");
    if share.kind == SharedPathKind::Directory {
        crumbs.push_str(&format!(
            "<a href=\"/view/{}/\">{}</a>",
            share.id,
            escape(&share.name)
        ));
        let mut path = Vec::new();
        for component in &relative[..relative.len().saturating_sub(1)] {
            path.push(component.clone());
            crumbs.push_str("<span>/</span>");
            crumbs.push_str(&format!(
                "<a href=\"/view/{}/{}/\">{}</a>",
                share.id,
                encoded_relative(&path),
                escape(component)
            ));
        }
    } else {
        crumbs.push_str(&format!("<span>{}</span>", escape(&share.name)));
    }
    crumbs.push_str(&format!(
        "<span>/</span><span aria-current=\"page\">{}</span></nav>",
        escape(current)
    ));
    crumbs
}

fn human_modified(modified: Option<SystemTime>) -> String {
    modified.map_or_else(
        || "—".to_owned(),
        |value| {
            chrono::DateTime::<chrono::Local>::from(value)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(character),
        }
    }
    output
}

pub(super) fn encoded_relative(components: &[String]) -> String {
    components
        .iter()
        .map(|component| utf8_percent_encode(component, URL_COMPONENT).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

pub(super) const URL_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

pub(super) enum PreviewKind {
    Text,
    Image(&'static str),
    Video(&'static str),
    Audio(&'static str),
    Unsupported(&'static str),
}

pub(super) fn preview_kind(name: &str) -> PreviewKind {
    let extension = name
        .rsplit_once('.')
        .map_or("", |(_, extension)| extension)
        .to_ascii_lowercase();
    match extension.as_str() {
        "txt" | "log" | "json" | "yaml" | "yml" | "toml" | "xml" | "csv" | "md" | "rs" | "py"
        | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cc" | "cpp" | "hpp"
        | "java" | "go" | "cs" | "rb" | "php" | "sh" | "bash" | "zsh" | "bat" | "cmd" | "ps1"
        | "ini" | "cfg" | "conf" | "properties" | "sql" | "css" | "scss" | "less" | "vue"
        | "svelte" => PreviewKind::Text,
        "jpg" | "jpeg" => PreviewKind::Image("image/jpeg"),
        "png" => PreviewKind::Image("image/png"),
        "gif" => PreviewKind::Image("image/gif"),
        "webp" => PreviewKind::Image("image/webp"),
        "bmp" => PreviewKind::Image("image/bmp"),
        "ico" => PreviewKind::Image("image/x-icon"),
        "mp4" | "m4v" => PreviewKind::Video("video/mp4"),
        "webm" => PreviewKind::Video("video/webm"),
        "ogv" => PreviewKind::Video("video/ogg"),
        "mp3" => PreviewKind::Audio("audio/mpeg"),
        "flac" => PreviewKind::Audio("audio/flac"),
        "wav" => PreviewKind::Audio("audio/wav"),
        "m4a" => PreviewKind::Audio("audio/mp4"),
        "ogg" | "oga" | "opus" => PreviewKind::Audio("audio/ogg"),
        "html" | "htm" | "xhtml" | "svg" | "mhtml" => {
            PreviewKind::Unsupported("share.web_reason_active_content")
        }
        _ => PreviewKind::Unsupported("share.web_reason_unsupported_type"),
    }
}

pub(super) fn mime_type(name: &str) -> &'static str {
    match preview_kind(name) {
        PreviewKind::Text => "text/plain; charset=utf-8",
        PreviewKind::Image(mime) | PreviewKind::Video(mime) | PreviewKind::Audio(mime) => mime,
        PreviewKind::Unsupported(_) => "application/octet-stream",
    }
}

pub(super) fn inline_disposition(name: &str) -> String {
    format!("inline; {}", disposition_value(name))
}

pub(super) fn attachment_disposition(name: &str) -> String {
    format!("attachment; {}", disposition_value(name))
}

fn disposition_value(name: &str) -> String {
    let name = name
        .chars()
        .filter(|character| !character.is_control() && *character != '\0')
        .collect::<String>();
    let safe = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, ' ' | '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let fallback = if safe.trim().is_empty() {
        "download".to_owned()
    } else {
        safe.trim().to_owned()
    };
    format!(
        "filename=\"{}\"; filename*=UTF-8''{}",
        fallback.replace(['"', '\\'], "_"),
        utf8_percent_encode(&name, RFC5987)
    )
}

const RFC5987: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub(super) const STYLE: &str = r#"
:root{color-scheme:light;--canvas:#fff;--sidebar:#f8f8f8;--card:#fcfcfc;--hover:#f0f0f0;--selected:#e7e7e7;--ink:#202020;--body:#353535;--secondary:#626262;--muted:#686868;--disabled:#858585;--divider:#eaeaea;--outline:#dcdcdc;--control:#898989;--ring:#5c5c5c}
:root[data-theme=dark]{color-scheme:dark;--canvas:#181818;--sidebar:#1c1c1c;--card:#222;--hover:#2b2b2b;--selected:#393939;--ink:#ededed;--body:#d6d6d6;--secondary:#b3b3b3;--muted:#acacac;--disabled:#888;--divider:#313131;--outline:#414141;--control:#777;--ring:#acacac}
:root[data-theme=black]{color-scheme:dark;--canvas:#000;--sidebar:#060606;--card:#090909;--hover:#151515;--selected:#242424;--ink:#ededed;--body:#d6d6d6;--secondary:#b3b3b3;--muted:#acacac;--disabled:#757575;--divider:#202020;--outline:#343434;--control:#666;--ring:#acacac}
*{box-sizing:border-box}html{min-height:100%;background:var(--canvas)}body{margin:0;min-height:100vh;display:flex;flex-direction:column;background:var(--canvas);color:var(--body);font:13px/1.5 "Microsoft YaHei UI","Segoe UI",sans-serif}a{color:inherit}
.sr-only{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}
button{appearance:none;-webkit-appearance:none}
.route-progress{position:fixed;z-index:20;inset:0 0 auto;height:2px;opacity:0;background:var(--ink);transform:translateX(-100%);pointer-events:none}.is-loading .route-progress{opacity:1;animation:route-progress 1.05s ease-in-out infinite}
.topbar{background:var(--sidebar);border-bottom:1px solid var(--divider)}.topbar-inner{min-height:50px;width:85%;margin:0 auto;padding:8px 0;display:flex;align-items:center;justify-content:space-between;gap:16px}.brand{display:flex;align-items:center;gap:9px;min-width:0;color:var(--ink);font-size:13px;font-weight:600;text-decoration:none;white-space:nowrap}.brand-logo{display:block;width:28px;height:28px;object-fit:contain;mix-blend-mode:multiply}:root[data-theme=dark] .brand-logo,:root[data-theme=black] .brand-logo{filter:invert(1);mix-blend-mode:screen}.top-actions{display:flex;align-items:center;justify-content:flex-end;gap:14px;min-width:0}.theme-controls{display:flex;align-items:center;gap:12px;flex:none;color:var(--secondary);font-size:12px}.select-control{position:relative;flex:none}.theme-controls select{appearance:none;-webkit-appearance:none;width:104px;height:32px;padding:0 39px 0 11px;border:1px solid var(--outline);border-radius:6px;background:var(--card);color:var(--body);font:inherit;cursor:pointer;outline:none;transition:border-color .11s ease,background-color .11s ease}.theme-controls select:hover{background:var(--hover)}.theme-controls select:focus{border-color:var(--ring)}.theme-controls select option{background:var(--card);color:var(--body)}.select-chevron{position:absolute;top:8px;right:11px;width:16px;height:16px;color:var(--secondary);pointer-events:none;fill:none;stroke:currentColor;stroke-width:1.2;stroke-linecap:round;stroke-linejoin:round}.switch-control{display:inline-flex;align-items:center;gap:6px;height:32px;color:var(--secondary);white-space:nowrap;cursor:pointer}.switch-input{position:absolute;width:1px;height:1px;margin:0;opacity:0;pointer-events:none}.switch-track{position:relative;display:block;flex:none;width:38px;height:20px;border:1px solid var(--control);border-radius:10px;background:var(--card);transition:background-color .13s ease,border-color .13s ease}.switch-thumb{position:absolute;top:2px;left:3px;width:14px;height:14px;border-radius:7px;background:var(--ink);transition:transform .13s ease,background-color .13s ease}.switch-input:checked+.switch-track{border-color:var(--ink);background:var(--ink)}.switch-input:checked+.switch-track .switch-thumb{transform:translateX(18px);background:var(--canvas)}.switch-input:focus-visible+.switch-track{outline:2px solid var(--ring);outline-offset:3px}
main{width:85%;margin:0 auto;padding-top:28px;flex:1;display:flex;flex-direction:column;transition:opacity .14s ease}main:focus{outline:none}main.is-refreshing{opacity:.58}main.page-enter{animation:page-enter .16s ease-out}.route-loading{min-height:220px;display:flex;align-items:center;justify-content:center;gap:10px;color:var(--secondary)}.loading-mark{width:18px;height:18px;border:2px solid var(--outline);border-top-color:var(--ink);border-radius:50%;animation:spin .8s linear infinite}
.page-head{min-height:36px;min-width:0;display:flex;align-items:center;justify-content:space-between;gap:16px;margin-bottom:10px}.page-head h1{min-width:0;margin:0;color:var(--ink);font-size:16px;line-height:1.35;font-weight:600;overflow-wrap:anywhere;word-break:break-word}.crumbs{display:flex;align-items:center;flex-wrap:wrap;gap:6px 8px;min-width:0;max-width:100%;color:var(--secondary);font-size:13px}.crumbs a,.crumbs span{min-width:0;max-width:100%;overflow-wrap:anywhere;word-break:break-word}.crumbs a{color:var(--body);text-decoration:none}.crumbs a:hover{color:var(--ink);text-decoration:underline;text-underline-offset:3px}.crumbs [aria-current]{color:var(--ink)}
.icon{display:block;width:16px;height:16px;flex:none}.icon-button,.row-action{display:inline-flex;align-items:center;justify-content:center;flex:none;width:32px;height:32px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);text-decoration:none}.row-action{width:30px;height:30px;border-color:transparent;background:transparent}.icon-button:hover,.row-action:hover{background:var(--hover);color:var(--ink)}
.icon-button:focus-visible,.row-action:focus-visible,.button:focus-visible,.page-button:focus-visible,.page-jump input:focus-visible,.page-size select:focus-visible,.page-size-submit:focus-visible,.crumbs a:focus-visible,.file-name:focus-visible{outline:2px solid var(--ring);outline-offset:2px}
.panel{background:var(--card);border:1px solid var(--outline);border-radius:4px;overflow:hidden}.listing{width:100%;border-collapse:collapse;table-layout:fixed}.listing th{height:36px;padding:0 14px;background:var(--sidebar);color:var(--secondary);font-size:12px;font-weight:400;text-align:left;border-bottom:1px solid var(--divider)}.listing td{height:54px;padding:8px 14px;vertical-align:middle;border-bottom:1px solid var(--divider)}.listing tbody tr:last-child td{border-bottom:0}.listing tbody tr:hover{background:var(--hover)}.listing .type{width:180px}.listing .size{width:120px}.listing .modified{width:160px}.listing .actions{width:92px;text-align:right;white-space:nowrap}
.file-cell{display:flex;align-items:center;gap:10px;min-width:0}.file-icon{display:inline-flex;align-items:center;justify-content:center;flex:none;width:22px;color:var(--body)}.file-icon .icon{width:18px;height:18px}.file-copy{min-width:0;flex:1;display:flex;flex-direction:column;gap:1px}.file-name{display:block;min-width:0;max-width:100%;color:var(--ink);font-size:14px;line-height:1.4;text-decoration:none;overflow-wrap:anywhere;word-break:break-word}a.file-name:hover{text-decoration:underline;text-underline-offset:3px}.mobile-meta{display:none;color:var(--secondary);font-size:12px}.unavailable{color:var(--secondary)}.unavailable .file-name{color:var(--secondary)}
.button{display:inline-flex;align-items:center;justify-content:center;gap:8px;height:34px;padding:0 12px;border:1px solid var(--ink);border-radius:4px;background:var(--ink);color:var(--canvas);font-weight:600;text-decoration:none;white-space:nowrap}.button .icon{width:15px;height:15px}.button:hover{opacity:.84}.pagination-bar{display:flex;align-items:center;justify-content:space-between;gap:12px;padding-bottom:10px}.page-size{display:flex;align-items:center;gap:8px;color:var(--secondary);font-size:12px}.page-size-control{position:relative;display:inline-flex;flex:none}.page-size-control .select-chevron{top:7px;right:8px}.page-size select{appearance:none;-webkit-appearance:none;height:30px;min-width:72px;padding:0 28px 0 8px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font:inherit;cursor:pointer}.page-size-submit{display:inline-flex;align-items:center;justify-content:center;width:30px;height:30px;padding:0;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body)}.pager{display:flex;align-items:center;justify-content:flex-end;flex-wrap:wrap;gap:8px;padding:10px 0}.pagination-bar .pager{padding:0}.page-button{display:inline-flex;align-items:center;justify-content:center;gap:6px;height:30px;padding:0 10px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font-size:12px;text-decoration:none}.page-button:hover{background:var(--hover);color:var(--ink)}.page-button.disabled{color:var(--disabled);background:var(--card)}.page-jump{display:flex;align-items:center;gap:6px}.page-jump input[type=number]{width:58px;height:30px;padding:0 6px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font:inherit;text-align:center}.page-jump .page-button{padding:0 8px}.page-status{color:var(--secondary);font-size:12px;white-space:nowrap}
.empty{min-height:150px;display:flex;align-items:center;justify-content:center;padding:28px;text-align:center;color:var(--secondary)}.empty p{margin:0}.panel-head{min-height:36px;padding:8px 14px;display:flex;align-items:center;justify-content:space-between;gap:16px;border-bottom:1px solid var(--divider);color:var(--secondary);font-size:12px}.panel-head h1{min-width:0;margin:0;color:var(--body);font-size:13px;font-weight:400;overflow-wrap:anywhere}.text-preview{margin:0;padding:18px 20px;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;background:var(--card);color:var(--body);font:12px/1.7 Consolas,"SFMono-Regular",monospace}
.media{min-height:220px;display:grid;place-items:center;background:var(--canvas)}.media img,.media video{display:block;max-width:100%;max-height:75vh}.media audio{display:block;width:min(520px,calc(100% - 32px))}.media-meta{margin:8px 0 0;color:var(--secondary);font-size:12px}.site-footer{width:85%;min-height:48px;margin:auto auto 0;padding:14px 0;border-top:1px solid var(--divider);display:flex;align-items:center;justify-content:space-between;gap:16px;color:var(--secondary);font-size:12px}.site-footer>span{min-width:0;overflow-wrap:anywhere}.version{color:var(--muted);white-space:nowrap}
.upload-panel{margin-top:14px;padding:14px;border:1px solid var(--outline);border-radius:4px;background:var(--card)}.upload-head{display:flex;align-items:center;justify-content:space-between;gap:12px}.upload-head h2{margin:0;color:var(--ink);font-size:13px;font-weight:600}.upload-actions{display:flex;gap:8px}.upload-cancel{border-color:var(--outline);background:var(--canvas);color:var(--body)}.upload-status{display:flex;flex-direction:column;gap:8px;margin-top:10px}.upload-row{display:grid;grid-template-columns:minmax(0,1fr) 140px auto;align-items:center;gap:10px;min-width:0;color:var(--body);font-size:12px}.upload-row-name{min-width:0;overflow-wrap:anywhere}.upload-progress{height:3px;border-radius:2px;background:var(--divider);overflow:hidden}.upload-progress-bar{height:100%;width:0;background:var(--ink)}.upload-row-state{color:var(--secondary);white-space:nowrap}
@keyframes spin{to{transform:rotate(360deg)}}@keyframes route-progress{0%{transform:translateX(-100%)}50%{transform:translateX(20%)}100%{transform:translateX(100%)}}@keyframes page-enter{from{opacity:.58}to{opacity:1}}
@media(max-width:640px){.topbar-inner,main,.site-footer{width:calc(100% - 24px)}.topbar-inner{gap:10px}.top-actions{gap:8px}.brand{gap:7px}.theme-controls{gap:6px}main{padding-top:18px}.page-head{align-items:flex-start}.crumbs{gap:5px 6px;padding-top:6px}.listing .type,.listing .size,.listing .modified{display:none}.listing th,.listing td{padding-left:10px;padding-right:10px}.listing td{height:60px}.listing .actions{width:72px}.mobile-meta{display:block}.button{height:32px;padding:0 10px}.pagination-bar{flex-wrap:wrap;gap:8px}.pagination-bar .pager{flex:1;justify-content:flex-end}.pager{justify-content:space-between}.text-preview{padding:14px}.site-footer{padding:12px 0}}
@media(max-width:640px){.upload-head{align-items:flex-start;flex-wrap:wrap}.upload-row{grid-template-columns:minmax(0,1fr) auto}.upload-progress{grid-column:1/-1;grid-row:2}}
@media(max-width:360px){.topbar-inner{flex-wrap:wrap}.top-actions{width:100%}.theme-controls{width:100%;justify-content:space-between}}
@media(prefers-reduced-motion:reduce){*{animation-duration:.01ms!important;animation-iteration-count:1!important;transition-duration:.01ms!important}}
.sort-link{display:inline-flex;align-items:center;gap:4px;height:28px;padding:0;border:0;background:transparent;color:inherit;font:inherit;text-decoration:none;white-space:nowrap;cursor:pointer}.sort-link:hover{color:var(--ink)}.sort-link:focus-visible,.search-control input:focus-visible{outline:2px solid var(--ring);outline-offset:2px}.sort-link .icon{width:12px;height:12px;color:var(--secondary)}.sort-mobile{display:none}
.list-controls{display:flex;align-items:center;justify-content:flex-end;flex-wrap:wrap;gap:12px;margin-left:auto}.search-form{display:flex;align-items:center;gap:6px;min-width:0;flex:1 1 240px;max-width:420px}.search-control{position:relative;display:flex;flex:1;min-width:0}.search-control input[type=search]{appearance:none;-webkit-appearance:none;width:100%;height:30px;padding:0 34px 0 9px;border:1px solid var(--outline);border-radius:4px;background:var(--canvas);color:var(--body);font:inherit;outline:none}.search-control input[type=search]::placeholder{color:var(--muted)}.search-control input[type=search]:focus{border-color:var(--ring)}.search-submit{position:absolute;top:0;right:0;width:30px;padding:0;border-color:transparent;background:transparent}.search-submit:hover{background:var(--hover)}.search-clear{padding:0 8px;white-space:nowrap}.pagination-bar{justify-content:flex-start;flex-wrap:wrap}
@media(max-width:640px){.sort-link{display:none}.sort-mobile{display:inline}.pagination-bar{gap:8px}.search-form{flex:1 1 100%;max-width:none;order:-1}.search-control input[type=search]{height:38px;padding:0 42px 0 11px;font-size:14px}.search-submit{width:38px;height:38px}.search-clear{height:38px;min-width:38px;padding:0 12px}.list-controls{width:100%;margin-left:0;justify-content:space-between;gap:8px}}
"#;

pub(super) const SCRIPT: &str = r#"
(()=>{
const storageKey="casurea.file-share.theme";
const root=document.documentElement;
const systemDark=window.matchMedia("(prefers-color-scheme: dark)");
let preferences={theme:"system",pureBlack:true};
try{
const saved=JSON.parse(localStorage.getItem(storageKey)||"null");
if(saved&&["system","light","dark"].includes(saved.theme))preferences.theme=saved.theme;
if(saved&&typeof saved.pureBlack==="boolean")preferences.pureBlack=saved.pureBlack;
}catch(_){}
function isDark(){return preferences.theme==="dark"||(preferences.theme==="system"&&systemDark.matches)}
function applyTheme(){
root.dataset.theme=isDark()?(preferences.pureBlack?"black":"dark"):"light";
const select=document.getElementById("theme-select");
const pureBlack=document.getElementById("pure-black");
if(select)select.value=preferences.theme;
if(pureBlack)pureBlack.checked=preferences.pureBlack;
}
function saveTheme(){
try{localStorage.setItem(storageKey,JSON.stringify(preferences))}catch(_){}
applyTheme();
}
applyTheme();
function bindTheme(){
const select=document.getElementById("theme-select");
const pureBlack=document.getElementById("pure-black");
select.addEventListener("change",()=>{preferences.theme=select.value;saveTheme()});
pureBlack.addEventListener("change",()=>{preferences.pureBlack=pureBlack.checked;saveTheme()});
const onSystemTheme=()=>{if(preferences.theme==="system")applyTheme()};
if(systemDark.addEventListener)systemDark.addEventListener("change",onSystemTheme);
else systemDark.addListener(onSystemTheme);
applyTheme();
}
const visitorName="casurea_visitor";
let visitorMemory="";
function freshVisitor(){return crypto.randomUUID?crypto.randomUUID():Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,"0")).join("")}
function readVisitor(){try{const hit=document.cookie.split(";").map(v=>v.trim()).find(v=>v.startsWith(visitorName+"="));return hit?decodeURIComponent(hit.slice(visitorName.length+1)):""}catch(_){return ""}}
function visitorId(){let value=readVisitor();if(!value){value=visitorMemory||freshVisitor();visitorMemory=value;try{document.cookie=visitorName+"="+encodeURIComponent(value)+"; Path=/; SameSite=Lax"}catch(_){}}return value}
function heartbeat(){fetch("/api/heartbeat?id="+encodeURIComponent(visitorId()),{cache:"no-store",credentials:"same-origin"}).catch(()=>{})}
function targetUrl(value){
let url;
try{url=new URL(value,location.href)}catch(_){return null}
if(url.origin!==location.origin)return null;
if(url.pathname!=="/"&&!url.pathname.startsWith("/view/"))return null;
return url;
}
let activeRequest=null;
let requestSerial=0;
function requestText(panel,message){
panel.className="panel";
const empty=document.createElement("div");
empty.className="empty";
const paragraph=document.createElement("p");
paragraph.textContent=message;
empty.append(paragraph);
panel.append(empty);
return panel;
}
async function navigate(destination,restoreScroll){
const url=targetUrl(destination);
if(!url){location.assign(destination);return}
if(activeRequest)activeRequest.abort();
activeRequest=new AbortController();
const serial=++requestSerial;
const app=document.getElementById("app");
const summary=document.getElementById("page-summary");
root.classList.add("is-loading");
app.classList.add("is-refreshing");
app.setAttribute("aria-busy","true");
try{
const response=await fetch("/api/page?path="+encodeURIComponent(url.pathname+url.search),{signal:activeRequest.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json"}});
if(!response.ok)throw new Error("page");
const page=await response.json();
if(serial!==requestSerial)return;
app.innerHTML=page.content;
summary.textContent=page.summary||"";
document.title=page.title+" · Casurea Tools";
}catch(error){
if(error&&error.name==="AbortError")return;
if(serial!==requestSerial)return;
app.replaceChildren(requestText(document.createElement("section"),document.body.dataset.loadFailed||""));
summary.textContent="";
document.title="Casurea Tools";
}finally{
if(serial===requestSerial){
root.classList.remove("is-loading");
app.classList.remove("is-refreshing");
app.classList.remove("page-enter");
void app.offsetWidth;
app.classList.add("page-enter");
app.setAttribute("aria-busy","false");
try{app.focus({preventScroll:true})}catch(_){}
requestAnimationFrame(()=>window.scrollTo(0,restoreScroll));
}
}
}
function routeTo(url){
const next=url.pathname+url.search+url.hash;
if(next!==location.pathname+location.search+location.hash){
history.replaceState(Object.assign({},history.state||{},{scrollY:window.scrollY}),"",location.href);
history.pushState({scrollY:0},"",next);
}
navigate(url.href,0);
}
let uploadQueue=[];
let uploadRequest=null;
let uploadRunning=false;
function uploadPanel(){return document.querySelector(".upload-panel")}
function uploadStatus(file,state,progress){
const status=document.getElementById("upload-status");
const panel=uploadPanel();
if(!status||!panel)return null;
let row=Array.from(status.children).find(item=>item.dataset.file===file.name);
if(!row){
row=document.createElement("div");
row.className="upload-row";
row.dataset.file=file.name;
const name=document.createElement("span");name.className="upload-row-name";name.textContent=file.name;
const bar=document.createElement("div");bar.className="upload-progress";
const fill=document.createElement("div");fill.className="upload-progress-bar";bar.append(fill);
const label=document.createElement("span");label.className="upload-row-state";
row.append(name,bar,label);
status.append(row);
}
const fill=row.querySelector(".upload-progress-bar");
const label=row.querySelector(".upload-row-state");
if(fill)fill.style.width=Math.max(0,Math.min(100,progress||0))+"%";
if(label&&state)label.textContent=state;
return row;
}
function uploadError(panel,status){
if(status===403)return panel.dataset.forbidden;
if(status===413)return panel.dataset.tooLarge;
if(status===503)return panel.dataset.busy;
if(status===507)return panel.dataset.noSpace;
if(status===400)return panel.dataset.badName;
return panel.dataset.failed;
}
function runUploads(){
if(uploadRunning||uploadQueue.length===0)return;
const panel=uploadPanel();
if(!panel)return;
uploadRunning=true;
const cancel=document.getElementById("upload-cancel");
if(cancel)cancel.hidden=false;
const next=()=>{
if(uploadQueue.length===0){
uploadRunning=false;uploadRequest=null;
if(cancel)cancel.hidden=true;
setTimeout(()=>navigate(location.pathname+location.search,window.scrollY),350);
return;
}
const file=uploadQueue.shift();
uploadStatus(file,panel.dataset.uploading,0);
const xhr=new XMLHttpRequest();
uploadRequest=xhr;
const url=panel.dataset.uploadUrl+"?name="+encodeURIComponent(file.name);
xhr.open("POST",url,true);
xhr.setRequestHeader("X-Casurea-Upload","1");
xhr.setRequestHeader("Content-Type","application/octet-stream");
xhr.upload.onprogress=event=>{if(event.lengthComputable)uploadStatus(file,panel.dataset.uploading,event.loaded/event.total*100)};
xhr.onload=()=>{
if(xhr.status===201){
let name=file.name;
try{name=JSON.parse(xhr.responseText).name||name}catch(_){}
uploadStatus(file,panel.dataset.completed+" · "+name,100);
}else uploadStatus(file,uploadError(panel,xhr.status),0);
next();
};
xhr.onerror=()=>{uploadStatus(file,panel.dataset.failed,0);next()};
xhr.onabort=()=>{uploadStatus(file,panel.dataset.cancelled,0);next()};
xhr.send(file);
};
next();
}
function startUploads(files){
const panel=uploadPanel();
if(!panel)return;
for(const file of files){uploadQueue.push(file);uploadStatus(file,"",0)}
runUploads();
}
function cancelUploads(){
if(uploadRequest)uploadRequest.abort();
if(uploadQueue.length){
const panel=uploadPanel();
const files=uploadQueue.splice(0);
for(const file of files)uploadStatus(file,panel?panel.dataset.cancelled:"",0);
}
}
function submitForm(form){
const params=new URLSearchParams();
for(const entry of new FormData(form).entries())if(typeof entry[1]==="string")params.set(entry[0],entry[1]);
const url=new URL(form.getAttribute("action")||location.href,location.href);
url.search=params.toString();
const target=targetUrl(url.href);
if(target)routeTo(target);
else form.submit();
}
function start(){
bindTheme();
if("scrollRestoration" in history)history.scrollRestoration="manual";
history.replaceState(Object.assign({},history.state||{},{scrollY:0}),"",location.href);
document.addEventListener("click",event=>{
if(event.defaultPrevented||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
const uploadButton=event.target instanceof Element?event.target.closest('#upload-select'):null;
if(uploadButton){const input=document.getElementById("upload-input");if(input)input.click();return}
const uploadCancel=event.target instanceof Element?event.target.closest('#upload-cancel'):null;
if(uploadCancel){cancelUploads();return}
const link=event.target instanceof Element?event.target.closest("a[href]"):null;
if(!link||link.target&&link.target!=="_self")return;
const url=targetUrl(link.href);
if(!url)return;
event.preventDefault();
routeTo(url);
});
document.addEventListener("change",event=>{
const uploadInput=event.target instanceof Element?event.target.closest('#upload-input'):null;
if(uploadInput){startUploads(Array.from(uploadInput.files||[]));return}
const select=event.target instanceof Element?event.target.closest("select[data-page-size]"):null;
if(select&&select.form)submitForm(select.form);
});
document.addEventListener("submit",event=>{
const form=event.target instanceof Element?event.target.closest("form.page-jump,form.page-size,form.search-form"):null;
if(!form)return;
event.preventDefault();
submitForm(form);
});
window.addEventListener("popstate",event=>{
const saved=event.state&&Number.isFinite(event.state.scrollY)?event.state.scrollY:0;
navigate(location.href,saved);
});
heartbeat();
setInterval(heartbeat,15000);
document.addEventListener("visibilitychange",()=>{if(!document.hidden)heartbeat()});
navigate(location.pathname+location.search,0);
}
if(document.readyState==="loading")document.addEventListener("DOMContentLoaded",start,{once:true});
else start();
})();
"#;
