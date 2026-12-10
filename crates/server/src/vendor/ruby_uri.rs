use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadUri(String),
    NotAscii(String),
    BothRelative,
    InvalidEscape(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadUri(uri) => write!(f, "bad URI (is not URI?): {uri:?}"),
            Self::NotAscii(uri) => write!(f, "URI must be ascii only {uri:?}"),
            Self::BothRelative => write!(f, "both URI are relative"),
            Self::InvalidEscape(escape) => write!(f, "invalid percent escape: {escape}"),
        }
    }
}

const DEFAULT_PORTS: [(&str, Option<u32>); 9] = [
    ("file", None),
    ("ftp", Some(21)),
    ("http", Some(80)),
    ("https", Some(443)),
    ("ldap", Some(389)),
    ("ldaps", Some(636)),
    ("mailto", None),
    ("ws", Some(80)),
    ("wss", Some(443)),
];

fn default_port(scheme: Option<&str>) -> Option<u32> {
    let scheme = scheme?;
    DEFAULT_PORTS
        .iter()
        .find(|(name, _)| *name == scheme)
        .and_then(|(_, port)| *port)
}

const HOSTLESS_DOUBLE_SLASH_SCHEMES: [&str; 2] = ["file", "postgres"];

fn is_pchar(byte: u8) -> bool {
    matches!(byte, b'!' | b'$' | 0x26..=0x2e | 0x30..=0x3b | b'=' | 0x40..=0x5a | b'_' | b'a'..=b'z' | b'~')
}

fn is_userinfo_char(byte: u8) -> bool {
    matches!(byte, b'!' | b'$' | 0x26..=0x2e | 0x30..=0x3b | b'=' | b'A'..=b'Z' | b'_' | b'a'..=b'z' | b'~')
}

fn is_reg_name_char(byte: u8) -> bool {
    matches!(byte, b'!' | b'$' | 0x26..=0x2e | b'0'..=b'9' | b';' | b'=' | b'A'..=b'Z' | b'_' | b'a'..=b'z' | b'~')
}

fn is_segment_nc_char(byte: u8) -> bool {
    matches!(byte, b'!' | b'$' | 0x26..=0x2e | b'0'..=b'9' | b';' | b'=' | 0x40..=0x5a | b'_' | b'a'..=b'z' | b'~')
}

fn is_fragment_char(byte: u8) -> bool {
    is_pchar(byte) || byte == b'/' || byte == b'?'
}

fn scan_escaped(bytes: &[u8], class: fn(u8) -> bool) -> usize {
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 < bytes.len()
                && bytes[index + 1].is_ascii_hexdigit()
                && bytes[index + 2].is_ascii_hexdigit()
            {
                index += 3;
                continue;
            }
            break;
        }
        if class(bytes[index]) {
            index += 1;
            continue;
        }
        break;
    }
    index
}

fn is_all_escaped(bytes: &[u8], class: fn(u8) -> bool) -> bool {
    scan_escaped(bytes, class) == bytes.len()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Uri {
    pub scheme: Option<String>,
    pub userinfo: Option<String>,
    pub host: Option<String>,
    pub port: Option<u32>,
    pub path: Option<String>,
    pub opaque: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl Uri {
    pub fn is_absolute(&self) -> bool {
        self.scheme.is_some()
    }

    pub fn to_s(&self) -> String {
        let mut out = String::new();
        if let Some(scheme) = &self.scheme {
            out.push_str(scheme);
            out.push(':');
        }
        if let Some(opaque) = &self.opaque {
            out.push_str(opaque);
        } else {
            if self.host.is_some()
                || self
                    .scheme
                    .as_deref()
                    .is_some_and(|scheme| HOSTLESS_DOUBLE_SLASH_SCHEMES.contains(&scheme))
            {
                out.push_str("//");
            }
            if let Some(userinfo) = &self.userinfo {
                out.push_str(userinfo);
                out.push('@');
            }
            if let Some(host) = &self.host {
                out.push_str(host);
            }
            if let Some(port) = self.port {
                if Some(port) != default_port(self.scheme.as_deref()) {
                    out.push(':');
                    out.push_str(&port.to_string());
                }
            }
            if let Some(path) = &self.path {
                out.push_str(path);
            }
            if let Some(query) = &self.query {
                out.push('?');
                out.push_str(query);
            }
        }
        if let Some(fragment) = &self.fragment {
            out.push('#');
            out.push_str(fragment);
        }
        out
    }
}

fn split_authority(authority: &str) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let bytes = authority.as_bytes();

    let (userinfo, rest) = match authority.rfind('@') {
        Some(at) => {
            let candidate = &bytes[..at];
            if !is_all_escaped(candidate, is_userinfo_char) {
                return None;
            }
            (Some(authority[..at].to_owned()), &authority[at + 1..])
        }
        None => (None, authority),
    };

    let (host, port) = if let Some(stripped) = rest.strip_prefix('[') {
        let close = stripped.find(']')?;
        let literal = &stripped[..close];
        if literal.is_empty()
            || !literal
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b':' | b'.' | b'v' | b'V'))
        {
            return None;
        }
        let after = &stripped[close + 1..];
        (format!("[{literal}]"), after)
    } else {
        match rest.rfind(':') {
            Some(colon) => (rest[..colon].to_owned(), &rest[colon..]),
            None => (rest.to_owned(), ""),
        }
    };

    let port = if after_is_port(port) {
        let digits = &port[1..];
        Some(digits.to_owned())
    } else if port.is_empty() {
        None
    } else {
        return None;
    };

    if !is_all_escaped(host.as_bytes(), is_reg_name_char) && !host.starts_with('[') {
        return None;
    }

    let host = if host.is_empty() { None } else { Some(host) };
    Some((userinfo, host, port))
}

fn after_is_port(rest: &str) -> bool {
    rest.starts_with(':') && rest[1..].bytes().all(|byte| byte.is_ascii_digit())
}

fn is_path_abempty(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    path.strip_prefix('/').is_some_and(|rest| {
        rest.split('/')
            .all(|segment| is_all_escaped(segment.as_bytes(), is_pchar))
    })
}

fn is_path_absolute(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    let mut segments = rest.split('/');
    let first = segments.next().unwrap_or_default();
    if first.is_empty() || !is_all_escaped(first.as_bytes(), is_pchar) {
        return false;
    }
    segments.all(|segment| is_all_escaped(segment.as_bytes(), is_pchar))
}

fn is_path_rootless(path: &str, first_class: fn(u8) -> bool) -> bool {
    if path.is_empty() || path.starts_with('/') {
        return false;
    }
    let mut segments = path.split('/');
    let first = segments.next().unwrap_or_default();
    if first.is_empty() || !is_all_escaped(first.as_bytes(), first_class) {
        return false;
    }
    segments.all(|segment| is_all_escaped(segment.as_bytes(), is_pchar))
}

fn split_tail(input: &str) -> Option<(&str, Option<&str>, Option<&str>)> {
    let (before_fragment, fragment) = match input.find('#') {
        Some(hash) => (&input[..hash], Some(&input[hash + 1..])),
        None => (input, None),
    };
    if let Some(fragment) = fragment {
        if !is_all_escaped(fragment.as_bytes(), is_fragment_char) {
            return None;
        }
    }
    let (head, query) = match before_fragment.find('?') {
        Some(mark) => (&before_fragment[..mark], Some(&before_fragment[mark + 1..])),
        None => (before_fragment, None),
    };
    Some((head, query, fragment))
}

fn match_absolute(input: &str) -> Option<Uri> {
    let colon = input.find(':')?;
    let scheme = &input[..colon];
    let mut bytes = scheme.bytes();
    let first = bytes.next()?;
    if !first.is_ascii_alphabetic()
        || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let (head, query, fragment) = split_tail(&input[colon + 1..])?;

    if let Some(rest) = head.strip_prefix("//") {
        let slash = rest.find('/').unwrap_or(rest.len());
        let (authority, path) = (&rest[..slash], &rest[slash..]);
        let (userinfo, host, port) = split_authority(authority)?;
        if !is_path_abempty(path) {
            return None;
        }
        return Some(Uri {
            scheme: Some(scheme.to_ascii_lowercase()),
            userinfo,
            host,
            port: resolve_port(port.as_deref(), Some(&scheme.to_ascii_lowercase())),
            path: Some(path.to_owned()),
            opaque: None,
            query: query.map(str::to_owned),
            fragment: fragment.map(str::to_owned),
        });
    }

    if head.is_empty() || is_path_absolute(head) {
        return Some(Uri {
            scheme: Some(scheme.to_ascii_lowercase()),
            userinfo: None,
            host: None,
            port: resolve_port(None, Some(&scheme.to_ascii_lowercase())),
            path: Some(head.to_owned()),
            opaque: None,
            query: query.map(str::to_owned),
            fragment: fragment.map(str::to_owned),
        });
    }

    if is_path_rootless(head, is_pchar) {
        let mut opaque = head.to_owned();
        if let Some(query) = query {
            opaque.push('?');
            opaque.push_str(query);
        }
        return Some(Uri {
            scheme: Some(scheme.to_ascii_lowercase()),
            userinfo: None,
            host: None,
            port: resolve_port(None, Some(&scheme.to_ascii_lowercase())),
            path: None,
            opaque: Some(opaque),
            query: None,
            fragment: fragment.map(str::to_owned),
        });
    }

    None
}

fn match_relative(input: &str) -> Option<Uri> {
    let (head, query, fragment) = split_tail(input)?;

    if let Some(rest) = head.strip_prefix("//") {
        let slash = rest.find('/').unwrap_or(rest.len());
        let (authority, path) = (&rest[..slash], &rest[slash..]);
        let (userinfo, host, port) = split_authority(authority)?;
        if !is_path_abempty(path) {
            return None;
        }
        return Some(Uri {
            scheme: None,
            userinfo,
            host,
            port: resolve_port(port.as_deref(), None),
            path: Some(path.to_owned()),
            opaque: None,
            query: query.map(str::to_owned),
            fragment: fragment.map(str::to_owned),
        });
    }

    if head.is_empty() || is_path_absolute(head) || is_path_rootless(head, is_segment_nc_char) {
        return Some(Uri {
            scheme: None,
            userinfo: None,
            host: None,
            port: None,
            path: Some(head.to_owned()),
            opaque: None,
            query: query.map(str::to_owned),
            fragment: fragment.map(str::to_owned),
        });
    }

    None
}

fn resolve_port(port: Option<&str>, scheme: Option<&str>) -> Option<u32> {
    match port {
        Some("") | None => default_port(scheme),
        Some(digits) => Some(digits.parse::<u32>().unwrap_or(u32::MAX)),
    }
}

pub fn parse(uri: &str) -> Result<Uri, Error> {
    if !uri.is_ascii() {
        return Err(Error::NotAscii(uri.to_owned()));
    }
    match_absolute(uri)
        .or_else(|| match_relative(uri))
        .ok_or_else(|| Error::BadUri(uri.to_owned()))
}

fn escape_component(value: &str, keep: fn(u8) -> bool) -> Result<String, Error> {
    let stripped: Vec<u8> = value
        .bytes()
        .filter(|byte| !matches!(byte, b'\t' | b'\r' | b'\n'))
        .collect();

    for index in 0..stripped.len() {
        if stripped[index] != b'%' {
            continue;
        }
        let first = stripped.get(index + 1);
        let second = stripped.get(index + 2);
        let bad = match (first, second) {
            (None, _) => true,
            (Some(byte), _) if !byte.is_ascii_hexdigit() => true,
            (Some(_), None) => true,
            (Some(_), Some(byte)) if !byte.is_ascii_hexdigit() => true,
            _ => false,
        };
        if bad {
            let escape: String = stripped[index..stripped.len().min(index + 3)]
                .iter()
                .map(|byte| *byte as char)
                .collect();
            return Err(Error::InvalidEscape(escape));
        }
    }

    let mut out = String::with_capacity(stripped.len());
    let mut index = 0;
    while index < stripped.len() {
        let byte = stripped[index];
        if byte == b'%' {
            out.push('%');
            out.push(stripped[index + 1] as char);
            out.push(stripped[index + 2] as char);
            index += 3;
            continue;
        }
        if keep(byte) {
            out.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
        index += 1;
    }
    Ok(out)
}

fn is_query_keep(byte: u8) -> bool {
    matches!(byte, b'!' | 0x24..=0x26 | 0x28..=0x3b | b'=' | 0x3f..=0x5f | 0x61..=0x7e)
}

fn is_fragment_keep(byte: u8) -> bool {
    is_query_keep(byte)
}

fn split_path(path: &str) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    path.split('/').map(str::to_owned).collect()
}

fn merge_path(base: &str, rel: &str) -> String {
    let mut base_path = split_path(base);
    let mut rel_path = split_path(rel);

    if base_path.last().is_some_and(|last| last == "..") {
        base_path.push(String::new());
    }
    while let Some(index) = base_path.iter().position(|segment| segment == "..") {
        if index == 0 {
            base_path.pop();
        } else {
            base_path.drain(index - 1..=index);
        }
    }

    if rel_path.first().is_some_and(String::is_empty) {
        base_path.clear();
        rel_path.remove(0);
    }

    if rel_path
        .last()
        .is_some_and(|last| last == "." || last == "..")
    {
        rel_path.push(String::new());
    }
    rel_path.retain(|segment| segment != ".");

    let mut tmp: Vec<String> = Vec::new();
    for segment in rel_path {
        if segment == ".." && !(tmp.is_empty() || tmp.last().is_some_and(|last| last == "..")) {
            tmp.pop();
        } else {
            tmp.push(segment);
        }
    }

    let mut add_trailer_slash = !tmp.is_empty();
    if base_path.is_empty() {
        base_path = vec![String::new()];
    } else if add_trailer_slash {
        base_path.pop();
    }

    let mut queue = tmp.into_iter();
    while let Some(segment) = queue.next() {
        if segment == ".." {
            if base_path.len() > 1 {
                base_path.pop();
            }
        } else {
            base_path.push(segment);
            base_path.extend(queue);
            add_trailer_slash = false;
            break;
        }
    }
    if add_trailer_slash {
        base_path.push(String::new());
    }

    base_path.join("/")
}

pub fn merge(base: &Uri, rel: &Uri) -> Result<Uri, Error> {
    if rel.is_absolute() {
        return Ok(rel.clone());
    }
    if !base.is_absolute() {
        return Err(Error::BothRelative);
    }

    let mut out = base.clone();
    let authority = rel.userinfo.is_some() || rel.host.is_some() || rel.port.is_some();

    if rel.path.as_deref().is_none_or(str::is_empty) && !authority && rel.query.is_none() {
        if let Some(fragment) = &rel.fragment {
            out.fragment = Some(escape_component(fragment, is_fragment_keep)?);
        }
        return Ok(out);
    }

    out.query = None;
    out.fragment = None;

    match (&out.path, &rel.path) {
        (Some(base_path), Some(rel_path)) if !authority => {
            out.path = Some(merge_path(base_path, rel_path));
        }
        (_, Some(rel_path)) if authority => out.path = Some(rel_path.clone()),
        _ => {}
    }

    if rel.userinfo.is_some() {
        out.userinfo = rel.userinfo.clone();
    }
    if rel.host.is_some() {
        out.host = rel.host.clone();
    }
    if rel.port.is_some() {
        out.port = rel.port;
    }
    if let Some(query) = &rel.query {
        out.query = Some(escape_component(query, is_query_keep)?);
    }
    if let Some(fragment) = &rel.fragment {
        out.fragment = Some(escape_component(fragment, is_fragment_keep)?);
    }
    Ok(out)
}

pub fn join(base: &str, reference: &str) -> Result<String, Error> {
    let base = parse(base)?;
    let reference = parse(reference)?;
    Ok(merge(&base, &reference)?.to_s())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_references_replace_the_base() {
        assert_eq!(
            join("https://cdn.example/p/q", "http://other.example/x").unwrap(),
            "http://other.example/x"
        );
    }

    #[test]
    fn the_scheme_is_downcased_and_the_host_is_not() {
        assert_eq!(
            join("HTTPS://CDN.EXAMPLE/", "/a.png").unwrap(),
            "https://CDN.EXAMPLE/a.png"
        );
    }

    #[test]
    fn a_default_port_is_omitted_and_a_custom_one_kept() {
        assert_eq!(join("https://h:443/a", "/z").unwrap(), "https://h/z");
        assert_eq!(join("https://h:8080/a", "/z").unwrap(), "https://h:8080/z");
    }

    #[test]
    fn a_space_is_legal_in_a_query_and_nowhere_else() {
        assert_eq!(
            join("https://cdn.example/", "/a?b c").unwrap(),
            "https://cdn.example/a?b%20c"
        );
        assert_eq!(
            join("https://cdn.example/", "/a b.png"),
            Err(Error::BadUri("/a b.png".into()))
        );
        assert_eq!(
            join("https://cdn.example/", "/a#b c"),
            Err(Error::BadUri("/a#b c".into()))
        );
    }

    #[test]
    fn non_ascii_loses_to_the_ascii_check_before_the_grammar() {
        assert_eq!(
            join("https://cdn.example/", "/\u{fc}n.png"),
            Err(Error::NotAscii("/\u{fc}n.png".into()))
        );
    }

    #[test]
    fn a_broken_percent_escape_fails_the_grammar() {
        assert!(join("https://cdn.example/", "/a%2").is_err());
        assert!(join("https://cdn.example/", "/a%2zb").is_err());
    }

    #[test]
    fn a_relative_base_raises_unless_the_reference_is_absolute() {
        assert_eq!(join("//cdn.example", "/a.png"), Err(Error::BothRelative));
        assert_eq!(
            join("//cdn.example", "https://x.example/a.png").unwrap(),
            "https://x.example/a.png"
        );
    }

    #[test]
    fn an_empty_authority_reads_back_as_no_host() {
        assert_eq!(parse("//").unwrap().host, None);
        assert_eq!(
            join("https://cdn.example/", "//").unwrap(),
            "https://cdn.example/"
        );
    }

    #[test]
    fn dot_segments_follow_rfc_2396_merge_path() {
        assert_eq!(
            join("https://cdn.example/p/q", "../x.png").unwrap(),
            "https://cdn.example/x.png"
        );
        assert_eq!(
            join("https://cdn.example/p/q", "./x.png").unwrap(),
            "https://cdn.example/p/x.png"
        );
        assert_eq!(
            join("https://cdn.example/p/", "..").unwrap(),
            "https://cdn.example/"
        );
        assert_eq!(
            join("https://cdn.example/p/", ".").unwrap(),
            "https://cdn.example/p/"
        );
    }

    #[test]
    fn a_lone_colon_is_not_a_uri() {
        assert_eq!(
            join("https://cdn.example/", ":"),
            Err(Error::BadUri(":".into()))
        );
    }
}
