use super::routes::{MAX_LINES, Routes, number};
use crate::{services::jobs::Token, tools::Issue};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize)]
struct Response<T> {
    status: String,
    data: T,
}

#[derive(Deserialize)]
struct Announcements {
    resource: Resource,
    #[serde(deserialize_with = "bounded_prefixes")]
    prefixes: Vec<Prefix>,
}

fn bounded_prefixes<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Prefix>, D::Error> {
    struct PrefixList;

    impl<'de> serde::de::Visitor<'de> for PrefixList {
        type Value = Vec<Prefix>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("RIPEstat 前缀数组")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut prefixes = Vec::new();
            while let Some(prefix) = seq.next_element()? {
                prefixes.push(prefix);
                if prefixes.len() > MAX_LINES {
                    while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                    break;
                }
            }
            Ok(prefixes)
        }
    }

    input.deserialize_seq(PrefixList)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Resource {
    Id(u32),
    Text(String),
}

impl Resource {
    fn matches(&self, id: u32) -> bool {
        match self {
            Self::Id(value) => *value == id,
            Self::Text(text) => number(text) == Some(id),
        }
    }
}

#[derive(Deserialize)]
struct Prefix {
    prefix: String,
}

#[derive(Deserialize)]
struct Overview {
    resource: Resource,
    holder: Option<String>,
}

fn decode<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Issue> {
    let payload =
        serde_json::from_slice::<Response<T>>(body).map_err(|_| Issue::new("asn.response"))?;
    if payload.status != "ok" {
        return Err(Issue::new("asn.response"));
    }
    Ok(payload.data)
}

fn parse(id: u32, body: &[u8], overview: Option<&[u8]>) -> Result<Routes, Issue> {
    let data: Announcements = decode(body)?;
    if !data.resource.matches(id) {
        return Err(Issue::new("asn.response"));
    }
    if data.prefixes.len() > MAX_LINES {
        return Err(Issue::new("asn.oversize"));
    }
    let holder = overview
        .and_then(|bytes| decode::<Overview>(bytes).ok())
        .filter(|info| info.resource.matches(id))
        .and_then(|info| info.holder)
        .unwrap_or_default();
    Routes::announced(
        id,
        holder,
        data.prefixes.into_iter().map(|item| item.prefix),
    )
}

fn transport(error: reqwest::Error) -> Issue {
    Issue::new(if error.is_timeout() {
        "asn.timeout"
    } else {
        "asn.unavailable"
    })
}

async fn fetch(client: &Client, endpoint: &str, id: u32, limit: usize) -> Result<Vec<u8>, Issue> {
    let mut response = client
        .get(format!(
            "https://stat.ripe.net/data/{endpoint}/data.json?resource=AS{id}"
        ))
        .send()
        .await
        .map_err(transport)?;
    if !response.status().is_success() {
        return Err(Issue::new("asn.unavailable"));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if chunk.len() > limit - body.len() {
            return Err(Issue::new("asn.oversize"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub(super) fn query(asn: &str, token: &Token) -> Result<Routes, Issue> {
    let id = number(asn.trim()).ok_or_else(|| Issue::new("asn.bad_asn"))?;
    tokio::runtime::Handle::current().block_on(async {
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(transport)?;
        let mut query = std::pin::pin!(async {
            let body = fetch(&client, "announced-prefixes", id, 16 * 1024 * 1024).await?;
            token.check()?;
            // 说明独立获取，持有人信息缺失或超时仍保留路由结果
            let info = tokio::time::timeout(
                Duration::from_secs(3),
                fetch(&client, "as-overview", id, 128 * 1024),
            )
            .await;
            parse(id, &body, info.ok().and_then(Result::ok).as_deref())
        });
        loop {
            token.check()?;
            if let Ok(result) = tokio::time::timeout(Duration::from_millis(75), &mut query).await {
                return result;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_prefix_allocations_and_rejects_excess_without_truncation() {
        let mut body = String::from(r#"{"status":"ok","data":{"resource":64500,"prefixes":["#);
        body.push_str(&r#"{"prefix":"::1/128"},"#.repeat(MAX_LINES + 1));
        body.push_str(r#"{"prefix":"::2/128"}]}}"#);
        assert_eq!(
            decode::<Announcements>(body.as_bytes())
                .unwrap()
                .prefixes
                .len(),
            MAX_LINES + 1
        );
        assert_eq!(
            parse(64500, body.as_bytes(), None).err().unwrap().key,
            "asn.oversize"
        );
    }

    #[test]
    fn rejects_mismatched_asns_and_preserves_results_without_holder() {
        let body = br#"{"status":"ok","data":{"resource":"64500","prefixes":[{"prefix":"192.0.2.0/24"},{"prefix":"2001:db8::/32"}]}}"#;
        let info = br#"{"status":"ok","data":{"resource":64500,"holder":"Example"}}"#;
        let report = parse(64500, body, Some(info))
            .unwrap()
            .summarize(false, &|| Ok(()))
            .unwrap();
        assert_eq!(report.description, "Example");
        assert_eq!(report.ipv6, "2001:db8::/32");
        assert!(parse(64501, body, None).is_err());
        assert!(parse(64500, b"{}", None).is_err());
        let report = parse(64500, body, None)
            .unwrap()
            .summarize(true, &|| Ok(()))
            .unwrap();
        assert!(report.description.is_empty());
        assert_eq!(report.ipv4, "192.0.2.0/24");
    }
}
