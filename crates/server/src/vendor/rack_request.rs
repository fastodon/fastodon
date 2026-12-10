//! The proxy headers and authorities `Rack::Request::Helpers` reads (rack 3.2.9), under Mastodon's
//! `Rack::Request.forwarded_priority = [:x_forwarded, :forwarded]`
//! (`config/initializers/trusted_proxies.rb`): an `X-Forwarded-*` header wins over `Forwarded`.

use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::vendor::ruby_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForwardedType {
    XForwarded,
    Forwarded,
}

/// `Rack::Request.forwarded_priority`
const FORWARDED_PRIORITY: [ForwardedType; 2] =
    [ForwardedType::XForwarded, ForwardedType::Forwarded];

/// `Rack::Request.x_forwarded_proto_priority` (`[:proto, :scheme]`)
const X_FORWARDED_PROTO_HEADERS: [&str; 2] = ["HTTP_X_FORWARDED_PROTO", "HTTP_X_FORWARDED_SCHEME"];

/// `Rack::Request::ALLOWED_SCHEMES`
fn allowed_scheme(value: &str) -> bool {
    matches!(value, "https" | "http" | "wss" | "ws")
}

/// `split_header`: `value.strip.split(/[, \t]+/)`, which keeps a leading empty field and drops
/// trailing ones.
pub fn split_header(value: Option<&str>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_separator = false;
    for c in ruby_string::strip(value).chars() {
        if matches!(c, ',' | ' ' | '\t') {
            if !in_separator {
                parts.push(std::mem::take(&mut current));
                in_separator = true;
            }
        } else {
            in_separator = false;
            current.push(c);
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    while parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    parts
}

/// `wrap_ipv6`: brackets an IPv6 address a legacy header left bare.
pub fn wrap_ipv6(host: &str) -> String {
    if !host.starts_with('[') && host.matches(':').count() > 1 {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

/// `Rack::Request::Helpers::DEFAULT_PORTS`
pub fn default_port(scheme: Option<&str>) -> Option<i64> {
    match scheme? {
        "http" | "coffee" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// `AUTHORITY`: a bracketed IPv6 address or RFC 3986 reg-name characters, then an optional
/// port.
fn authority_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let h16 = "[0-9A-Fa-f]{1,4}";
        let ipv4 = "[0-9]+\\.[0-9]+\\.[0-9]+\\.[0-9]+";
        let ipv6 = [
            format!("(?:{h16}:){{7}}{h16}"),
            format!("(?:{h16}(?::{h16})*)?::(?:{h16}(?::{h16})*)?"),
            format!("(?:{h16}:){{6,6}}{ipv4}"),
            format!("(?:{h16}(?::{h16})*)?::(?:{h16}:)*{ipv4}"),
            format!("[Ff][Ee]80(?::{h16}){{7}}%[-0-9A-Za-z._~]+"),
            format!(
                "[Ff][Ee]80:(?:(?:{h16}(?::{h16})*)?::(?:{h16}(?::{h16})*)?|:(?:{h16}(?::{h16})*)?)?\
                 :{h16}%[-0-9A-Za-z._~]+"
            ),
        ]
        .join("|");
        Regex::new(&format!(
            "\\A(?<host>\\[(?<address6>{ipv6})\\]|(?<address>[-a-zA-Z0-9._~%!$&'()*+,;=]*?))\
             (?::(?<port>[0-9]+))?\\z"
        ))
        .expect("AUTHORITY is valid")
    })
}

/// The parts `split_authority` returns: the host (brackets kept), the address and the port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    pub host: String,
    pub address: String,
    pub port: Option<i64>,
}

/// `split_authority`: `None` for an authority `AUTHORITY` does not match.
pub fn split_authority(authority: &str) -> Option<Authority> {
    let captures = authority_pattern().captures(authority)?;
    Some(Authority {
        host: captures["host"].to_owned(),
        address: captures
            .name("address6")
            .or_else(|| captures.name("address"))
            .map_or_else(String::new, |address| address.as_str().to_owned()),
        port: captures
            .name("port")
            .map(|port| crate::vendor::ruby_coerce::to_i(port.as_str())),
    })
}

/// Ruby's `\s`.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

/// `sub!(/\A[\s;,]+/, '')`
fn strip_leading_separators(header: &mut String) {
    let kept = header.trim_start_matches(|c| is_space(c) || c == ';' || c == ',');
    let removed = header.len() - kept.len();
    header.drain(..removed);
}

const MAX_PARAMS: usize = 1024;
const MAX_ESCAPES: usize = 1024;

/// `Rack::Utils.forwarded_values`: the `by`, `for`, `host` and `proto` values of a `Forwarded`
/// header, in order. `None` when a parameter is not one of those, or past the parameter or
/// escape limits.
pub fn forwarded_values(forwarded_header: &str) -> Option<IndexMap<&'static str, Vec<String>>> {
    let mut header = forwarded_header.replace('\n', ";");
    strip_leading_separators(&mut header);
    let (mut num_params, mut num_escapes) = (0, 0);
    let mut params: IndexMap<&'static str, Vec<String>> = IndexMap::new();

    while let Some(index) = header.find('=') {
        num_params += 1;
        if num_params > MAX_PARAMS {
            return None;
        }

        let param: String = header.drain(..=index).collect();
        let param = ruby_string::downcase(ruby_string::strip(&param[..index]));
        let param = match param.as_str() {
            "by" => "by",
            "for" => "for",
            "host" => "host",
            "proto" => "proto",
            _ => return None,
        };

        let value = if header.starts_with('"') {
            header.drain(..1);
            let mut value = String::new();
            while let Some(index) = header.find(['"', '\\']) {
                let closing = header.as_bytes()[index] == b'"';
                let segment: String = header.drain(..=index).collect();
                value.push_str(&segment[..index]);
                if closing {
                    break;
                }
                num_escapes += 1;
                if num_escapes > MAX_ESCAPES {
                    return None;
                }
                if let Some(escaped) = header.chars().next() {
                    value.push(escaped);
                    header.drain(..escaped.len_utf8());
                }
            }
            value
        } else {
            let value = match header.find([';', ',']) {
                Some(index) => {
                    let value: String = header.drain(..index).collect();
                    value.trim_end_matches(is_space).to_owned()
                }
                None => {
                    let value = ruby_string::strip(&header).to_owned();
                    header.clear();
                    value
                }
            };
            ruby_string::lstrip(&value).to_owned()
        };

        params.entry(param).or_default().push(value);

        if !header.is_empty() {
            strip_leading_separators(&mut header);
        }
    }

    Some(params)
}

/// `get_http_forwarded(token)`
fn get_http_forwarded<'a>(
    get: &impl Fn(&str) -> Option<&'a str>,
    token: &str,
) -> Option<Vec<String>> {
    forwarded_values(get("HTTP_FORWARDED")?)?.shift_remove(token)
}

/// `forwarded_scheme`
pub fn forwarded_scheme<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    for kind in FORWARDED_PRIORITY {
        match kind {
            ForwardedType::Forwarded => {
                if let Some(protos) = get_http_forwarded(&get, "proto") {
                    if let Some(scheme) = protos.last().filter(|scheme| allowed_scheme(scheme)) {
                        return Some(scheme.clone());
                    }
                }
            }
            ForwardedType::XForwarded => {
                for header in X_FORWARDED_PROTO_HEADERS {
                    if let Some(scheme) = split_header(get(header))
                        .into_iter()
                        .rev()
                        .find(|scheme| allowed_scheme(scheme))
                    {
                        return Some(scheme);
                    }
                }
            }
        }
    }
    None
}

/// `scheme`: `HTTPS` or `X-Forwarded-SSL` set to `on`, then the forwarded scheme, then
/// `rack.url_scheme`.
pub fn scheme<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    if get("HTTPS") == Some("on") || get("HTTP_X_FORWARDED_SSL") == Some("on") {
        return Some("https".to_owned());
    }
    forwarded_scheme(&get).or_else(|| get("rack.url_scheme").map(str::to_owned))
}

/// `forwarded_authority`
pub fn forwarded_authority<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    for kind in FORWARDED_PRIORITY {
        match kind {
            ForwardedType::Forwarded => {
                if let Some(hosts) = get_http_forwarded(&get, "host") {
                    return hosts.last().cloned();
                }
            }
            ForwardedType::XForwarded => {
                if let Some(host) = split_header(get("HTTP_X_FORWARDED_HOST")).last() {
                    return Some(wrap_ipv6(host));
                }
            }
        }
    }
    None
}

/// `forwarded_for`: the client addresses the proxy headers list, `None` for an entry
/// `split_authority` cannot read (`split_authority(...)[1]` of an empty match).
pub fn forwarded_for<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<Vec<Option<String>>> {
    for kind in FORWARDED_PRIORITY {
        match kind {
            ForwardedType::Forwarded => {
                if let Some(authorities) = get_http_forwarded(&get, "for") {
                    return Some(
                        authorities
                            .iter()
                            .map(|authority| split_authority(authority).map(|parts| parts.address))
                            .collect(),
                    );
                }
            }
            ForwardedType::XForwarded => {
                if let Some(value) = get("HTTP_X_FORWARDED_FOR") {
                    return Some(x_forwarded_for(value));
                }
            }
        }
    }
    None
}

/// The `X-Forwarded-For` branch of `forwarded_for`, which Rails' `XForwardedForParser` also
/// reads on its own.
pub fn x_forwarded_for(value: &str) -> Vec<Option<String>> {
    split_header(Some(value))
        .iter()
        .map(|authority| split_authority(&wrap_ipv6(authority)).map(|parts| parts.address))
        .collect()
}

/// `forwarded_port`, given `split_authority`'s port. `None` when neither header is set.
pub fn forwarded_port<'a>(
    get: impl Fn(&str) -> Option<&'a str>,
    authority_port: impl Fn(&str) -> Option<i64>,
) -> Option<Vec<i64>> {
    for kind in FORWARDED_PRIORITY {
        match kind {
            ForwardedType::Forwarded => {
                if let Some(authorities) = get_http_forwarded(&get, "for") {
                    return Some(
                        authorities
                            .iter()
                            .filter_map(|authority| authority_port(authority))
                            .collect(),
                    );
                }
            }
            ForwardedType::XForwarded => {
                if let Some(value) = get("HTTP_X_FORWARDED_PORT") {
                    return Some(
                        split_header(Some(value))
                            .iter()
                            .map(|port| crate::vendor::ruby_coerce::to_i(port))
                            .collect(),
                    );
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn values(header: &str) -> Option<Vec<(&'static str, Vec<String>)>> {
        forwarded_values(header).map(|params| params.into_iter().collect())
    }

    #[test]
    fn forwarded_for_prefers_x_forwarded_for_and_strips_ports() {
        let only_forwarded = env(&[("HTTP_FORWARDED", "for=\"[2001:db8::2]:443\", for=10.0.0.1")]);
        assert_eq!(
            forwarded_for(|key| only_forwarded.get(key).map(String::as_str)),
            Some(vec![
                Some("2001:db8::2".to_owned()),
                Some("10.0.0.1".to_owned())
            ])
        );
        let both = env(&[
            ("HTTP_FORWARDED", "for=198.51.100.9"),
            (
                "HTTP_X_FORWARDED_FOR",
                "203.0.113.4:8080, [bad, 2001:db8::1",
            ),
        ]);
        assert_eq!(
            forwarded_for(|key| both.get(key).map(String::as_str)),
            Some(vec![
                Some("203.0.113.4".to_owned()),
                None,
                Some("2001:db8::1".to_owned())
            ])
        );
        let neither = env(&[("HTTP_FORWARDED", "proto=https")]);
        assert_eq!(
            forwarded_for(|key| neither.get(key).map(String::as_str)),
            None
        );
    }

    #[test]
    fn forwarded_values_parse_quoted_and_bare_values() {
        assert_eq!(
            values("for=192.0.2.60;proto=http;by=203.0.113.43"),
            Some(vec![
                ("for", vec!["192.0.2.60".to_owned()]),
                ("proto", vec!["http".to_owned()]),
                ("by", vec!["203.0.113.43".to_owned()]),
            ])
        );
        assert_eq!(
            values(r#" ;For="[2001:db8::1]:4711", for=a ,HOST="x\"y.example""#),
            Some(vec![
                ("for", vec!["[2001:db8::1]:4711".to_owned(), "a".to_owned()]),
                ("host", vec!["x\"y.example".to_owned()]),
            ])
        );
        assert_eq!(values("secret=1"), None);
        assert_eq!(values("no parameters"), Some(vec![]));
        // An unterminated quote yields an empty value and stops at the rest, which has no `=`.
        assert_eq!(
            values("host=\"unterminated"),
            Some(vec![("host", vec![String::new()])])
        );
    }

    #[test]
    fn x_forwarded_headers_win_over_forwarded() {
        let both = env(&[
            (
                "HTTP_FORWARDED",
                "host=fwd.example;proto=http;for=1.2.3.4:81",
            ),
            ("HTTP_X_FORWARDED_HOST", "a.example, b.example"),
            ("HTTP_X_FORWARDED_PROTO", "https"),
            ("HTTP_X_FORWARDED_PORT", "8443"),
        ]);
        let get = |key: &str| both.get(key).map(String::as_str);
        assert_eq!(forwarded_authority(get).as_deref(), Some("b.example"));
        assert_eq!(forwarded_scheme(get).as_deref(), Some("https"));
        assert_eq!(forwarded_port(get, |_| Some(81)), Some(vec![8443]));

        let forwarded_only = env(&[("HTTP_FORWARDED", "host=fwd.example;proto=http")]);
        let get = |key: &str| forwarded_only.get(key).map(String::as_str);
        assert_eq!(forwarded_authority(get).as_deref(), Some("fwd.example"));
        assert_eq!(forwarded_scheme(get).as_deref(), Some("http"));
    }

    #[test]
    fn split_authority_follows_the_authority_pattern() {
        let split = |authority: &str| {
            split_authority(authority).map(|parts| (parts.host, parts.address, parts.port))
        };
        assert_eq!(
            split("local.example:8443"),
            Some((
                "local.example".to_owned(),
                "local.example".to_owned(),
                Some(8443)
            ))
        );
        assert_eq!(
            split("[2001:db8::1]:4711"),
            Some((
                "[2001:db8::1]".to_owned(),
                "2001:db8::1".to_owned(),
                Some(4711)
            ))
        );
        assert_eq!(split(""), Some((String::new(), String::new(), None)));
        assert_eq!(split("q\"x.example:8443"), None);
        assert_eq!(split("2001:db8::1"), None);
        assert_eq!(split("a.example:"), None);
    }

    #[test]
    fn the_scheme_takes_the_last_allowed_forwarded_proto() {
        let proto = env(&[("HTTP_X_FORWARDED_PROTO", "https, gopher")]);
        assert_eq!(
            scheme(|key| proto.get(key).map(String::as_str)).as_deref(),
            Some("https")
        );
        let ssl = env(&[
            ("HTTP_X_FORWARDED_SSL", "on"),
            ("HTTP_X_FORWARDED_PROTO", "http"),
        ]);
        assert_eq!(
            scheme(|key| ssl.get(key).map(String::as_str)).as_deref(),
            Some("https")
        );
    }
}
