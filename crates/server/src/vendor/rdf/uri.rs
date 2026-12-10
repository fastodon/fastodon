use crate::vendor::ruby_string::strip as ruby_strip;
use std::fmt;

use crate::vendor::ruby_file::basename as file_basename;

const PORT_MAPPING: &[(&str, i64)] = &[
    ("http", 80),
    ("https", 443),
    ("ftp", 21),
    ("tftp", 69),
    ("sftp", 22),
    ("ssh", 22),
    ("svn+ssh", 22),
    ("telnet", 23),
    ("nntp", 119),
    ("gopher", 70),
    ("wais", 210),
    ("ldap", 389),
    ("prospero", 1525),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    pub scheme: Option<String>,
    pub authority: Option<String>,
    pub userinfo: Option<String>,
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: Option<String>,
    pub port: Option<i64>,
    pub path: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Uri {
    value: Option<String>,
    parts: Parts,
}

fn derive_from_authority(parts: &mut Parts) {
    parts.userinfo = None;
    parts.user = None;
    parts.password = None;

    let Some(authority) = parts.authority.clone() else {
        parts.host = None;
        parts.port = None;
        return;
    };

    parts.host = host_from_authority(&authority);
    parts.port = port_from_authority(&authority);
}

fn host_from_authority(authority: &str) -> Option<String> {
    let bytes = authority.as_bytes();
    for start in 0..=bytes.len() {
        let mut candidates = Vec::new();
        candidates.push(start);
        if let Some(at) = authority[start..].find('@') {
            if at > 0 {
                candidates.push(start + at + 1);
            }
        }
        for &host_start in candidates.iter().rev() {
            if host_start > bytes.len() {
                continue;
            }
            let rest = &authority[host_start..];
            let end = rest.find(':').unwrap_or(rest.len());
            if end == 0 {
                continue;
            }
            let remainder = &rest[end..];
            if remainder.is_empty() || (remainder.starts_with(':') && !remainder.contains('\n')) {
                return Some(rest[..end].to_owned());
            }
        }
    }
    None
}

fn port_from_authority(authority: &str) -> Option<i64> {
    let bytes = authority.as_bytes();
    let mut index = bytes.len();
    while index > 0 && bytes[index - 1].is_ascii_digit() {
        index -= 1;
    }
    if index == bytes.len() || index == 0 || bytes[index - 1] != b':' {
        return None;
    }
    authority[index..].parse::<i64>().ok()
}

impl PartialEq for Uri {
    fn eq(&self, other: &Self) -> bool {
        self.to_s() == other.to_s()
    }
}
impl Eq for Uri {}

impl std::hash::Hash for Uri {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.to_s().hash(state);
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_s())
    }
}

impl Uri {
    pub fn new(value: &str) -> Self {
        Uri {
            value: Some(value.to_owned()),
            parts: parse(value),
        }
    }

    fn from_parts(parts: Parts) -> Self {
        Uri { value: None, parts }
    }

    pub fn parts(&self) -> &Parts {
        &self.parts
    }

    pub fn scheme(&self) -> Option<&str> {
        self.parts.scheme.as_deref()
    }

    pub fn authority(&self) -> Option<&str> {
        self.parts.authority.as_deref()
    }

    pub fn host(&self) -> Option<&str> {
        self.parts.host.as_deref()
    }

    pub fn path(&self) -> Option<&str> {
        self.parts.path.as_deref()
    }

    pub fn query(&self) -> Option<&str> {
        self.parts.query.as_deref()
    }

    pub fn fragment(&self) -> Option<&str> {
        self.parts.fragment.as_deref()
    }

    pub fn is_absolute(&self) -> bool {
        self.parts.scheme.is_some()
    }

    pub fn is_relative(&self) -> bool {
        !self.is_absolute()
    }

    pub fn to_s(&self) -> String {
        if let Some(value) = &self.value {
            return value.clone();
        }

        let mut out = String::new();
        if let Some(scheme) = &self.parts.scheme {
            out.push_str(scheme);
            out.push(':');
        }
        if let Some(authority) = &self.parts.authority {
            out.push_str("//");
            out.push_str(authority);
        }
        if let Some(path) = &self.parts.path {
            out.push_str(path);
        }
        if let Some(query) = &self.parts.query {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = &self.parts.fragment {
            out.push('#');
            out.push_str(fragment);
        }
        out
    }

    fn is_root(&self) -> bool {
        !is_hier(self.parts.scheme.as_deref())
            || self.parts.path.as_deref().unwrap_or("") == "/"
            || self.parts.path.as_deref().unwrap_or("").is_empty()
    }

    pub fn parent(&self) -> Option<Uri> {
        if self.is_root() {
            return None;
        }

        let path = self.parts.path.clone().unwrap_or_default();
        let parent = pathname_parent(&path);

        let mut parts = self.parts.clone();
        let mut new_path = parent;
        if self.parts.host.is_some() && !new_path.starts_with('/') {
            new_path.insert(0, '/');
        }
        parts.path = Some(new_path);
        let mut uri = Uri::from_parts(parts);
        if !uri.is_root() {
            let mut p = uri.parts.path.clone().unwrap_or_default();
            p.push('/');
            uri.parts.path = Some(p);
        }
        Some(uri)
    }

    pub fn canonicalize(&self) -> Uri {
        let parts = Parts {
            scheme: self.normalized_scheme(),
            authority: self.normalized_authority(),
            userinfo: None,
            user: None,
            password: None,
            host: None,
            port: None,
            path: Some(squeeze_slashes(&self.normalized_path())),
            query: self.normalized_query(),
            fragment: self.normalized_fragment(),
        };
        Uri::from_parts(parts)
    }

    fn normalized_scheme(&self) -> Option<String> {
        self.parts
            .scheme
            .as_ref()
            .map(|scheme| ruby_strip(scheme).to_lowercase())
    }

    fn normalized_host(&self) -> Option<String> {
        self.parts.host.as_ref().map(|host| {
            let trimmed = host.trim_end_matches('.');
            trimmed.to_lowercase()
        })
    }

    fn normalized_port(&self) -> Option<i64> {
        let port = self.parts.port?;
        let scheme = self.normalized_scheme();
        let default = scheme
            .as_deref()
            .and_then(|s| PORT_MAPPING.iter().find(|(k, _)| *k == s).map(|(_, v)| *v));
        if default == Some(port) {
            None
        } else {
            Some(port)
        }
    }

    fn normalized_userinfo(&self) -> Option<String> {
        self.parts.userinfo.as_ref()?;
        let user = self.parts.user.as_deref().unwrap_or("");
        let mut out = encode(&crate::vendor::rack::unescape(user), ENCODE_USER);
        if let Some(password) = &self.parts.password {
            out.push(':');
            out.push_str(&encode(
                &crate::vendor::rack::unescape(password),
                ENCODE_PASSWORD,
            ));
        }
        Some(out)
    }

    fn normalized_authority(&self) -> Option<String> {
        self.parts.authority.as_ref()?;
        let mut out = String::new();
        if self.parts.userinfo.is_some() {
            out.push_str(&self.normalized_userinfo().unwrap_or_default());
            out.push('@');
        }
        out.push_str(&self.normalized_host().unwrap_or_default());
        if let Some(port) = self.normalized_port() {
            out.push(':');
            out.push_str(&port.to_string());
        }
        Some(out)
    }

    fn normalized_query(&self) -> Option<String> {
        self.parts
            .query
            .as_ref()
            .map(|q| normalize_segment(q, ENCODE_IQUERY))
    }

    fn normalized_fragment(&self) -> Option<String> {
        self.parts
            .fragment
            .as_ref()
            .map(|f| normalize_segment(f, ENCODE_IFRAGMENT))
    }

    fn normalized_path(&self) -> String {
        let scheme = self.normalized_scheme();
        let path = self.parts.path.clone().unwrap_or_default();

        if scheme.as_deref() == Some("urn") {
            let (nid, rest) = match path.split_once(':') {
                Some((nid, rest)) => (nid.to_owned(), rest.to_owned()),
                None => (path.clone(), String::new()),
            };
            return format!("{}:{}", nid.to_lowercase(), rest);
        }

        let segments: Vec<&str> = if path.is_empty() {
            Vec::new()
        } else {
            path.split('/').collect()
        };

        let norm_segs: Vec<String> = if self.parts.authority.is_some() {
            segments
                .iter()
                .map(|s| normalize_segment(s, ENCODE_ISEGMENT))
                .collect()
        } else if segments.first().is_some_and(|s| s.contains(':')) {
            let mut res = vec![normalize_segment(segments[0], ENCODE_ISEGMENT_NC)];
            res.extend(
                segments[1..]
                    .iter()
                    .map(|s| normalize_segment(s, ENCODE_ISEGMENT)),
            );
            res
        } else if !segments.is_empty() {
            let mut res = vec![normalize_segment(segments[0], ENCODE_ISEGMENT)];
            res.extend(
                segments[1..]
                    .iter()
                    .map(|s| normalize_segment(s, ENCODE_ISEGMENT)),
            );
            res
        } else {
            Vec::new()
        };

        let res = normalize_path(&norm_segs.join("/"));
        if res.is_empty() && matches!(scheme.as_deref(), Some("http" | "https" | "ftp" | "tftp")) {
            "/".to_owned()
        } else {
            res
        }
    }

    pub fn join(&self, reference: &str) -> Uri {
        let mut joined = self.parts.clone();
        joined.user = None;
        joined.password = None;
        joined.host = None;
        joined.port = None;

        if reference.is_empty() {
            derive_from_authority(&mut joined);
            return Uri::from_parts(joined);
        }

        let uri = Uri::new(reference);

        if uri.parts.scheme.is_some() {
            let mut parts = uri.parts.clone();
            parts.path = normalize_path_opt(uri.parts.path.as_deref());
            joined = parts;
        } else if uri.parts.authority.is_some() {
            joined.authority = uri.parts.authority.clone();
            joined.path = normalize_path_opt(uri.parts.path.as_deref());
            joined.query = uri.parts.query.clone();
        } else if uri.parts.path.as_deref().unwrap_or("").is_empty() {
            if uri.parts.query.is_some() {
                joined.query = uri.parts.query.clone();
            }
        } else if uri.parts.path.as_deref().unwrap_or("").starts_with('/') {
            joined.path = normalize_path_opt(uri.parts.path.as_deref());
            joined.query = uri.parts.query.clone();
        } else {
            let base_path = self.parts.path.clone().unwrap_or_default();
            let merged_base = if base_path.contains('/') {
                match base_path.rfind('/') {
                    Some(index) => format!("{}/", &base_path[..index]),
                    None => String::new(),
                }
            } else {
                String::new()
            };
            let combined = format!("{merged_base}{}", uri.parts.path.as_deref().unwrap_or(""));
            joined.path = normalize_path_opt(Some(&combined));
            joined.query = uri.parts.query.clone();
        }

        joined.fragment = uri.parts.fragment.clone();
        derive_from_authority(&mut joined);
        if joined.host.is_some() {
            if let Some(path) = &joined.path {
                if !path.is_empty() && !path.starts_with('/') {
                    joined.path = Some(format!("/{path}"));
                }
            }
        }
        Uri::from_parts(joined)
    }
}

fn normalize_path_opt(path: Option<&str>) -> Option<String> {
    Some(normalize_path(path.unwrap_or("")))
}

fn is_hier(scheme: Option<&str>) -> bool {
    const NON_HIER: &[&str] = &[
        "about",
        "acct",
        "bitcoin",
        "callto",
        "cid",
        "data",
        "fax",
        "geo",
        "gtalk",
        "h323",
        "iax",
        "icon",
        "im",
        "jabber",
        "jms",
        "magnet",
        "mailto",
        "maps",
        "news",
        "pres",
        "proxy",
        "session",
        "sip",
        "sips",
        "skype",
        "sms",
        "spotify",
        "stun",
        "stuns",
        "tag",
        "tel",
        "turn",
        "turns",
        "tv",
        "urn",
        "javascript",
    ];
    match scheme {
        None => true,
        Some(scheme) => !NON_HIER.contains(&scheme),
    }
}

fn pathname_parent(path: &str) -> String {
    pathname_plus(path, "..")
}

fn pathname_plus(path1: &str, path2: &str) -> String {
    let mut prefix2 = path2.to_owned();
    let mut index_list2: Vec<usize> = Vec::new();
    let mut basename_list2: Vec<String> = Vec::new();
    while let Some((prefix, basename)) = chop_basename(&prefix2) {
        prefix2 = prefix;
        index_list2.insert(0, prefix2.len());
        basename_list2.insert(0, basename);
    }
    if !prefix2.is_empty() {
        return path2.to_owned();
    }

    let mut prefix1 = path1.to_owned();
    loop {
        while basename_list2.first().is_some_and(|b| b == ".") {
            index_list2.remove(0);
            basename_list2.remove(0);
        }
        let Some((prefix, basename)) = chop_basename(&prefix1) else {
            break;
        };
        prefix1 = prefix;
        if basename == "." {
            continue;
        }
        if basename == ".."
            || basename_list2.is_empty()
            || basename_list2.first().is_some_and(|b| b != "..")
        {
            prefix1.push_str(&basename);
            break;
        }
        index_list2.remove(0);
        basename_list2.remove(0);
    }

    let mut r1 = chop_basename(&prefix1).is_some();
    if !r1 && file_basename(&prefix1).contains('/') {
        r1 = true;
        while basename_list2.first().is_some_and(|b| b == "..") {
            index_list2.remove(0);
            basename_list2.remove(0);
        }
    }

    if !basename_list2.is_empty() {
        let suffix2 = &path2[index_list2[0]..];
        if r1 {
            file_join(&prefix1, suffix2)
        } else {
            format!("{prefix1}{suffix2}")
        }
    } else if r1 {
        prefix1
    } else {
        file_dirname(&prefix1)
    }
}

fn chop_basename(path: &str) -> Option<(String, String)> {
    let base = file_basename(path);
    if base.is_empty() || base == "/" {
        return None;
    }
    let index = path.rfind(base)?;
    Some((path[..index].to_owned(), base.to_owned()))
}

fn file_dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() {
            ".".to_owned()
        } else {
            "/".to_owned()
        };
    }
    match trimmed.rfind('/') {
        Some(0) => "/".to_owned(),
        Some(index) => trimmed[..index].to_owned(),
        None => ".".to_owned(),
    }
}

fn file_join(left: &str, right: &str) -> String {
    let left_slash = left.ends_with('/');
    let right_slash = right.starts_with('/');
    match (left_slash, right_slash) {
        (true, true) => format!("{left}{}", right.trim_start_matches('/')),
        (true, false) | (false, true) => format!("{left}{right}"),
        (false, false) => format!("{left}/{right}"),
    }
}

fn squeeze_slashes(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut previous_slash = false;
    for ch in value.chars() {
        if ch == '/' {
            if previous_slash {
                continue;
            }
            previous_slash = true;
        } else {
            previous_slash = false;
        }
        out.push(ch);
    }
    out
}

pub fn normalize_path(path: &str) -> String {
    let mut output = String::new();
    let mut input = path.to_owned();

    while !input.is_empty() {
        if let Some(rest) = input
            .strip_prefix("../")
            .or_else(|| input.strip_prefix("./"))
        {
            input = rest.to_owned();
        } else if input == "/." {
            input = "/".to_owned();
        } else if let Some(rest) = input.strip_prefix("/./") {
            input = format!("/{rest}");
        } else if input == "/.." {
            input = "/".to_owned();
            remove_last_segment(&mut output);
        } else if let Some(rest) = input.strip_prefix("/../") {
            input = format!("/{rest}");
            remove_last_segment(&mut output);
        } else if input == "." || input == ".." {
            input = String::new();
        } else {
            let bytes = input.as_bytes();
            let mut index = if bytes.first() == Some(&b'/') { 1 } else { 0 };
            while index < bytes.len() && bytes[index] != b'/' {
                index += 1;
            }
            let (segment, rest) = input.split_at(index);
            output.push_str(segment);
            input = rest.to_owned();
        }
    }

    output
}

fn remove_last_segment(output: &mut String) {
    match output.rfind('/') {
        Some(index) => output.truncate(index),
        None => output.clear(),
    }
}

fn is_ucschar(ch: char) -> bool {
    matches!(ch as u32,
        0x00A0..=0xD7FF | 0xF900..=0xFDCF | 0xFDF0..=0xFFEF
        | 0x10000..=0x1FFFD | 0x20000..=0x2FFFD | 0x30000..=0x3FFFD
        | 0x40000..=0x4FFFD | 0x50000..=0x5FFFD | 0x60000..=0x6FFFD
        | 0x70000..=0x7FFFD | 0x80000..=0x8FFFD | 0x90000..=0x9FFFD
        | 0xA0000..=0xAFFFD | 0xB0000..=0xBFFFD | 0xC0000..=0xCFFFD
        | 0xD0000..=0xDFFFD | 0xE1000..=0xEFFFD)
}

fn is_iprivate(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

#[derive(Clone, Copy)]
pub enum EncodeClass {
    Segment,
    Password,
    SegmentNc,
    Query,
    Fragment,
}

const ENCODE_USER: EncodeClass = EncodeClass::Segment;
const ENCODE_PASSWORD: EncodeClass = EncodeClass::Password;
const ENCODE_ISEGMENT: EncodeClass = EncodeClass::Segment;
const ENCODE_ISEGMENT_NC: EncodeClass = EncodeClass::SegmentNc;
const ENCODE_IQUERY: EncodeClass = EncodeClass::Query;
const ENCODE_IFRAGMENT: EncodeClass = EncodeClass::Fragment;

fn is_allowed(ch: char, class: EncodeClass) -> bool {
    if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '~' | '-') || is_ucschar(ch) {
        return true;
    }
    match class {
        EncodeClass::Segment | EncodeClass::Password => {
            matches!(
                ch,
                '!' | '$' | '&' | '\'' | '(' | ')' | '*' | '+' | ',' | ';' | '=' | ':'
            )
        }
        EncodeClass::SegmentNc => {
            matches!(
                ch,
                '!' | '$' | '&' | '\'' | '(' | ')' | '*' | '+' | ',' | ';' | '='
            )
        }
        EncodeClass::Query => is_iprivate(ch) || matches!(ch, '/' | '?' | '='),
        EncodeClass::Fragment => matches!(ch, '/' | '?'),
    }
}

fn encode(value: &str, class: EncodeClass) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if is_allowed(ch, class) {
            out.push(ch);
        } else {
            let mut buffer = [0u8; 4];
            for byte in ch.encode_utf8(&mut buffer).as_bytes() {
                crate::vendor::hex::push_percent_upper(&mut out, *byte);
            }
        }
    }
    out
}

fn normalize_segment(value: &str, class: EncodeClass) -> String {
    encode(&crate::vendor::rack::unescape(value), class)
}

pub fn parse(value: &str) -> Parts {
    let mut parts = Parts::default();

    let (scheme, authority, path, query, fragment) = if let Some(rest) = value.strip_prefix("file:")
    {
        let (authority, rest) = match rest.strip_prefix("//") {
            Some(after) => {
                let end = after.find(['/', '?', '#']).unwrap_or(after.len());
                (Some(after[..end].to_owned()), &after[end..])
            }
            None => (None, rest),
        };
        let (before_fragment, fragment) = split_once_keep(rest, '#');
        let (path, query) = split_once_keep(before_fragment, '?');
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        (
            Some("file".to_owned()),
            authority,
            path,
            query.map(|q| q.to_owned()),
            fragment.map(|f| f.to_owned()),
        )
    } else {
        let (before_fragment, fragment) = split_once_keep(value, '#');
        let (before_query, query) = split_once_keep(before_fragment, '?');

        let (scheme, rest) = match before_query.find(':') {
            Some(index) if index > 0 && !before_query[..index].contains(['/', '?', '#']) => (
                Some(before_query[..index].to_owned()),
                &before_query[index + 1..],
            ),
            _ => (None, before_query),
        };

        let (authority, path) = match rest.strip_prefix("//") {
            Some(after) => {
                let end = after.find(['/', '?', '#']).unwrap_or(after.len());
                (Some(after[..end].to_owned()), after[end..].to_owned())
            }
            None => (None, rest.to_owned()),
        };

        let authority = authority.filter(|a| !a.is_empty());

        (
            scheme,
            authority,
            path,
            query.map(|q| q.to_owned()),
            fragment.map(|f| f.to_owned()),
        )
    };

    let (userinfo, hostport) = match &authority {
        Some(authority) => match ruby_split2(authority, '@') {
            (Some(first), Some(second)) => (Some(first), Some(second)),
            (Some(first), None) => (None, Some(first)),
            (None, _) => (None, None),
        },
        None => (None, None),
    };
    let (user, password) = match &userinfo {
        Some(userinfo) => ruby_split2(userinfo, ':'),
        None => (None, None),
    };
    let (host, port) = match &hostport {
        Some(hostport) => ruby_split2(hostport, ':'),
        None => (None, None),
    };

    parts.scheme = scheme;
    parts.userinfo = userinfo;
    parts.user = user;
    parts.password = password;
    parts.host = host;
    parts.port = port.map(|p| crate::vendor::ruby_coerce::to_i(&crate::vendor::rack::unescape(&p)));
    parts.authority = authority;
    parts.path = if path.is_empty() { None } else { Some(path) };
    parts.query = query;
    parts.fragment = fragment;
    parts
}

fn ruby_split2(value: &str, delimiter: char) -> (Option<String>, Option<String>) {
    if value.is_empty() {
        return (None, None);
    }
    match value.split_once(delimiter) {
        Some((head, tail)) => (Some(head.to_owned()), Some(tail.to_owned())),
        None => (Some(value.to_owned()), None),
    }
}

fn split_once_keep(value: &str, delimiter: char) -> (&str, Option<&str>) {
    match value.split_once(delimiter) {
        Some((head, tail)) => (head, Some(tail)),
        None => (value, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_splits_the_standard_components() {
        let uri = Uri::new("https://user:pw@Example.COM:8080/a/b?q=1#frag");
        assert_eq!(uri.scheme(), Some("https"));
        assert_eq!(uri.authority(), Some("user:pw@Example.COM:8080"));
        assert_eq!(uri.host(), Some("Example.COM"));
        assert_eq!(uri.parts().port, Some(8080));
        assert_eq!(uri.path(), Some("/a/b"));
        assert_eq!(uri.query(), Some("q=1"));
        assert_eq!(uri.fragment(), Some("frag"));
        assert!(uri.is_absolute());
    }

    #[test]
    fn to_s_returns_the_original_string() {
        for value in [
            "https://example.com/a//b",
            "HTTP://EXAMPLE.com",
            "not a uri at all",
            "",
        ] {
            assert_eq!(Uri::new(value).to_s(), value);
        }
    }

    #[test]
    fn absolute_is_only_about_the_scheme() {
        assert!(Uri::new("mailto:a@b").is_absolute());
        assert!(!Uri::new("//example.com/a").is_absolute());
        assert!(!Uri::new("/a/b").is_absolute());
        assert!(!Uri::new("a/b").is_absolute());
    }

    #[test]
    fn join_follows_rfc3986() {
        let base = Uri::new("http://example.com/a/b/c?q#f");
        assert_eq!(base.join("d").to_s(), "http://example.com/a/b/d");
        assert_eq!(base.join("/d").to_s(), "http://example.com/d");
        assert_eq!(base.join("../d").to_s(), "http://example.com/a/d");
        assert_eq!(base.join("http://other/x").to_s(), "http://other/x");
        assert_eq!(base.join("//other/x").to_s(), "http://other/x");
        assert_eq!(base.join("#g").to_s(), "http://example.com/a/b/c?q#g");
        assert_eq!(base.join("").to_s(), "http://example.com/a/b/c?q#f");
    }

    #[test]
    fn canonicalize_lowercases_scheme_and_host_and_squeezes_slashes() {
        assert_eq!(
            Uri::new("HTTP://Example.COM.:80/a//b/./c/../d")
                .canonicalize()
                .to_s(),
            "http://example.com/a/b/d"
        );
        assert_eq!(
            Uri::new("https://example.com").canonicalize().to_s(),
            "https://example.com/"
        );
    }

    #[test]
    fn normalize_path_removes_dot_segments() {
        assert_eq!(normalize_path("/a/b/../c"), "/a/c");
        assert_eq!(normalize_path("/a/./b"), "/a/b");
        assert_eq!(normalize_path("../a"), "a");
        assert_eq!(normalize_path("/../a"), "/a");
        assert_eq!(normalize_path(""), "");
    }

    #[test]
    fn parent_walks_up_and_stops_at_the_root() {
        let uri = Uri::new("http://example.com/a/b/");
        let parent = uri.parent().expect("has a parent");
        assert_eq!(parent.to_s(), "http://example.com/a/");
        let grandparent = parent.parent().expect("has a parent");
        assert_eq!(grandparent.to_s(), "http://example.com/");
        assert!(grandparent.parent().is_none());
    }
}
