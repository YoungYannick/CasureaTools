use super::*;

pub(in super::super) fn text_preview_page(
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
pub(in super::super) fn media_preview_page(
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

pub(in super::super) fn unsupported_preview_page(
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
