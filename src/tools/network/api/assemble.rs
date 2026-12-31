use super::model::*;
use base64::Engine;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use reqwest::{
    Method, Url,
    header::{HeaderName, HeaderValue},
};
use std::{fs::File, io::Read, path::Path};

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn component(value: &str) -> String {
    utf8_percent_encode(value, COMPONENT).to_string()
}

pub fn parse_url(text: &str) -> Result<(String, Vec<Pair>)> {
    let text = text.split('#').next().unwrap_or(text);
    let Some((base, query)) = text.split_once('?') else {
        return Ok((text.to_string(), Vec::new()));
    };
    if query.is_empty() {
        return Ok((base.to_string(), Vec::new()));
    }
    let rows = query
        .split('&')
        .enumerate()
        .map(|(index, value)| {
            let (name, value, has_equals) = match value.split_once('=') {
                Some((name, value)) => (name, value, true),
                None => (value, "", false),
            };
            let decode = |text: &str| {
                percent_decode_str(text)
                    .decode_utf8()
                    .map(|value| value.into_owned())
                    .map_err(|_| {
                        ApiError::new("url", "api.params", "api.error_query_utf8")
                            .with("row", index + 1)
                    })
            };
            Ok(Pair {
                name: decode(name)?,
                value: decode(value)?,
                has_equals,
                ..Pair::default()
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((base.to_string(), rows))
}

pub fn merge_query(existing: Vec<Pair>, parsed: Vec<Pair>) -> Vec<Pair> {
    let mut parsed = parsed.into_iter();
    let mut merged = Vec::with_capacity(existing.len());
    for row in existing {
        if row.enabled {
            if let Some(next) = parsed.next() {
                merged.push(next);
            }
        } else {
            merged.push(row);
        }
    }
    merged.extend(parsed);
    merged
}

pub fn query_url(url: &str, rows: &[Pair]) -> String {
    let base = url.split('#').next().unwrap_or(url);
    let base = base.split('?').next().unwrap_or(base);
    let query = rows
        .iter()
        .filter(|row| row.enabled)
        .map(|row| {
            let name = component(&row.name);
            if row.has_equals {
                format!("{name}={}", component(&row.value))
            } else {
                name
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    if query.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{query}")
    }
}

pub fn validate_url(text: &str, auto_codec: bool) -> Result<Url> {
    if text.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(ApiError::new("url", "URL", "api.error_url_control"));
    }
    if text.contains('\\') {
        return Err(ApiError::new("url", "URL", "api.error_url_backslash"));
    }
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'%'
            && (index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit())
        {
            return Err(
                ApiError::new("url", "URL", "api.error_url_percent").with("index", index + 1)
            );
        }
    }
    if !auto_codec && (bytes.iter().any(|byte| *byte == b' ' || *byte >= 128)) {
        return Err(ApiError::new("url", "URL", "api.error_url_unencoded"));
    }
    let mut url =
        Url::parse(text).map_err(|_| ApiError::new("url", "URL", "api.error_url_invalid"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ApiError::new("url", "URL", "api.error_url_host"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ApiError::new("url", "URL", "api.error_url_credentials"));
    }
    url.set_fragment(None);
    Ok(url)
}

pub(super) fn sensitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("token")
        || name.contains("secret")
        || name.contains("password")
        || name.contains("api-key")
        || name.contains("api_key")
        || name.contains("apikey")
        || matches!(
            name.as_str(),
            "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
        )
}

fn pair_header(row: &Pair) -> Result<EffectiveHeader> {
    HeaderName::from_bytes(row.name.as_bytes())
        .map_err(|_| ApiError::new("header", &row.name, "api.error_header_name"))?;
    HeaderValue::from_str(&row.value)
        .map_err(|_| ApiError::new("header", &row.name, "api.error_header_value_chars"))?;
    Ok(EffectiveHeader {
        name: row.name.clone(),
        value: row.value.clone(),
        sensitive: sensitive(&row.name),
    })
}

fn add_header(headers: &mut Vec<EffectiveHeader>, name: &str, value: String, sensitive: bool) {
    if !headers
        .iter()
        .any(|header| header.name.eq_ignore_ascii_case(name))
    {
        headers.push(EffectiveHeader {
            name: name.into(),
            value,
            sensitive,
        });
    }
}

pub fn prepare(request: &Request, check: &impl Fn() -> Result<()>) -> Result<Prepared> {
    check()?;
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| ApiError::new("method", "api.method", "api.error_method_missing"))?;
    if method == Method::CONNECT {
        return Err(ApiError::new(
            "method",
            "api.method",
            "api.error_method_connect",
        ));
    }
    let settings = &request.settings;
    if !(1..=3_600_000).contains(&settings.timeout_ms) {
        return Err(
            ApiError::new("settings", "api.total_timeout", "api.error_timeout_range")
                .with("min", 1)
                .with("max", 3_600_000),
        );
    }
    if [settings.request_limit, settings.response_limit]
        .iter()
        .any(|limit| *limit == 0 || *limit > 512 * MIB)
    {
        return Err(
            ApiError::new("settings", "api.request_limit", "api.error_limit_range")
                .with("min", 1)
                .with("max", 512),
        );
    }

    let mut headers = Vec::new();
    for row in request.headers.iter().filter(|row| row.enabled) {
        headers.push(pair_header(row)?);
    }
    let mut query = request.query.clone();
    match &request.auth {
        Auth::None => {}
        Auth::Basic { username, password } => add_header(
            &mut headers,
            "Authorization",
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"))
            ),
            true,
        ),
        Auth::Bearer { token } => add_header(
            &mut headers,
            "Authorization",
            format!("Bearer {token}"),
            true,
        ),
        Auth::ApiKey {
            name,
            value,
            query: true,
        } => {
            if !query.iter().any(|row| row.enabled && row.name == *name) {
                query.push(Pair::new(name, value));
            }
        }
        Auth::ApiKey {
            name,
            value,
            query: false,
        } => {
            add_header(&mut headers, name, value.clone(), true);
            for header in &mut headers {
                if header.name.eq_ignore_ascii_case(name) {
                    header.sensitive = true;
                }
            }
        }
    }

    let (body, content_type) = serialize_body(&request.body, settings.request_limit, check)?;
    if body.len() as u64 > settings.request_limit {
        return Err(ApiError::new(
            "limit",
            "api.request_limit",
            "api.error_body_limit",
        ));
    }
    if let Some(content_type) = &content_type {
        if content_type.starts_with("multipart/")
            && headers
                .iter()
                .any(|header| header.name.eq_ignore_ascii_case("content-type"))
        {
            return Err(ApiError::new(
                "body",
                "Content-Type",
                "api.error_multipart_content_type",
            ));
        }
        add_header(&mut headers, "Content-Type", content_type.clone(), false);
    }

    for header in &headers {
        if matches!(
            header.name.to_ascii_lowercase().as_str(),
            "host" | "transfer-encoding" | "content-length" | "proxy-authorization"
        ) {
            return Err(ApiError::new(
                "header",
                &header.name,
                "api.error_header_protocol",
            ));
        }
        HeaderName::from_bytes(header.name.as_bytes())
            .map_err(|_| ApiError::new("header", &header.name, "api.error_header_name"))?;
        HeaderValue::from_str(&header.value)
            .map_err(|_| ApiError::new("header", &header.name, "api.error_header_value_invalid"))?;
    }

    let url = query_url(&request.url, &query);
    let url = validate_url(&url, settings.auto_codec)?;
    check()?;
    Ok(Prepared {
        method: method.to_string(),
        url: url.to_string(),
        headers,
        body: body.into(),
        settings: settings.clone(),
    })
}

fn read_limited(path: &Path, limit: u64, check: &impl Fn() -> Result<()>) -> Result<Vec<u8>> {
    check()?;
    let metadata = std::fs::metadata(path).map_err(|_| {
        ApiError::new(
            "attachment",
            "api.error_file",
            "api.error_attachment_unavailable",
        )
    })?;
    if !metadata.is_file() {
        return Err(ApiError::new(
            "attachment",
            "api.error_file",
            "api.error_attachment_not_file",
        ));
    }
    if metadata.len() > limit {
        return Err(ApiError::new(
            "limit",
            "api.request_limit",
            "api.error_body_limit",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(4 * MIB) as usize);
    let read_error = |_| ApiError::new("attachment", "api.error_file", "api.error_attachment_read");
    let mut file = File::open(path).map_err(read_error)?.take(limit + 1);
    let mut buffer = [0; 32 * 1024];
    loop {
        check()?;
        let count = file.read(&mut buffer).map_err(read_error)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    if bytes.len() as u64 > limit {
        return Err(ApiError::new(
            "limit",
            "api.request_limit",
            "api.error_body_limit",
        ));
    }
    Ok(bytes)
}

fn escape_part(value: &str) -> String {
    value
        .replace(['\r', '\n'], "_")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn serialize_body(
    body: &Body,
    limit: u64,
    check: &impl Fn() -> Result<()>,
) -> Result<(Vec<u8>, Option<String>)> {
    match body {
        Body::None => Ok((Vec::new(), None)),
        Body::Raw { text } if text.len() as u64 > limit => Err(ApiError::new(
            "limit",
            "api.request_limit",
            "api.error_body_limit",
        )),
        Body::Raw { text } => Ok((text.as_bytes().to_vec(), None)),
        Body::Form { fields } => {
            let mut url = Url::parse("http://localhost").expect("constant URL");
            {
                for row in fields.iter().filter(|row| row.enabled) {
                    check()?;
                    url.query_pairs_mut().append_pair(&row.name, &row.value);
                    if url.query().unwrap_or_default().len() as u64 > limit {
                        return Err(ApiError::new(
                            "limit",
                            "api.request_limit",
                            "api.error_body_limit",
                        ));
                    }
                }
            }
            Ok((
                url.query().unwrap_or_default().as_bytes().to_vec(),
                Some("application/x-www-form-urlencoded".into()),
            ))
        }
        Body::Binary { file } => {
            let path = file
                .as_deref()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| {
                    ApiError::new(
                        "attachment",
                        "api.error_file",
                        "api.error_attachment_select",
                    )
                })?;
            Ok((
                read_limited(Path::new(path), limit, check)?,
                Some("application/octet-stream".into()),
            ))
        }
        Body::Multipart { fields } => {
            let boundary = format!("casurea-{}", id());
            let mut output = Vec::new();
            for row in fields.iter().filter(|row| row.enabled) {
                check()?;
                let name = escape_part(&row.name);
                output.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                if let Some(path) = &row.file {
                    let path = Path::new(path);
                    let filename = escape_part(
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("file"),
                    );
                    output.extend_from_slice(
                        format!(
                            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                        )
                        .as_bytes(),
                    );
                    let bytes =
                        read_limited(path, limit.saturating_sub(output.len() as u64 + 2), check)?;
                    output.extend_from_slice(&bytes);
                    output.extend_from_slice(b"\r\n");
                } else {
                    output.extend_from_slice(
                        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n")
                            .as_bytes(),
                    );
                    output.extend_from_slice(row.value.as_bytes());
                    output.extend_from_slice(b"\r\n");
                }
                if output.len() as u64 > limit {
                    return Err(ApiError::new(
                        "limit",
                        "api.request_limit",
                        "api.error_body_limit",
                    ));
                }
            }
            output.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
            if output.len() as u64 > limit {
                return Err(ApiError::new(
                    "limit",
                    "api.request_limit",
                    "api.error_body_limit",
                ));
            }
            Ok((
                output,
                Some(format!("multipart/form-data; boundary={boundary}")),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::path_service::test_dir;

    #[test]
    fn manual_api_key_duplicates_keep_values_and_sensitivity() {
        let request = Request {
            url: "http://example.invalid".into(),
            headers: vec![Pair::new("X-Custom", "one"), Pair::new("x-custom", "two")],
            auth: Auth::ApiKey {
                name: "X-Custom".into(),
                value: "unused".into(),
                query: false,
            },
            ..Request::default()
        };
        let prepared = prepare(&request, &|| Ok(())).unwrap();
        assert!(prepared.headers.iter().all(|header| header.sensitive));
        assert_eq!(
            prepared
                .headers
                .iter()
                .map(|header| header.value.as_str())
                .collect::<Vec<_>>(),
            ["one", "two"]
        );
    }

    #[test]
    fn attachment_read_can_cancel_between_chunks() {
        let dir = test_dir();
        let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        file.as_file().set_len(MIB).unwrap();
        let checks = std::cell::Cell::new(0);
        let error = read_limited(file.path(), MIB, &|| {
            checks.set(checks.get() + 1);
            if checks.get() == 4 {
                return Err(ApiError::new(
                    "cancelled",
                    "api.request",
                    "api.error_cancelled",
                ));
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.code, "cancelled");
    }

    #[test]
    fn visible_defaults_and_literal_values_are_sent_without_expansion() {
        let mut request = Request {
            url: "http://example.invalid/{{name}}".into(),
            headers: Vec::new(),
            auth: Auth::Bearer {
                token: "{{token}}".into(),
            },
            ..Request::default()
        };
        request.headers.extend([
            Pair::new("Accept", "application/json"),
            Pair::new("X-Literal", "{{value}}"),
        ]);
        let prepared = prepare(&request, &|| Ok(())).unwrap();
        assert!(prepared.url.contains("%7B%7Bname%7D%7D"));
        assert!(
            prepared
                .headers
                .iter()
                .any(|header| header.name == "Authorization" && header.value == "Bearer {{token}}")
        );
        assert!(
            prepared
                .headers
                .iter()
                .any(|header| header.name == "X-Literal" && header.value == "{{value}}")
        );
        assert_eq!(
            prepared
                .headers
                .iter()
                .find(|header| header.name == "Accept")
                .unwrap()
                .value,
            "application/json"
        );
    }

    #[test]
    fn raw_is_utf8_and_moved_files_fail_without_copying() {
        let request = Request {
            url: "http://example.invalid".into(),
            body: Body::Raw {
                text: "中文".into(),
            },
            ..Request::default()
        };
        assert_eq!(
            &prepare(&request, &|| Ok(())).unwrap().body[..],
            "中文".as_bytes()
        );
        let limited = Request {
            settings: Settings {
                request_limit: 3,
                ..Settings::default()
            },
            ..request.clone()
        };
        assert_eq!(prepare(&limited, &|| Ok(())).unwrap_err().code, "limit");
        let request = Request {
            url: "http://example.invalid".into(),
            body: Body::Binary {
                file: Some("definitely-missing-api-file.bin".into()),
            },
            ..Request::default()
        };
        assert_eq!(
            prepare(&request, &|| Ok(())).unwrap_err().code,
            "attachment"
        );
    }

    #[test]
    fn form_multipart_and_api_key_query_are_assembled_from_literal_values() {
        let directory = test_dir();
        let source = directory.path().join("payload.bin");
        std::fs::write(&source, [0, 1, 2, 255]).unwrap();
        let request = Request {
            url: "http://example.invalid/upload".into(),
            auth: Auth::ApiKey {
                name: "key".into(),
                value: "a b".into(),
                query: true,
            },
            body: Body::Multipart {
                fields: vec![
                    Pair::new("field", "中文"),
                    Pair {
                        file: Some(source.to_string_lossy().into_owned()),
                        ..Pair::new("file", "")
                    },
                ],
            },
            ..Request::default()
        };
        let prepared = prepare(&request, &|| Ok(())).unwrap();
        assert!(prepared.url.contains("key=a%20b"));
        assert!(
            prepared
                .headers
                .iter()
                .any(|header| header.name == "Content-Type"
                    && header.value.starts_with("multipart/form-data; boundary="))
        );
        assert!(
            prepared
                .body
                .windows("中文".len())
                .any(|part| part == "中文".as_bytes())
        );
        assert!(prepared.body.windows(4).any(|part| part == [0, 1, 2, 255]));

        let form = Request {
            url: "http://example.invalid".into(),
            body: Body::Form {
                fields: vec![Pair::new("name", "a b+c")],
            },
            ..Request::default()
        };
        assert_eq!(
            &prepare(&form, &|| Ok(())).unwrap().body[..],
            b"name=a+b%2Bc"
        );
    }
}
