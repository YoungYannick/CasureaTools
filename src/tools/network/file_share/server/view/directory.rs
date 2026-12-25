use super::*;

pub(in super::super) fn directory_page(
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
    if can_upload {
        let upload_url = if encoded_current.is_empty() {
            format!("/api/upload/{}/", share.id)
        } else {
            format!("/api/upload/{}/{}/", share.id, encoded_current)
        };
        content.push_str(&format!(
            "<section class=\"panel upload-panel\" data-upload-url=\"{}\" data-uploading=\"{}\" data-completed=\"{}\" data-failed=\"{}\" data-cancelled=\"{}\" data-forbidden=\"{}\" data-too-large=\"{}\" data-busy=\"{}\" data-no-space=\"{}\" data-bad-name=\"{}\"><div class=\"upload-head\"><h2>{}</h2><div class=\"upload-actions\"><input id=\"upload-input\" class=\"sr-only\" type=\"file\" multiple><button class=\"button\" id=\"upload-select\" type=\"button\">{}<span>{}</span></button><button class=\"button upload-cancel\" id=\"upload-cancel\" type=\"button\" hidden>{}</button></div></div><div id=\"upload-status\" class=\"upload-status\" aria-live=\"polite\"></div></section>",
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
            icon("upload"),
            escape(text.get("share.web_upload_select")),
            escape(text.get("share.web_upload_cancel"))
        ));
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
    PageData {
        title: share.name.clone(),
        summary,
        content,
    }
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
