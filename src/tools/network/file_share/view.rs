use super::*;
use crate::tools::network::file_share::request_log::RequestLogEntry;
use chrono::{DateTime, Local};
use percent_encoding::percent_decode_str;

fn sync<T: Clone + PartialEq + 'static>(current: ModelRc<T>, items: Vec<T>) -> ModelRc<T> {
    if items.is_empty() {
        return ModelRc::default();
    }
    if let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() {
        let previous = model.row_count();
        for (index, item) in items.iter().take(previous).enumerate() {
            if model.row_data(index).as_ref() != Some(item) {
                model.set_row_data(index, item.clone());
            }
        }
        if items.len() > previous {
            for item in items.into_iter().skip(previous) {
                model.push(item);
            }
        } else if items.len() < previous {
            for index in (items.len()..previous).rev() {
                model.remove(index);
            }
        }
        return current;
    }
    model(items)
}

pub fn refresh(app: &AppWindow, controller: &Controller, availability: bool) {
    let (
        config,
        status,
        endpoints,
        message,
        notice,
        rules_open,
        rules_error,
        upload_open,
        upload_error,
        edit_open,
        edit_error,
    ) = {
        let inner = controller.lock();
        (
            inner.config.clone(),
            inner.status,
            inner.endpoints.clone(),
            inner.message,
            inner.notice,
            inner.rules_open,
            inner.rules_error,
            inner.upload_open,
            inner.upload_error,
            inner.editor.is_some(),
            inner.editor_error,
        )
    };
    let global = app.global::<FileShare>();
    global.set_status(status.index());
    global.set_port_text(config.port.to_string().into());
    global.set_allow_external(config.allow_external);
    global.set_trusted_cidrs(model(
        config
            .trusted
            .iter()
            .map(|network| network.to_string().into())
            .collect(),
    ));
    if availability || global.get_shares().row_count() != config.shares.len() {
        global.set_shares(model(
            config
                .shares
                .iter()
                .map(|share| {
                    let available = path::recheck(&share.path, share.kind);
                    let active = share.enabled && available;
                    ShareRow {
                        id: share.id.clone().into(),
                        name: share.name.clone().into(),
                        path: share.path.to_string_lossy().into_owned().into(),
                        kind: if share.kind == SharedPathKind::Directory {
                            tr(app, "share.directory")
                        } else {
                            tr(app, "share.file_kind")
                        },
                        kind_code: if share.kind == SharedPathKind::Directory {
                            0
                        } else {
                            1
                        },
                        available: active,
                        status: if !share.enabled {
                            tr(app, "share.disabled")
                        } else if available {
                            tr(app, "share.available")
                        } else {
                            tr(app, "share.unavailable")
                        },
                    }
                })
                .collect(),
        ));
    }
    let endpoint_rows = endpoints
        .chunks(2)
        .map(|row| {
            let endpoint = |endpoint: &Endpoint| ShareEndpoint {
                family: endpoint.family.into(),
                url: endpoint.url.clone().into(),
            };
            ShareEndpointRow {
                first: endpoint(&row[0]),
                second: row.get(1).map(endpoint).unwrap_or(ShareEndpoint {
                    family: SharedString::default(),
                    url: SharedString::default(),
                }),
                has_second: row.len() > 1,
            }
        })
        .collect::<Vec<_>>();
    let current = global.get_endpoint_rows();
    let unchanged = current.row_count() == endpoint_rows.len()
        && current.iter().zip(&endpoint_rows).all(|(current, next)| {
            current.first.family == next.first.family
                && current.first.url == next.first.url
                && current.second.family == next.second.family
                && current.second.url == next.second.url
                && current.has_second == next.has_second
        });
    if !unchanged {
        global.set_endpoint_rows(model(endpoint_rows));
    }
    let (transfers, visitors) = controller.activity.snapshot();
    global.set_visitors(visitors as i32);
    global.set_active_downloads(controller.activity.active_transfers() as i32);
    global.set_transfers(sync(
        global.get_transfers(),
        transfers
            .into_iter()
            .map(|transfer| transfer_row(app, transfer))
            .collect(),
    ));
    let method = global.get_log_method().to_string();
    let status = global.get_log_status().to_string();
    let query = global.get_log_query().to_string();
    let entries = controller.request_log.snapshot(config.log_limit);
    let entries = entries
        .into_iter()
        .filter(|entry| log_matches(entry, &config, &method, &status, &query))
        .collect::<Vec<_>>();
    global.set_log_methods(sync(
        global.get_log_methods(),
        std::iter::once(SharedString::default())
            .chain(LOG_METHODS.iter().map(|value| (*value).into()))
            .collect(),
    ));
    global.set_log_statuses(sync(
        global.get_log_statuses(),
        std::iter::once(SharedString::default())
            .chain(LOG_STATUSES.iter().map(|value| value.to_string().into()))
            .collect(),
    ));
    global.set_log_limits(sync(
        global.get_log_limits(),
        LOG_LIMITS
            .iter()
            .map(|value| value.to_string().into())
            .collect(),
    ));
    if let Some(index) = LOG_LIMITS
        .iter()
        .position(|limit| *limit == config.log_limit)
    {
        global.set_log_limit_index(index as i32);
    }
    global.set_log_count(format!("{} / {}", entries.len(), config.log_limit).into());
    global.set_request_logs(sync(
        global.get_request_logs(),
        entries
            .iter()
            .map(|entry| request_log_row(app, entry))
            .collect(),
    ));
    global.set_message(
        message
            .or(notice)
            .map_or_else(SharedString::default, |key| tr(app, key)),
    );
    global.set_rules_open(rules_open);
    if rules_open {
        global.set_rules_error(rules_error.map_or_else(SharedString::default, |key| tr(app, key)));
    } else {
        global.set_rules_error(SharedString::default());
    }
    global.set_upload_open(upload_open);
    if upload_open {
        global
            .set_upload_error(upload_error.map_or_else(SharedString::default, |key| tr(app, key)));
    } else {
        global.set_upload_error(SharedString::default());
    }
    global.set_edit_open(edit_open);
    if edit_open {
        global.set_edit_error(edit_error.map_or_else(SharedString::default, |key| tr(app, key)));
    } else {
        global.set_edit_error(SharedString::default());
    }
}

fn log_matches(
    entry: &RequestLogEntry,
    config: &RuntimeConfig,
    method: &str,
    status: &str,
    query: &str,
) -> bool {
    let method = method.trim();
    let method_matches =
        method.is_empty() || method == "*" || entry.method.eq_ignore_ascii_case(method);
    let status = status.trim();
    let status_matches =
        status.is_empty() || status == "*" || status.parse::<u16>().ok() == Some(entry.status);
    if !method_matches || !status_matches {
        return false;
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let share_name = config
        .share(&entry.share_id)
        .map_or("", |share| share.name.as_str());
    [
        entry.request_id.as_str(),
        entry.target.as_str(),
        display_url(&entry.target).as_str(),
        entry.source_ip.as_str(),
        entry.user_agent.as_str(),
        entry.share_id.as_str(),
        share_name,
        entry.share_path.as_str(),
        display_url(&entry.referer).as_str(),
        entry.error.as_str(),
    ]
    .iter()
    .any(|value| value.to_lowercase().contains(&query))
}

fn request_log_row(app: &AppWindow, entry: &RequestLogEntry) -> ShareRequestLog {
    ShareRequestLog {
        id: entry.request_id.clone().into(),
        time: display_time(&entry.started_at).into(),
        method: entry.method.clone().into(),
        status: if entry.status == 0 {
            "—".into()
        } else {
            entry.status.to_string().into()
        },
        status_code: entry.status as i32,
        source: entry.source_ip.clone().into(),
        target: display_url(&entry.target).into(),
        duration: format!("{} ms", entry.duration_ms).into(),
        outcome: tr(app, entry.outcome.key()),
    }
}

fn display_url(value: &str) -> String {
    let Some((path, query)) = value.split_once('?') else {
        return decode_percent(value);
    };
    let path = decode_percent(path);
    let query = query
        .split('&')
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let key = decode_query(key);
            let value = decode_query(value);
            let value = if path == "/api/page" && key == "path" {
                decode_nested_path(&value)
            } else {
                value
            };
            if part.contains('=') {
                format!("{key}={value}")
            } else {
                key
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{path}?{query}")
}

fn decode_percent(value: &str) -> String {
    percent_decode_str(value).decode_utf8_lossy().into_owned()
}

fn decode_query(value: &str) -> String {
    decode_percent(&value.replace('+', " "))
}

fn decode_nested_path(value: &str) -> String {
    let Some((path, query)) = value.split_once('?') else {
        return decode_percent(value);
    };
    let path = decode_percent(path);
    let query = query
        .split('&')
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let key = decode_query(key);
            let value = decode_query(value);
            if part.contains('=') {
                format!("{key}={value}")
            } else {
                key
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{path}?{query}")
}

fn display_time(value: &str) -> String {
    DateTime::parse_from_rfc3339(value).map_or_else(
        |_| value.to_owned(),
        |time| {
            time.with_timezone(&Local)
                .format("%H:%M:%S%.3f")
                .to_string()
        },
    )
}

pub(super) fn request_log_detail_rows(
    app: &AppWindow,
    entry: &RequestLogEntry,
    config: &RuntimeConfig,
) -> Vec<ShareLogDetailRow> {
    let mut rows = Vec::new();
    let tone = |status: u16| {
        if status >= 500 {
            3
        } else if status >= 400 {
            2
        } else if status == 0 {
            0
        } else {
            1
        }
    };

    detail_section(&mut rows, tr(app, "share.log_request_info"));
    detail_field(
        &mut rows,
        tr(app, "share.log_request_id"),
        entry.request_id.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_started_at"),
        entry.started_at.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_method"),
        entry.method.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_protocol"),
        entry.protocol.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_target"),
        display_url(&entry.target),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_status"),
        if entry.status == 0 {
            "—".to_owned()
        } else {
            entry.status.to_string()
        },
        tone(entry.status),
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_outcome"),
        tr(app, entry.outcome.key()),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_duration"),
        format!("{} ms", entry.duration_ms),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_error"),
        entry.error.clone(),
        if entry.error.is_empty() { 0 } else { 3 },
    );

    detail_section(&mut rows, tr(app, "share.log_client_info"));
    detail_field(
        &mut rows,
        tr(app, "share.log_source_ip"),
        entry.source_ip.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_user_agent"),
        entry.user_agent.clone(),
        0,
    );
    detail_field(&mut rows, tr(app, "share.log_host"), entry.host.clone(), 0);
    detail_field(
        &mut rows,
        tr(app, "share.log_referer"),
        display_url(&entry.referer),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_accept_language"),
        entry.accept_language.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_range"),
        entry.range.clone(),
        0,
    );

    detail_section(&mut rows, tr(app, "share.log_http_info"));
    detail_field(
        &mut rows,
        tr(app, "share.log_request_content_type"),
        entry.request_content_type.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_request_content_length"),
        entry
            .request_content_length
            .map(|length| format!("{length} B"))
            .unwrap_or_default(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_response_content_type"),
        entry.response_content_type.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_response_content_length"),
        format!("{} B", entry.response_content_length),
        0,
    );

    detail_section(&mut rows, tr(app, "share.log_share_info"));
    detail_field(
        &mut rows,
        tr(app, "share.log_share_id"),
        entry.share_id.clone(),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_share_name"),
        config
            .share(&entry.share_id)
            .map_or("", |share| share.name.as_str()),
        0,
    );
    detail_field(
        &mut rows,
        tr(app, "share.log_share_path"),
        entry.share_path.clone(),
        0,
    );

    detail_section(&mut rows, tr(app, "share.log_headers"));
    if entry.headers.is_empty() {
        rows.push(ShareLogDetailRow {
            kind: 2,
            label: "—".into(),
            value: SharedString::default(),
            tone: 0,
        });
    } else {
        for header in &entry.headers {
            detail_field(&mut rows, header.name.as_str(), header.value.clone(), 0);
        }
    }
    rows
}

fn detail_section(rows: &mut Vec<ShareLogDetailRow>, title: SharedString) {
    rows.push(ShareLogDetailRow {
        kind: 0,
        label: title,
        value: SharedString::default(),
        tone: 0,
    });
}

fn detail_field(
    rows: &mut Vec<ShareLogDetailRow>,
    label: impl Into<SharedString>,
    value: impl Into<String>,
    tone: i32,
) {
    let value = value.into();
    rows.push(ShareLogDetailRow {
        kind: 1,
        label: label.into(),
        value: if value.is_empty() {
            "—".into()
        } else {
            value.into()
        },
        tone,
    });
}

pub(super) fn request_log_detail_text(rows: &[ShareLogDetailRow]) -> String {
    let mut output = String::new();
    for row in rows {
        if row.kind == 0 {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(&row.label);
            output.push('\n');
        } else if row.kind == 1 {
            output.push_str(&row.label);
            output.push_str(": ");
            output.push_str(&row.value);
            output.push('\n');
        } else {
            output.push_str(&row.label);
            output.push('\n');
        }
    }
    output.trim_end().to_owned()
}

fn transfer_row(app: &AppWindow, transfer: TransferView) -> ShareTransfer {
    let progress = if transfer.total == 0 {
        if transfer.state == TransferState::Completed {
            1.0
        } else {
            0.0
        }
    } else {
        transfer.sent as f32 / transfer.total as f32
    };
    ShareTransfer {
        file: transfer.file.into(),
        source: transfer.source.into(),
        progress,
        sent: bytes(transfer.sent).into(),
        total: bytes(transfer.total).into(),
        speed: if transfer.state == TransferState::Active && transfer.speed > 0 {
            format!("{}/s", bytes(transfer.speed)).into()
        } else {
            "—".into()
        },
        state: tr(app, transfer.state.key()),
        active: transfer.state == TransferState::Active,
        kind: tr(
            app,
            match transfer.kind {
                TransferKind::Download => "share.transfer_download",
                TransferKind::Preview => "share.transfer_preview",
                TransferKind::Upload => "share.transfer_upload",
            },
        ),
    }
}

fn bytes(bytes: u64) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_lists_release_the_previous_model() {
        let rows = std::rc::Rc::new(VecModel::from(vec![String::from("result")]));
        let observer = std::rc::Rc::downgrade(&rows);
        let current = ModelRc::from(rows.clone());
        drop(rows);
        let empty = sync(current, vec![]);
        assert_eq!(empty.row_count(), 0);
        assert!(observer.upgrade().is_none());
    }

    fn entry() -> RequestLogEntry {
        RequestLogEntry {
            request_id: "req-test".into(),
            started_at: "2026-12-24T12:00:00.000+08:00".into(),
            method: "GET".into(),
            protocol: "HTTP/1.1".into(),
            target: "/view/docs/report.txt?q=年度报告".into(),
            status: 404,
            outcome: request_log::RequestOutcome::Completed,
            duration_ms: 9,
            source_ip: "192.168.1.8".into(),
            user_agent: "Fixture Agent".into(),
            host: "localhost".into(),
            referer: String::new(),
            accept_language: String::new(),
            range: String::new(),
            request_content_type: String::new(),
            request_content_length: None,
            response_content_type: "text/plain".into(),
            response_content_length: 32,
            share_id: "docs".into(),
            share_path: "report.txt".into(),
            error: "not_found".into(),
            headers: Vec::new(),
        }
    }

    #[test]
    fn log_filters_combine_method_status_and_searched_metadata() {
        let mut config = RuntimeConfig::from_settings(&FileShareSettings::default());
        config.shares.push(model::Share {
            id: "docs".into(),
            name: "项目资料".into(),
            path: std::path::PathBuf::from("unused"),
            kind: SharedPathKind::Directory,
            upload_enabled: false,
            enabled: true,
        });
        let value = entry();
        assert!(log_matches(&value, &config, "GET", "404", "项目资料"));
        assert!(log_matches(
            &value,
            &config,
            "get",
            " 404 ",
            "fixture agent"
        ));
        assert!(!log_matches(&value, &config, "POST", "404", "项目资料"));
        assert!(!log_matches(&value, &config, "GET", "405", "项目资料"));
        assert!(!log_matches(&value, &config, "GET", "404", "不存在"));
        assert!(log_matches(&value, &config, "", "", "年度报告"));
        assert!(log_matches(&value, &config, "*", "*", "年度报告"));

        let mut custom = entry();
        custom.method = "PROPFIND".into();
        custom.status = 418;
        assert!(log_matches(&custom, &config, "propfind", "418", ""));
        assert!(!log_matches(&custom, &config, "GET", "418", ""));
        assert!(!log_matches(&custom, &config, "PROPFIND", "404", ""));

        let mut encoded = entry();
        encoded.target =
            "/view/docs/%E5%B9%B4%E5%BA%A6%E6%8A%A5%E5%91%8A.pdf?name=%E6%9C%80%E7%BB%88".into();
        assert!(log_matches(&encoded, &config, "", "", "年度报告"));
        assert_eq!(
            display_url(&encoded.target),
            "/view/docs/年度报告.pdf?name=最终"
        );
        assert_eq!(
            display_url(
                "/api/page?path=%2Fview%2Fdocs%2F%25E9%25A1%25B9%25E7%259B%25AE%25E8%25B5%2584%25E6%2596%2599%2F%3Fq%3Dalpha%2Breport"
            ),
            "/api/page?path=/view/docs/项目资料/?q=alpha report"
        );
        assert_eq!(
            display_url("/view/docs/%E6%8A%A5%E5%91%8A%20%E4%B8%80.txt?q=alpha+report"),
            "/view/docs/报告 一.txt?q=alpha report"
        );
        assert_eq!(
            display_url("/view/docs/100%2520.txt"),
            "/view/docs/100%20.txt"
        );
        assert_eq!(
            display_url("/api/page?path=%2Fview%2Fdocs%2F100%252520.txt"),
            "/api/page?path=/view/docs/100%20.txt"
        );
    }
}
