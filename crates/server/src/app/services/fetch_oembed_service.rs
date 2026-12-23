use crate::vendor::addressable_uri::Uri;
use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Xml,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Json => "json",
            Format::Xml => "xml",
        }
    }
}

const JSON_TYPES: [&str; 2] = ["application/json+oembed", "text/json+oembed"];
const XML_TYPES: [&str; 1] = ["text/xml+oembed"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub endpoint: Option<String>,
    pub format: Option<Format>,
}

pub fn discover_endpoint(url: &str, html: Option<&str>, format_opt: Option<Format>) -> Discovery {
    let Some(html) = html else {
        return Discovery {
            endpoint: None,
            format: None,
        };
    };

    let mut format = format_opt;
    let mut endpoint: Option<String> = None;
    let document = crate::vendor::html_parse::parse_document(html);

    if format.is_none() || format == Some(Format::Json) {
        if endpoint.is_none() {
            endpoint = first_link_href(&document, &JSON_TYPES);
        }
        if endpoint.is_some() {
            format = format.or(Some(Format::Json));
        }
    }

    if format.is_none() || format == Some(Format::Xml) {
        if endpoint.is_none() {
            endpoint = first_link_href(&document, &XML_TYPES);
        }
        if endpoint.is_some() {
            format = format.or(Some(Format::Xml));
        }
    }

    match endpoint {
        None => Discovery {
            endpoint: None,
            format,
        },
        Some(ref ep) if is_blank(ep) => Discovery { endpoint, format },
        Some(ep) => Discovery {
            endpoint: resolve_absolute(url, &ep),
            format,
        },
    }
}

fn first_link_href(document: &scraper::Html, types: &[&str]) -> Option<String> {
    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_element())
        .find(|element| {
            element.name() == "link" && element.attr("type").is_some_and(|t| types.contains(&t))
        })
        .and_then(|element| element.attr("href").map(str::to_owned))
}

fn resolve_absolute(url: &str, endpoint: &str) -> Option<String> {
    let base = Uri::parse_str(url).ok()?;
    let reference = Uri::parse_str(endpoint).ok()?;
    let mut absolute = base.join(&reference).ok()?;
    if base.scheme() == Some("https") {
        absolute.set_scheme("https").ok()?;
    }
    Some(absolute.to_s())
}

pub fn is_valid(oembed: &Value) -> bool {
    crate::app::helpers::json_ld_helper::present(oembed)
        && crate::app::lib::link_details_extractor::ruby_to_s(
            oembed.get("version").unwrap_or(&Value::Null),
        ) == "1.0"
        && crate::app::helpers::json_ld_helper::present(oembed.get("type").unwrap_or(&Value::Null))
}

pub const ENDPOINT_CACHE_EXPIRES_IN_SECONDS: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError;

pub fn parse_for_format(body: &str, format: Format) -> Result<Option<Value>, ParseError> {
    match format {
        Format::Json => match serde_json::from_str::<Value>(body) {
            Ok(value) => Ok(Some(value)),
            Err(_) => Err(ParseError),
        },
        Format::Xml => {
            let loaded =
                crate::vendor::ox_load::load_hash_no_attrs(body).map_err(|_| ParseError)?;
            Ok(loaded.and_then(|value| value.get("oembed").cloned()))
        }
    }
}

fn url_regex_matches(endpoint: &str) -> Vec<(usize, usize)> {
    let bytes = endpoint.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0usize;

    while index < bytes.len() {
        if bytes[index] != b'=' {
            index += 1;
            continue;
        }
        let rest = &endpoint[index + 1..];
        let lower = rest.to_ascii_lowercase();
        let scheme_len = if lower.starts_with("https") {
            5
        } else if lower.starts_with("http") {
            4
        } else {
            index += 1;
            continue;
        };
        let after_scheme = &lower[scheme_len..];
        let colon_len = if after_scheme.starts_with("%3a") {
            3
        } else if after_scheme.starts_with(':') {
            1
        } else {
            index += 1;
            continue;
        };
        let after_colon = &after_scheme[colon_len..];
        let slash_len = if after_colon.starts_with("//") {
            2
        } else if after_colon.starts_with("%2f%2f") {
            6
        } else {
            index += 1;
            continue;
        };
        let tail_start = index + 1 + scheme_len + colon_len + slash_len;
        let tail_len = endpoint[tail_start..]
            .find('&')
            .unwrap_or(endpoint.len() - tail_start);
        spans.push((index, tail_start + tail_len));
        index = tail_start + tail_len;
    }

    spans
}

pub fn endpoint_template(endpoint: &str) -> Option<String> {
    let spans = url_regex_matches(endpoint);
    if spans.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(endpoint.len());
    let mut cursor = 0usize;
    for (start, end) in spans {
        out.push_str(&endpoint[cursor..start]);
        out.push_str("={url}");
        cursor = end;
    }
    out.push_str(&endpoint[cursor..]);
    Some(out)
}

pub fn cache_key(url: &str) -> Option<String> {
    let parsed = Uri::parse_str(url).ok()?;
    let host = parsed.normalized_host()?;
    Some(format!("oembed_endpoint:{host}"))
}

/// `parse_cached_endpoint!`. `Addressable::URI::InvalidURIError` from parsing the expansion is
/// rescued by `FetchLinkCardService`; an invalid template is not.
pub fn parse_cached_endpoint(
    cached_endpoint: Option<&str>,
    cached_format: Option<Format>,
    url: &str,
) -> crate::error::AppResult<Option<(String, Format)>> {
    use crate::vendor::addressable_template::{expand, Error};

    let (Some(endpoint), Some(format)) = (cached_endpoint, cached_format) else {
        return Ok(None);
    };
    match expand(endpoint, "url", url) {
        Ok(endpoint_url) => Ok(Some((endpoint_url, format))),
        Err(Error::Uri(error)) => Err(error.into()),
        Err(error) => Err(crate::error::AppError::Internal(error.to_string())),
    }
}

pub async fn cache_endpoint(
    redis: &mut redis::aio::ConnectionManager,
    url: &str,
    endpoint: &str,
    format: Format,
) -> crate::error::AppResult<bool> {
    let Some(template) = endpoint_template(endpoint) else {
        return Ok(false);
    };
    let Some(key) = cache_key(url) else {
        return Ok(false);
    };
    let payload = serde_json::json!({
        "endpoint": template,
        "format": format.as_str(),
    });
    crate::config::cache::write_with_expiry(
        redis,
        &key,
        &payload,
        Some(ENDPOINT_CACHE_EXPIRES_IN_SECONDS),
    )
    .await?;
    Ok(true)
}

pub struct CallOptions<'a> {
    pub html: Option<&'a str>,
    pub cached_endpoint: Option<&'a str>,
    pub cached_format: Option<Format>,
    pub format: Option<Format>,
}

pub struct Fetched {
    pub endpoint_url: String,
    pub oembed: Value,
}

pub async fn call(
    redis: &mut redis::aio::ConnectionManager,
    url: &str,
    options: &CallOptions<'_>,
    date: &str,
    environment: &crate::app::lib::request::Environment,
) -> crate::error::AppResult<Option<Fetched>> {
    let (endpoint_url, format) = if options.cached_endpoint.is_some() {
        match parse_cached_endpoint(options.cached_endpoint, options.cached_format, url)? {
            Some(pair) => pair,
            None => return Ok(None),
        }
    } else {
        let discovery = discover_endpoint(url, options.html, options.format);
        let (Some(endpoint), Some(format)) = (discovery.endpoint, discovery.format) else {
            return Ok(None);
        };
        cache_endpoint(redis, url, &endpoint, format).await?;
        (endpoint, format)
    };

    if is_blank(&endpoint_url) {
        return Ok(None);
    }

    let body = {
        let url = endpoint_url.clone();
        let date = date.to_owned();
        let environment = environment.clone();
        crate::app::lib::request::detached(move || get_body(&url, &date, &environment)).await
    };
    let Some(body) = body else {
        return Ok(None);
    };
    if is_blank(&body) {
        return Ok(None);
    }

    let Ok(Some(parsed)) = parse_for_format(&body, format) else {
        return Ok(None);
    };
    if !is_valid(&parsed) {
        return Ok(None);
    }

    Ok(Some(Fetched {
        endpoint_url,
        oembed: parsed,
    }))
}

fn get_body(
    url: &str,
    date: &str,
    environment: &crate::app::lib::request::Environment,
) -> Option<String> {
    let request =
        crate::app::lib::request::PreparedRequest::new("get", url, date, None, environment).ok()?;
    let mut response = request.perform(None).ok()?;
    if response.code != 200 {
        return None;
    }
    let bytes = response
        .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn discovers_json_link_and_resolves_relative_endpoint() {
        let html = r#"<head><link type="application/json+oembed" href="/oembed?url=x"></head>"#;
        let d = discover_endpoint("https://provider.example.com/watch", Some(html), None);
        assert_eq!(d.format, Some(Format::Json));
        assert_eq!(
            d.endpoint.as_deref(),
            Some("https://provider.example.com/oembed?url=x")
        );
    }

    #[test]
    fn json_precedes_xml_when_both_present() {
        let html = r#"
            <link type="text/xml+oembed" href="/x.xml">
            <link type="application/json+oembed" href="/x.json">
        "#;
        let d = discover_endpoint("https://p.example.com/", Some(html), None);
        assert_eq!(d.format, Some(Format::Json));
        assert_eq!(d.endpoint.as_deref(), Some("https://p.example.com/x.json"));
    }

    #[test]
    fn pinned_xml_format_skips_json_links() {
        let html = r#"
            <link type="application/json+oembed" href="/x.json">
            <link type="text/xml+oembed" href="/x.xml">
        "#;
        let d = discover_endpoint("https://p.example.com/", Some(html), Some(Format::Xml));
        assert_eq!(d.format, Some(Format::Xml));
        assert_eq!(d.endpoint.as_deref(), Some("https://p.example.com/x.xml"));
    }

    #[test]
    fn http_endpoint_on_https_page_is_upgraded() {
        let html = r#"<link type="application/json+oembed" href="http://cdn.example.com/oembed">"#;
        let d = discover_endpoint("https://p.example.com/", Some(html), None);
        assert_eq!(
            d.endpoint.as_deref(),
            Some("https://cdn.example.com/oembed")
        );
    }

    #[test]
    fn http_endpoint_on_http_page_is_left_alone() {
        let html = r#"<link type="application/json+oembed" href="http://cdn.example.com/oembed">"#;
        let d = discover_endpoint("http://p.example.com/", Some(html), None);
        assert_eq!(d.endpoint.as_deref(), Some("http://cdn.example.com/oembed"));
    }

    #[test]
    fn no_link_yields_no_endpoint_or_format() {
        let d = discover_endpoint("https://p.example.com/", Some("<p>nothing</p>"), None);
        assert_eq!(
            d,
            Discovery {
                endpoint: None,
                format: None
            }
        );
    }

    #[test]
    fn missing_html_is_empty_discovery() {
        assert_eq!(
            discover_endpoint("https://p.example.com/", None, Some(Format::Json)),
            Discovery {
                endpoint: None,
                format: None
            }
        );
    }

    #[test]
    fn validate_accepts_version_one_with_type() {
        assert!(is_valid(&json!({"version": "1.0", "type": "video"})));
        assert!(is_valid(&json!({"version": 1.0, "type": "photo"})));
    }

    #[test]
    fn validate_rejects_bad_version_or_missing_type() {
        assert!(!is_valid(&json!({"version": 1, "type": "video"})));
        assert!(!is_valid(&json!({"version": "2.0", "type": "video"})));
        assert!(!is_valid(&json!({"version": "1.0"})));
        assert!(!is_valid(&json!({"version": "1.0", "type": ""})));
        assert!(!is_valid(&json!({})));
    }
}
