use crate::vendor::ruby_string::is_blank;
use crate::vendor::xml;
use serde_json::Value;

pub const ACTIVITYPUB_READY_TYPE: [&str; 2] = [
    "application/activity+json",
    "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebfingerError;

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    json: Value,
}

fn ruby_blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::String(s) => is_blank(s),
        Value::Number(_) => false,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

fn is_self_ap_link(link: &Value) -> bool {
    let obj = match link.as_object() {
        Some(o) => o,
        None => return false,
    };
    obj.get("rel") == Some(&Value::String("self".to_string()))
        && obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| ACTIVITYPUB_READY_TYPE.contains(&t))
}

impl Response {
    pub fn parse(body: &str) -> Result<Response, WebfingerError> {
        let json: Value = serde_json::from_str(body).map_err(|_| WebfingerError)?;
        let obj = json.as_object().ok_or(WebfingerError)?;

        let links: &[Value] = match obj.get("links") {
            None => &[],
            Some(Value::Array(a)) => a,
            Some(_) => return Err(WebfingerError),
        };
        for link in links {
            if !matches!(link, Value::Object(_) | Value::String(_)) {
                return Err(WebfingerError);
            }
        }

        if ruby_blank(obj.get("subject").unwrap_or(&Value::Null)) {
            return Err(WebfingerError);
        }

        let self_link = links
            .iter()
            .find(|l| is_self_ap_link(l))
            .ok_or(WebfingerError)?;
        if !self_link.as_object().unwrap().contains_key("href") {
            return Err(WebfingerError);
        }

        Ok(Response { json })
    }

    pub fn subject(&self) -> &Value {
        self.json.get("subject").unwrap_or(&Value::Null)
    }

    pub fn self_link_href(&self) -> &Value {
        self.json["links"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| is_self_ap_link(l))
            .unwrap()
            .get("href")
            .unwrap()
    }

    pub fn link(&self, rel: &str, attribute: &str) -> Option<&Value> {
        let links = self.json.get("links")?.as_array()?;
        let first = links.iter().find(|l| {
            l.as_object()
                .and_then(|o| o.get("rel"))
                .and_then(Value::as_str)
                == Some(rel)
        })?;
        first.get(attribute)
    }
}

pub fn domain_from_uri(uri: &str) -> Option<&str> {
    let mut parts: Vec<&str> = uri.split('@').collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts.get(1).copied()
}

pub fn standard_url(domain: &str, uri: &str) -> String {
    let scheme = if domain.ends_with(".onion") {
        "http"
    } else {
        "https"
    };
    format!("{scheme}://{domain}/.well-known/webfinger?resource={uri}")
}

pub fn host_meta_url(domain: &str) -> String {
    let scheme = if domain.ends_with(".onion") {
        "http"
    } else {
        "https"
    };
    format!("{scheme}://{domain}/.well-known/host-meta")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    Error(String),
    Gone(String),
    Request(crate::app::lib::request::Error),
}

impl FetchError {
    pub fn message(&self) -> String {
        match self {
            FetchError::Error(message) | FetchError::Gone(message) => message.clone(),
            FetchError::Request(error) => error.message(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub code: u16,
    pub body: String,
}

pub fn host_meta_template(template: Option<&str>, uri: &str) -> Result<String, FetchError> {
    let Some(template) = template else {
        return Err(FetchError::Error(format!(
            "Request for {uri} returned host-meta without link to Webfinger"
        )));
    };
    Ok(template.replace("{uri}", uri))
}

/// The encoding the body's XML declaration names, if it has one.
fn declared_encoding(body: &str) -> Option<String> {
    let rest = body.trim_start().strip_prefix("<?xml")?;
    let declaration = rest.split("?>").next()?;
    let (_, after) = declaration.split_once("encoding")?;
    let value = after
        .trim_start()
        .strip_prefix('=')
        .map(str::trim_start)
        .unwrap_or_default();
    let value = value.trim_start_matches(['"', '\'']);
    Some(
        value
            .split(['"', '\''])
            .next()
            .unwrap_or_default()
            .to_owned(),
    )
}

fn declares_wide_encoding(body: &str) -> bool {
    let name = declared_encoding(body)
        .unwrap_or_default()
        .to_ascii_uppercase();
    name.starts_with("UTF-16")
        || name.starts_with("UTF16")
        || name.starts_with("UTF-32")
        || name.starts_with("UTF32")
}

pub fn url_from_template(body: &str, uri: &str) -> Result<String, FetchError> {
    let invalid = || FetchError::Error(format!("Invalid XML encountered in host-meta for {uri}"));

    if declares_wide_encoding(body) {
        return Err(invalid());
    }

    let text = decode_as_declared(body);
    let document = xml::Document::parse(&text, xml::Mode::Recover).map_err(|_| invalid())?;
    let root = document.root();
    let Some(default_namespace) = root
        .declarations
        .iter()
        .find(|(prefix, _)| prefix.is_empty())
        .map(|(_, uri)| uri.as_str())
    else {
        return Err(invalid());
    };

    // `//xmlns:Link[@rel="lrdd"]`, with `xmlns` bound to the root's default namespace.
    let Some(link) = root.find(&|element| {
        element.local_name() == "Link"
            && element.namespace.as_deref() == Some(default_namespace)
            && element.attribute("rel") == Some("lrdd")
    }) else {
        return Err(FetchError::Error(format!(
            "Request for {uri} returned host-meta without link to Webfinger"
        )));
    };
    // `xmlGetProp` matches the name whatever the attribute's namespace.
    let template = link
        .attributes
        .iter()
        .find(|(name, _)| name.rsplit(':').next() == Some("template"))
        .map(|(_, value)| value.as_str());
    host_meta_template(template, uri)
}

/// The body as libxml2 reads it: in the encoding its XML declaration names, or as UTF-8 when there
/// is none, libxml2 does not know it, or the body is not valid in it (libxml2 then retries as
/// UTF-8). ISO-8859-1 maps each byte to the code point of the same value; ASCII is read as UTF-8,
/// since an ASCII body reads the same and any other makes libxml2 retry.
fn decode_as_declared(body: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;

    let Some(label) = declared_encoding(body) else {
        return Cow::Borrowed(body);
    };
    let label = label.trim().to_ascii_lowercase();
    match label.as_str() {
        "iso-8859-1" | "iso8859-1" | "iso_8859-1" | "iso_8859-1:1987" | "latin1" | "l1"
        | "iso-ir-100" | "cp819" | "ibm819" | "csisolatin1" => {
            Cow::Owned(body.bytes().map(char::from).collect())
        }
        "us-ascii" | "ascii" | "ansi_x3.4-1968" | "iso646-us" | "csascii" => Cow::Borrowed(body),
        _ => match encoding_rs::Encoding::for_label(label.as_bytes()) {
            Some(encoding)
                if encoding != encoding_rs::UTF_8
                    && encoding != encoding_rs::REPLACEMENT
                    && encoding != encoding_rs::X_USER_DEFINED =>
            {
                encoding
                    .decode_without_bom_handling_and_without_replacement(body.as_bytes())
                    .map_or(Cow::Borrowed(body), |text| Cow::Owned(text.into_owned()))
            }
            _ => Cow::Borrowed(body),
        },
    }
}

pub fn body_from_webfinger(
    uri: &str,
    fetched: &Fetched,
    use_fallback: bool,
) -> Result<Option<String>, FetchError> {
    match fetched.code {
        200 => {
            if fetched.body.is_empty() {
                return Err(FetchError::Error(format!(
                    "Request for {uri} returned empty response"
                )));
            }
            Ok(Some(fetched.body.clone()))
        }
        404 if use_fallback => Ok(None),
        410 => Err(FetchError::Gone(format!("{uri} is gone from the server"))),
        code => Err(FetchError::Error(format!(
            "Request for {uri} returned HTTP {code}"
        ))),
    }
}

pub fn body_from_host_meta(uri: &str, fetched: &Fetched) -> Result<(), FetchError> {
    if fetched.code == 200 {
        Ok(())
    } else {
        Err(FetchError::Error(format!(
            "Request for {uri} returned HTTP {}",
            fetched.code
        )))
    }
}

pub fn perform(uri: &str, body: &str) -> Result<Response, FetchError> {
    Response::parse(body)
        .map_err(|WebfingerError| FetchError::Error(format!("Invalid JSON in response for {uri}")))
}

pub const WEBFINGER_ACCEPT: &str = "application/jrd+json, application/json";
pub const HOST_META_ACCEPT: &str = "application/xrd+xml, application/xml, text/xml";

fn fetch_url(
    url: &str,
    accept: &str,
    environment: &crate::app::lib::request::Environment,
) -> Result<Fetched, FetchError> {
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let mut request =
        crate::app::lib::request::PreparedRequest::new("get", url, &date, None, environment)
            .map_err(FetchError::Request)?;
    request.add_headers("Accept", accept);
    let mut response = request.perform(None).map_err(FetchError::Request)?;
    let code = response.code;
    let body = if code == 200 {
        let body = response
            .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
            .map_err(FetchError::Request)?;
        String::from_utf8(body)
            .map_err(|_| FetchError::Error(format!("Invalid UTF-8 in response from {url}")))?
    } else {
        String::new()
    };
    Ok(Fetched { code, body })
}

pub fn fetch_with(
    uri: &str,
    mut get: impl FnMut(&str, &str) -> Result<Fetched, FetchError>,
) -> Result<Response, FetchError> {
    let domain = domain_from_uri(uri)
        .ok_or_else(|| FetchError::Error("Webfinger requested for local account".to_owned()))?;
    let first = get(&standard_url(domain, uri), WEBFINGER_ACCEPT)?;
    let body = match body_from_webfinger(uri, &first, true)? {
        Some(body) => body,
        None => {
            let host_meta = get(&host_meta_url(domain), HOST_META_ACCEPT)?;
            body_from_host_meta(uri, &host_meta)?;
            let target = url_from_template(&host_meta.body, uri)?;
            let fallback = get(&target, WEBFINGER_ACCEPT)?;
            body_from_webfinger(uri, &fallback, false)?.unwrap_or_default()
        }
    };
    perform(uri, &body)
}

pub fn fetch_blocking(
    uri: &str,
    environment: &crate::app::lib::request::Environment,
) -> Result<Response, FetchError> {
    fetch_with(uri, |url, accept| fetch_url(url, accept, environment))
}

pub async fn fetch(
    uri: &str,
    environment: &crate::app::lib::request::Environment,
) -> Result<Response, FetchError> {
    let uri = uri.to_owned();
    let environment = environment.clone();
    crate::app::lib::request::detached(move || fetch_blocking(&uri, &environment)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(v: serde_json::Value) -> String {
        v.to_string()
    }

    fn valid_body(uri: &str) -> String {
        body(serde_json::json!({
            "subject": uri,
            "links": [
                {"rel": "self", "type": "application/activity+json", "href": "https://x/u"},
                {"rel": "http://ostatus.org/schema/1.0/subscribe", "template": "https://x/follow?uri={uri}"}
            ]
        }))
    }

    #[test]
    fn valid_response() {
        let r = Response::parse(&body(serde_json::json!({
            "subject": "acct:a@b",
            "links": [{"rel": "self", "type": "application/activity+json", "href": "https://x/u"}]
        })))
        .unwrap();
        assert_eq!(r.subject(), "acct:a@b");
        assert_eq!(r.self_link_href(), "https://x/u");
    }

    #[test]
    fn fetch_uses_host_meta_only_after_a_404() {
        let uri = "acct:a@example.com";
        let mut requests = Vec::new();
        let response = fetch_with(uri, |url, accept| {
            requests.push((url.to_owned(), accept.to_owned()));
            Ok(match requests.len() {
                1 => Fetched {
                    code: 404,
                    body: String::new(),
                },
                2 => Fetched {
                    code: 200,
                    body: "<XRD xmlns=\"http://docs.oasis-open.org/ns/xri/xrd-1.0\"><Link rel=\"lrdd\" template=\"https://fallback.example/?resource={uri}\"/></XRD>".to_owned(),
                },
                _ => Fetched {
                    code: 200,
                    body: valid_body(uri),
                },
            })
        })
        .unwrap();
        assert_eq!(response.subject(), uri);
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].1, WEBFINGER_ACCEPT);
        assert_eq!(requests[1].1, HOST_META_ACCEPT);
        assert_eq!(
            requests[2].0,
            "https://fallback.example/?resource=acct:a@example.com"
        );
    }

    #[test]
    fn missing_href_is_rejected_not_a_keyerror() {
        assert_eq!(
            Response::parse(&body(serde_json::json!({
                "subject": "s",
                "links": [{"rel": "self", "type": "application/activity+json"}]
            }))),
            Err(WebfingerError)
        );
    }

    #[test]
    fn malformed_shapes_are_rejected_not_crashes() {
        for b in [
            r#"{"subject":"s","links":{"rel":"self"}}"#,
            r#"{"subject":"s","links":[5]}"#,
            r#"{"subject":"s","links":[null]}"#,
            r#"[1,2,3]"#,
            r#"5"#,
            r#"null"#,
        ] {
            assert_eq!(Response::parse(b), Err(WebfingerError), "body: {b}");
        }
    }

    #[test]
    fn onion_uses_http() {
        assert_eq!(
            standard_url("example.onion", "acct:a@example.onion"),
            "http://example.onion/.well-known/webfinger?resource=acct:a@example.onion"
        );
        assert_eq!(
            standard_url("example.com", "acct:a@example.com"),
            "https://example.com/.well-known/webfinger?resource=acct:a@example.com"
        );
    }

    #[test]
    fn domain_is_second_field() {
        assert_eq!(domain_from_uri("acct:a@b"), Some("b"));
        assert_eq!(domain_from_uri("a@b@c"), Some("b"));
        assert_eq!(domain_from_uri("nodomain"), None);
    }
}

#[cfg(test)]
mod fetch_tests {
    use super::*;

    fn fetched(code: u16, body: &str) -> Fetched {
        Fetched {
            code,
            body: body.to_owned(),
        }
    }

    #[test]
    fn a_200_with_a_body_is_used() {
        assert_eq!(
            body_from_webfinger("acct:a@b", &fetched(200, "{}"), true),
            Ok(Some("{}".to_owned()))
        );
    }

    #[test]
    fn an_empty_200_is_rejected() {
        assert_eq!(
            body_from_webfinger("acct:a@b", &fetched(200, ""), true),
            Err(FetchError::Error(
                "Request for acct:a@b returned empty response".into()
            ))
        );
    }

    #[test]
    fn a_404_falls_back_once() {
        assert_eq!(
            body_from_webfinger("acct:a@b", &fetched(404, ""), true),
            Ok(None)
        );
        assert_eq!(
            body_from_webfinger("acct:a@b", &fetched(404, ""), false),
            Err(FetchError::Error(
                "Request for acct:a@b returned HTTP 404".into()
            ))
        );
    }

    #[test]
    fn a_410_is_gone_not_a_generic_error() {
        assert_eq!(
            body_from_webfinger("acct:a@b", &fetched(410, ""), true),
            Err(FetchError::Gone("acct:a@b is gone from the server".into()))
        );
    }

    #[test]
    fn any_other_status_is_an_error() {
        for code in [301, 400, 403, 500, 503] {
            assert_eq!(
                body_from_webfinger("acct:a@b", &fetched(code, ""), true),
                Err(FetchError::Error(format!(
                    "Request for acct:a@b returned HTTP {code}"
                )))
            );
        }
    }

    #[test]
    fn host_meta_requires_a_200_and_a_template() {
        assert_eq!(body_from_host_meta("acct:a@b", &fetched(200, "")), Ok(()));
        assert_eq!(
            body_from_host_meta("acct:a@b", &fetched(404, "")),
            Err(FetchError::Error(
                "Request for acct:a@b returned HTTP 404".into()
            ))
        );
        assert_eq!(
            host_meta_template(None, "acct:a@b"),
            Err(FetchError::Error(
                "Request for acct:a@b returned host-meta without link to Webfinger".into()
            ))
        );
    }

    #[test]
    fn the_template_substitutes_every_occurrence_unencoded() {
        assert_eq!(
            host_meta_template(Some("https://h/wf?r={uri}&a={uri}"), "acct:a b@c").unwrap(),
            "https://h/wf?r=acct:a b@c&a=acct:a b@c"
        );
    }

    #[test]
    fn perform_rejects_a_malformed_body_as_one_error() {
        assert!(matches!(
            perform("acct:a@b", "not json"),
            Err(FetchError::Error(_))
        ));
        assert!(perform(
            "acct:a@b",
            r#"{"subject":"acct:a@b","links":[{"rel":"self","type":"application/activity+json","href":"https://x/u"}]}"#
        )
        .is_ok());
    }
}
