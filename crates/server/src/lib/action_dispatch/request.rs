use std::collections::HashMap;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use indexmap::IndexMap;

use crate::error::AppError;
use crate::vendor::linzer::{ParamValue, RackRequest};

pub const MAX_BUFFERED_BODY: usize = crate::vendor::rack::MAX_BUFFERED_BODY;

pub const DEFAULT_PORT_HTTP: &str = "80";
pub const DEFAULT_PORT_HTTPS: &str = "443";

#[derive(Debug, Clone, Default)]
pub struct RequestEnv {
    pub method: String,
    pub path: String,
    pub route_format: Option<String>,
    pub query_string: String,
    pub rack_env: HashMap<String, String>,
    pub params: IndexMap<String, ParamValue>,
    pub body: Vec<u8>,
}

pub fn cgi_header_name(name: &str) -> String {
    let mut key = String::with_capacity(name.len() + 5);
    key.push_str("HTTP_");
    for byte in name.bytes() {
        key.push(match byte {
            b'-' => '_',
            _ => byte.to_ascii_uppercase() as char,
        });
    }
    key
}

fn env_key(name: &str) -> String {
    match name {
        "content-type" => "CONTENT_TYPE".to_owned(),
        "content-length" => "CONTENT_LENGTH".to_owned(),
        _ => cgi_header_name(name),
    }
}

fn split_host_port(authority: &str) -> (String, Option<String>) {
    if let Some(rest) = authority.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((address, tail)) => (
                format!("[{address}]"),
                tail.strip_prefix(':').map(str::to_owned),
            ),
            None => (authority.to_owned(), None),
        };
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(':') => (host.to_owned(), Some(port.to_owned())),
        _ => (authority.to_owned(), None),
    }
}

pub fn parse_query(query: &str) -> IndexMap<String, ParamValue> {
    let mut params: IndexMap<String, ParamValue> = IndexMap::new();
    for pair in query.split(['&', ';']) {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = match pair.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (pair, None),
        };
        let key = decode_www_form(raw_key);
        let value = raw_value.map(decode_www_form).unwrap_or_default();
        match key.split_once('[') {
            Some((prefix, _)) => {
                params.insert(prefix.to_owned(), ParamValue::Nested);
            }
            None => {
                params.insert(key, ParamValue::Flat(value));
            }
        }
    }
    params
}

fn decode_www_form(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl RequestEnv {
    pub fn mime_negotiation(&self) -> super::mime::Negotiation<'_> {
        super::mime::Negotiation {
            route_format: self.route_format.as_deref(),
            accept: self.header("accept"),
            content_type: self.header("content-type"),
            xhr: super::mime::is_xhr(self.header("x-requested-with")),
            path: &self.path,
        }
    }

    pub fn build(parts: &Parts, body: Vec<u8>, peer: Option<SocketAddr>) -> Self {
        let method = parts.method.as_str().to_owned();
        let uri = parts
            .extensions
            .get::<axum::extract::OriginalUri>()
            .map(|uri| &uri.0)
            .unwrap_or(&parts.uri);
        let path = uri.path().to_owned();
        let route_format = parts
            .extensions
            .get::<crate::config::route_recognition::RouteFormat>()
            .map(|format| format.0.clone());
        let query_string = uri.query().unwrap_or("").to_owned();

        let mut rack_env: HashMap<String, String> = HashMap::new();
        for (name, value) in parts.headers.iter() {
            let Ok(value) = value.to_str() else {
                continue;
            };
            let key = env_key(name.as_str());
            rack_env
                .entry(key)
                .and_modify(|existing| {
                    existing.push_str(", ");
                    existing.push_str(value);
                })
                .or_insert_with(|| value.to_owned());
        }

        let scheme =
            crate::vendor::rack_request::scheme(|key| rack_env.get(key).map(String::as_str))
                .or_else(|| parts.uri.scheme_str().map(str::to_owned))
                .unwrap_or_else(|| "http".to_owned());

        let authority = rack_env
            .get("HTTP_HOST")
            .cloned()
            .or_else(|| parts.uri.host().map(str::to_owned))
            .unwrap_or_default();
        let (server_name, server_port) = split_host_port(&authority);

        rack_env.insert("REQUEST_METHOD".to_owned(), method.clone());
        rack_env.insert("SCRIPT_NAME".to_owned(), String::new());
        rack_env.insert("PATH_INFO".to_owned(), path.clone());
        rack_env.insert("QUERY_STRING".to_owned(), query_string.clone());
        rack_env.insert("SERVER_NAME".to_owned(), server_name);
        rack_env.insert(
            "SERVER_PORT".to_owned(),
            server_port.unwrap_or_else(|| {
                if scheme == "https" {
                    DEFAULT_PORT_HTTPS.to_owned()
                } else {
                    DEFAULT_PORT_HTTP.to_owned()
                }
            }),
        );
        rack_env.insert("rack.url_scheme".to_owned(), scheme);
        rack_env.insert(
            "REMOTE_ADDR".to_owned(),
            peer.map(|addr| addr.ip().to_string()).unwrap_or_default(),
        );

        let params = parse_query(&query_string);
        Self {
            method,
            path,
            route_format,
            query_string,
            params,
            rack_env,
            body,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.rack_env.get(&env_key(name)).map(String::as_str)
    }

    pub fn original_fullpath(&self) -> String {
        if self.query_string.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{}", self.path, self.query_string)
        }
    }

    pub fn action_dispatch_headers(&self) -> HashMap<String, String> {
        crate::app::lib::signed_request::action_dispatch_headers(&self.rack_env)
    }

    pub fn signature_request<'a>(
        &'a self,
        headers: &'a HashMap<String, String>,
        original_fullpath: &'a str,
    ) -> crate::app::lib::signed_request::SignatureRequest<'a> {
        crate::app::lib::signed_request::SignatureRequest {
            method: &self.method,
            original_fullpath,
            path: &self.path,
            headers,
            body: &self.body,
        }
    }

    pub fn rack_request(&self) -> RackRequest {
        RackRequest {
            env: self.rack_env.clone(),
            params: self.params.clone(),
        }
    }

    pub fn remote_ip(&self, env: &crate::config::Env) -> crate::error::AppResult<String> {
        let proxies = super::remote_ip::trusted_proxies_for_env(env)
            .map_err(super::remote_ip::IpSpoofAttackError::into_app_error)?;
        super::remote_ip::calculate_ip(
            self.rack_env
                .get("REMOTE_ADDR")
                .map(String::as_str)
                .unwrap_or_default(),
            &super::remote_ip::Headers {
                client_ip: self.header("client-ip"),
                x_forwarded_for: self.header("x-forwarded-for"),
                forwarded: self.header("forwarded"),
            },
            true,
            &proxies,
        )
        .map_err(super::remote_ip::IpSpoofAttackError::into_app_error)
    }

    pub fn content_length(&self) -> i64 {
        self.rack_env
            .get("CONTENT_LENGTH")
            .map(|value| crate::vendor::ruby_coerce::to_i(value))
            .unwrap_or(0)
    }
}

impl<S: Send + Sync> FromRequest<S> for RequestEnv {
    type Rejection = AppError;

    async fn from_request(request: Request, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0);
        let (parts, body) = request.into_parts();
        let bytes = axum::body::to_bytes(body, MAX_BUFFERED_BODY)
            .await
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
        Ok(RequestEnv::build(&parts, bytes.to_vec(), peer))
    }
}

pub struct HeadersEnv(pub RequestEnv);

impl<S: Send + Sync> FromRequestParts<S> for HeadersEnv {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0);
        Ok(Self(RequestEnv::build(parts, Vec::new(), peer)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request;

    fn parts(uri: &str, headers: &[(&str, &str)]) -> Parts {
        let mut builder = Request::builder().method("POST").uri(uri);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        builder.body(()).expect("request").into_parts().0
    }

    #[test]
    fn the_env_carries_the_cgi_names_rails_reads() {
        let env = RequestEnv::build(
            &parts(
                "/users/alice/inbox?page=true",
                &[
                    ("Host", "local.example"),
                    ("Signature", "keyId=\"k\""),
                    ("Content-Type", "application/activity+json"),
                ],
            ),
            b"{}".to_vec(),
            None,
        );

        assert_eq!(
            env.rack_env.get("PATH_INFO").map(String::as_str),
            Some("/users/alice/inbox")
        );
        assert_eq!(
            env.rack_env.get("QUERY_STRING").map(String::as_str),
            Some("page=true")
        );
        assert_eq!(
            env.rack_env.get("HTTP_SIGNATURE").map(String::as_str),
            Some("keyId=\"k\"")
        );
        assert_eq!(
            env.rack_env.get("CONTENT_TYPE").map(String::as_str),
            Some("application/activity+json")
        );
        assert_eq!(
            env.rack_env.get("SERVER_NAME").map(String::as_str),
            Some("local.example")
        );
        assert_eq!(env.original_fullpath(), "/users/alice/inbox?page=true");
        assert_eq!(env.header("signature"), Some("keyId=\"k\""));
    }

    #[test]
    fn action_dispatch_header_names_are_capitalized_per_segment() {
        let env = RequestEnv::build(
            &parts("/inbox", &[("collection-synchronization", "a=1")]),
            Vec::new(),
            None,
        );
        let headers = env.action_dispatch_headers();
        assert_eq!(
            headers
                .get("Collection-Synchronization")
                .map(String::as_str),
            Some("a=1")
        );
    }

    #[test]
    fn duplicate_headers_join_the_way_the_server_does() {
        let env = RequestEnv::build(
            &parts(
                "/inbox",
                &[
                    ("x-forwarded-for", "1.1.1.1"),
                    ("x-forwarded-for", "2.2.2.2"),
                ],
            ),
            Vec::new(),
            None,
        );
        assert_eq!(env.header("x-forwarded-for"), Some("1.1.1.1, 2.2.2.2"));
    }

    #[test]
    fn query_params_flatten_and_mark_nesting() {
        let params = parse_query("a=1&b[c]=2&d&e=%20x&f=a+b");
        assert_eq!(params.get("a"), Some(&ParamValue::Flat("1".to_owned())));
        assert_eq!(params.get("b"), Some(&ParamValue::Nested));
        assert_eq!(params.get("d"), Some(&ParamValue::Flat(String::new())));
        assert_eq!(params.get("e"), Some(&ParamValue::Flat(" x".to_owned())));
        assert_eq!(params.get("f"), Some(&ParamValue::Flat("a b".to_owned())));
    }

    #[test]
    fn the_forwarded_scheme_wins_over_the_uri() {
        let env = RequestEnv::build(
            &parts("/inbox", &[("x-forwarded-proto", "https")]),
            Vec::new(),
            None,
        );
        assert_eq!(
            env.rack_env.get("rack.url_scheme").map(String::as_str),
            Some("https")
        );
        assert_eq!(
            env.rack_env.get("SERVER_PORT").map(String::as_str),
            Some("443")
        );
    }
}
