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

mod assets;
mod directory;
mod preview;

pub(super) use assets::{SCRIPT, STYLE, fingerprint};
pub(super) use directory::directory_page;
pub(super) use preview::{media_preview_page, text_preview_page, unsupported_preview_page};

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
pub(super) const DEFAULT_DIRECTORY_PAGE_SIZE: usize = 50;
pub(super) const SEARCH_QUERY_LIMIT: usize = 200;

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

    pub(super) fn key(self) -> &'static str {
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

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Ascending => "asc",
            Self::Descending => "desc",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DirectoryQuery {
    pub(super) page: usize,
    pub(super) size: usize,
    pub(super) search: String,
    pub(super) sort: DirectorySort,
    pub(super) direction: SortDirection,
}

impl DirectoryQuery {
    pub(super) const SIZES: [usize; 4] = [20, 50, 100, path::DIRECTORY_PAGE_SIZE];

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

pub(super) fn decode_query_component(value: &str) -> String {
    let value = value.replace('+', " ");
    percent_decode_str(&value).decode_utf8_lossy().into_owned()
}

pub(super) fn compare_name(left: &path::DirectoryEntry, right: &path::DirectoryEntry) -> Ordering {
    left.name
        .to_lowercase()
        .cmp(&right.name.to_lowercase())
        .then_with(|| left.name.cmp(&right.name))
}

pub(super) fn sort_entries(entries: &mut [path::DirectoryEntry], query: &DirectoryQuery) {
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

pub(super) fn directory_href(current: &str, query: &DirectoryQuery, page: usize) -> String {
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

pub(super) fn sort_state_inputs(query: &DirectoryQuery) -> String {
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

pub(super) fn spa_shell(text: WebText<'_>) -> Vec<u8> {
    let version = env!("CTS_VERSION");
    let style_version = format!("{version}-{}", fingerprint(STYLE.as_bytes()));
    let script_version = format!("{version}-{}", fingerprint(SCRIPT.as_bytes()));
    let mark_version = format!("{version}-{}", fingerprint(super::APP_MARK));
    let icon_version = format!("{version}-{}", fingerprint(super::APP_ICON));
    let loading = escape(text.get("share.web_loading"));
    let load_failed = escape(text.get("share.web_load_failed"));
    let theme = escape(text.get("share.web_theme"));
    format!(
        r#"<!doctype html><html lang="{lang}" data-theme="light"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light dark"><title>{home} · Casurea Tools</title><link rel="icon" href="/assets/app.ico?v={icon_version}"><link rel="stylesheet" href="/assets/file-share.css?v={style_version}"><script src="/assets/file-share.js?v={script_version}"></script></head><body data-loading="{loading}" data-load-failed="{load_failed}"><div class="route-progress" aria-hidden="true"></div><header class="topbar"><div class="topbar-inner"><a class="brand" href="/"><img class="brand-logo" src="/assets/app-mark.png?v={mark_version}" width="28" height="28" alt=""><span>Casurea Tools</span></a><div class="top-actions"><div class="theme-controls"><div class="select-control"><label class="sr-only" for="theme-select">{theme}</label><select id="theme-select" aria-label="{theme}"><option value="system">{system}</option><option value="light">{light}</option><option value="dark">{dark}</option></select><svg class="select-chevron" viewBox="0 0 16 16" aria-hidden="true" focusable="false"><path d="M4.25 6.25 8 10l3.75-3.75"></path></svg></div><label class="switch-control" for="pure-black"><input id="pure-black" class="switch-input" type="checkbox" role="switch" checked><span class="switch-track" aria-hidden="true"><span class="switch-thumb"></span></span><span>{pure_black}</span></label></div></div></div></header><main id="app" tabindex="-1" aria-live="polite" aria-busy="true"><div class="route-loading" role="status"><span class="loading-mark" aria-hidden="true"></span><span>{loading}</span></div></main><footer class="site-footer"><span id="page-summary"></span><span>Casurea Tools <span class="version">v{version}</span></span></footer></body></html>"#,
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

pub(super) fn count_summary(directories: usize, files: usize, text: WebText<'_>) -> String {
    format!(
        "{} · {}",
        text.format("share.web_directory_count", "count", directories),
        text.format("share.web_file_count", "count", files)
    )
}

pub(super) fn action_link(href: &str, label: &str, icon_name: &str, class: &str) -> String {
    let label = escape(label);
    format!(
        "<a class=\"{class}\" href=\"{}\" aria-label=\"{label}\" title=\"{label}\">{}</a>",
        escape(href),
        icon(icon_name)
    )
}

pub(super) fn file_icon(directory: bool, name: &str) -> &'static str {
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

pub(super) fn icon(name: &str) -> &'static str {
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
        "upload" => svg!(
            "<path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><path d=\"m17 8-5-5-5 5\"/><path d=\"M12 3v12\"/>"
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

pub(super) fn preview_label<'a>(kind: &PreviewKind, text: WebText<'a>) -> &'a str {
    match kind {
        PreviewKind::Text => text.get("share.web_kind_text"),
        PreviewKind::Image(_) => text.get("share.web_kind_image"),
        PreviewKind::Video(_) => text.get("share.web_kind_video"),
        PreviewKind::Audio(_) => text.get("share.web_kind_audio"),
        PreviewKind::Unsupported(_) => text.get("share.web_kind_download"),
    }
}

pub(super) fn human_modified(modified: Option<SystemTime>) -> String {
    modified.map_or_else(
        || "—".to_owned(),
        |value| {
            chrono::DateTime::<chrono::Local>::from(value)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

pub(super) fn escape(text: &str) -> String {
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

pub(super) fn disposition_value(name: &str) -> String {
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

pub(super) const RFC5987: &AsciiSet = &NON_ALPHANUMERIC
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

pub(super) fn human_size(bytes: u64) -> String {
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
