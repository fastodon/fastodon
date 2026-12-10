//! `Addressable::URI` (addressable 2.10, with the native IDNA backend of idn-ruby).

use crate::vendor::ruby_string::{downcase as ruby_downcase, strip as ruby_strip};
use std::sync::OnceLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::vendor::idna2003;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidUri,

    InvalidEncoding,
}

pub type Result<T> = std::result::Result<T, Error>;

mod classes {
    pub fn alpha(byte: u8) -> bool {
        byte.is_ascii_alphabetic()
    }

    pub fn digit(byte: u8) -> bool {
        byte.is_ascii_digit()
    }

    pub fn sub_delims(byte: u8) -> bool {
        matches!(
            byte,
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
        )
    }

    pub fn unreserved(byte: u8) -> bool {
        alpha(byte) || digit(byte) || matches!(byte, b'-' | b'.' | b'_' | b'~')
    }

    pub fn gen_delims(byte: u8) -> bool {
        matches!(byte, b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@')
    }

    pub fn reserved_and_unreserved(byte: u8) -> bool {
        gen_delims(byte) || sub_delims(byte) || unreserved(byte)
    }

    pub fn scheme(byte: u8) -> bool {
        alpha(byte) || digit(byte) || matches!(byte, b'-' | b'+' | b'.')
    }

    pub fn pchar(byte: u8) -> bool {
        unreserved(byte) || sub_delims(byte) || matches!(byte, b':' | b'@')
    }

    pub fn host(byte: u8) -> bool {
        unreserved(byte) || sub_delims(byte) || matches!(byte, b'[' | b':' | b']')
    }

    pub fn fragment(byte: u8) -> bool {
        pchar(byte) || matches!(byte, b'/' | b'?')
    }

    /// `CharacterClasses::QUERY` without `&` and `;`, and `%`.
    pub fn query_pair(byte: u8) -> bool {
        (pchar(byte) && !matches!(byte, b'&' | b';')) || matches!(byte, b'/' | b'?' | b'%')
    }
}

/// The character classes `encode_component` keeps; every other byte is percent-encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharClass {
    Scheme,
    Unreserved,
    Pchar,
    Host,
    /// `NormalizeCharacterClasses::REG_NAME`: a host that is not an IP literal.
    RegName,
    Fragment,

    /// `NormalizeCharacterClasses::QUERY`: also encodes a `%` that does not begin `%2B`.
    Query,

    ReservedAndUnreserved,

    /// `NormalizeByPosition::PCHAR`, which keeps `%`.
    PositionPchar,
    /// `NormalizeByPosition::QUERY_PAIR`, which keeps `%`. A `String` class built from
    /// `CharacterClasses::QUERY` without `&` and `;` becomes this one when `normalize_component`
    /// is given characters to leave encoded.
    PositionQueryPair,
    /// `NormalizeByPosition::FRAGMENT`, which keeps `%`.
    PositionFragment,
}

impl CharClass {
    fn escapes(self, bytes: &[u8], index: usize) -> bool {
        let byte = bytes[index];

        match self {
            CharClass::Scheme => !classes::scheme(byte),
            CharClass::Unreserved => !classes::unreserved(byte),
            CharClass::Pchar => !classes::pchar(byte),
            CharClass::Host => !classes::host(byte),
            CharClass::RegName => !(classes::unreserved(byte) || classes::sub_delims(byte)),
            CharClass::Fragment => !classes::fragment(byte),
            CharClass::ReservedAndUnreserved => !classes::reserved_and_unreserved(byte),
            CharClass::Query => {
                if !classes::query_pair(byte) {
                    return true;
                }

                // `%(?!2B|2b)`
                byte == b'%' && !matches!(bytes.get(index + 1..index + 3), Some(b"2B" | b"2b"))
            }
            CharClass::PositionPchar => !(classes::pchar(byte) || byte == b'%'),
            CharClass::PositionQueryPair => !classes::query_pair(byte),
            CharClass::PositionFragment => !(classes::fragment(byte) || byte == b'%'),
        }
    }
}

pub fn encode_component(component: &[u8], class: CharClass, upcase_encoded: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(component.len());

    for index in 0..component.len() {
        if class.escapes(component, index) {
            let byte = component[index];
            out.extend_from_slice(&[
                b'%',
                crate::vendor::hex::UPPER[usize::from(byte >> 4)],
                crate::vendor::hex::UPPER[usize::from(byte & 0x0f)],
            ]);
        } else {
            out.push(component[index]);
        }
    }

    if upcase_encoded.is_empty() {
        return out;
    }

    let mut upcased = Vec::with_capacity(out.len());
    let mut index = 0;
    while index < out.len() {
        let matched = out[index] == b'%'
            && out.get(index + 1..index + 3).is_some_and(|hex| {
                upcase_encoded.iter().any(|&byte| {
                    hex == [
                        crate::vendor::hex::LOWER[usize::from(byte >> 4)],
                        crate::vendor::hex::LOWER[usize::from(byte & 0x0f)],
                    ]
                })
            });

        if matched {
            upcased.push(b'%');
            upcased.extend(
                out[index + 1..index + 3]
                    .iter()
                    .map(|b| b.to_ascii_uppercase()),
            );
            index += 3;
        } else {
            upcased.push(out[index]);
            index += 1;
        }
    }

    upcased
}

/// Whether `bytes[index]` begins a `%[0-9A-Fa-f]{2}` triplet.
fn is_triplet(bytes: &[u8], index: usize) -> bool {
    bytes[index] == b'%'
        && bytes
            .get(index + 1..index + 3)
            .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
}

fn unencode_bytes(uri: &[u8], leave_encoded: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(uri.len());
    let mut index = 0;

    while index < uri.len() {
        if is_triplet(uri, index) {
            let byte = u8::from_str_radix(
                std::str::from_utf8(&uri[index + 1..index + 3]).expect("hex digits are ASCII"),
                16,
            )
            .expect("two hex digits fit in u8");

            if leave_encoded.contains(&byte) {
                out.extend_from_slice(&uri[index..index + 3]);
            } else {
                out.push(byte);
            }
            index += 3;
            continue;
        }

        out.push(uri[index]);
        index += 1;
    }

    out
}

pub fn unencode(uri: &[u8], leave_encoded: &[u8]) -> Result<Vec<u8>> {
    if std::str::from_utf8(uri).is_err() {
        return Err(Error::InvalidEncoding);
    }

    Ok(unencode_bytes(uri, leave_encoded))
}

/// `NormalizeByPosition::BARE_PERCENT`: a `%` that does not begin a triplet becomes `%25`.
fn escape_bare_percents(component: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(component.len());
    for index in 0..component.len() {
        if component[index] == b'%' && !is_triplet(component, index) {
            out.extend_from_slice(b"%25");
        } else {
            out.push(component[index]);
        }
    }
    out
}

/// `encoded.gsub(NormalizeByPosition::TRIPLET, &:upcase)`
fn upcase_triplets(mut encoded: Vec<u8>) -> Vec<u8> {
    let mut index = 0;
    while index < encoded.len() {
        if is_triplet(&encoded, index) {
            encoded[index + 1..index + 3].make_ascii_uppercase();
            index += 3;
        } else {
            index += 1;
        }
    }
    encoded
}

fn long_combining_run() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\p{M}\x{FF9E}\x{FF9F}]{31,}").expect("LONG_COMBINING_RUN is valid")
    })
}

/// `Addressable::UnicodeNormalization.normalize(string, :nfc)`: a run of more than 30
/// combining marks is kept as written.
fn unicode_nfc(text: &str, out: &mut String) {
    let mut last = 0;
    for run in long_combining_run().find_iter(text) {
        out.extend(text[last..run.start()].nfc());
        out.push_str(run.as_str());
        last = run.end();
    }
    out.extend(text[last..].nfc());
}

/// NFC between the delimiters `normalize_component` splits on: U+037E, which NFC would turn
/// into `;`, and, when `%` is left encoded, the triplets `unencode` kept.
fn nfc_between_delimiters(text: &str, keep_percent: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut part_start = 0;
    let mut index = 0;

    while index < bytes.len() {
        let delimiter = if keep_percent && is_triplet(bytes, index) {
            3
        } else if bytes[index..].starts_with("\u{37E}".as_bytes()) {
            '\u{37E}'.len_utf8()
        } else {
            0
        };

        if delimiter == 0 {
            index += 1;
            continue;
        }

        unicode_nfc(&text[part_start..index], &mut out);
        out.push_str(&text[index..index + delimiter]);
        index += delimiter;
        part_start = index;
    }
    unicode_nfc(&text[part_start..], &mut out);

    out
}

/// `URI.normalize_component` with a `Regexp` character class. When `leave_encoded` holds `%`,
/// the triplets in the component are kept, upcased, as written.
pub fn normalize_component(component: &[u8], class: CharClass, leave_encoded: &[u8]) -> Vec<u8> {
    let keep_percent = leave_encoded.contains(&b'%');
    let escaped;
    let component = if keep_percent {
        escaped = escape_bare_percents(component);
        escaped.as_slice()
    } else {
        component
    };
    let upcase_encoded: &[u8] = if keep_percent { b"" } else { leave_encoded };

    let unencoded = unencode_bytes(component, leave_encoded);
    let encoded = match std::str::from_utf8(&unencoded) {
        Ok(text) => encode_component(
            nfc_between_delimiters(text, keep_percent).as_bytes(),
            class,
            upcase_encoded,
        ),
        // Splitting invalid UTF-8 raises `ArgumentError`, which falls back to the unnormalized
        // text.
        Err(_) => encode_component(&unencoded, class, upcase_encoded),
    };

    if keep_percent {
        upcase_triplets(encoded)
    } else {
        encoded
    }
}

/// `URI.normalize_path`: RFC 3986 section 5.2.4 in one pass over the segments, then the
/// non-standard removal of leading dot segments.
pub fn normalize_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }

    let segments: Vec<&str> = path.split('/').collect();
    let last = segments.len() - 1;
    // The first segment is never removed by a parent reference.
    let mut output = vec![segments[0]];
    for (index, segment) in segments.iter().enumerate().skip(1) {
        match *segment {
            "." => {
                if index == last {
                    output.push("");
                }
            }
            ".." => {
                if output.len() > 1 {
                    output.pop();
                    if index == last {
                        output.push("");
                    }
                } else {
                    output.push("..");
                }
            }
            other => output.push(other),
        }
    }
    let normalized = output.join("/");

    let bytes = normalized.as_bytes();
    let mut start = 0;
    if normalized.starts_with('/') {
        if normalized == "/.." {
            return "/".to_owned();
        } else if normalized.starts_with("/../") {
            start = "..".len() + 1;
        }
    } else {
        while bytes.get(start) == Some(&b'.') {
            start += 1;
            if bytes.get(start) == Some(&b'.') {
                start += 1;
            }
            if bytes.get(start) == Some(&b'/') {
                start += 1;
            }
        }
    }

    normalized[start..].to_owned()
}

/// `NormalizeByPosition.query_pair`
fn normalize_query_pair(pair: &str) -> String {
    let normalize = |component: &str, leave_encoded: &[u8]| {
        String::from_utf8(normalize_component(
            component.as_bytes(),
            CharClass::PositionQueryPair,
            leave_encoded,
        ))
        .expect("normalize_component returns ASCII")
    };

    match pair.split_once('=') {
        // `LEAVE_IN_QUERY_NAME` and `LEAVE_IN_QUERY_VALUE`
        Some((name, value)) => format!(
            "{}={}",
            normalize(name, b"&;+=%"),
            normalize(value, b"&;+%")
        ),
        None => normalize(pair, b"&;+=%"),
    }
}

/// `NormalizeByPosition.encode_relative_colons`: a colon in the first segment of a relative
/// path would read as a scheme.
fn encode_relative_colons(path: String, scheme: Option<&str>) -> String {
    if scheme.is_some() || path.starts_with('/') {
        return path;
    }

    let first = path.find('/').unwrap_or(path.len());
    format!("{}{}", path[..first].replace(':', "%3A"), &path[first..])
}

/// `LARGEST_PORT`, Ruby's largest `Fixnum`.
const LARGEST_PORT: &str = "4611686018427387903";

/// `LARGEST_TRANSPORT_PORT`
const LARGEST_TRANSPORT_PORT: u32 = 65535;

const PORT_MAPPING: &[(&str, u32)] = &[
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

fn default_port(scheme: &str) -> Option<u32> {
    PORT_MAPPING
        .iter()
        .find(|(name, _)| *name == scheme)
        .map(|(_, port)| *port)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uri {
    scheme: Option<String>,
    user: Option<String>,
    password: Option<String>,
    host: Option<String>,

    port: Option<String>,

    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Components {
    pub scheme: Option<String>,
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: Option<String>,

    pub port: Option<String>,
    pub path: Option<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

fn uri_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();

    RE.get_or_init(|| {
        Regex::new(r"(?m)^(([^:/?#]+):)?(//([^/?#]*))?([^?#]*)(\?([^#]*))?(#(.*))?$")
            .expect("URIREGEX is valid")
    })
}

fn scheme_format() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\A[a-z][a-z0-9.+\-]*\z").expect("scheme format is valid"))
}

fn ssh_svn() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^\s*ssh\+svn\s*$").expect("ssh+svn is valid"))
}

fn userinfo_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^([^\[\]]*)@").expect("userinfo prefix is valid"))
}

fn trailing_port() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?ms):([^:@\[\]]*?)$").expect("trailing port is valid"))
}

/// `NORMPATH` (`/^(?!\/)[^\/:]*:.*$/`): from the start of some line, a colon comes before any
/// slash.
fn normpath(path: &str) -> bool {
    let mut line_starts =
        std::iter::once(0).chain(path.match_indices('\n').map(|(index, _)| index + 1));

    line_starts.any(|start| {
        let rest = &path[start..];
        !rest.starts_with('/')
            && rest
                .find([':', '/'])
                .is_some_and(|index| rest.as_bytes()[index] == b':')
    })
}

/// `IPV_FUTURE`
fn ipv_future() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\A[vV][0-9A-Fa-f]+\.[A-Za-z0-9\-._~!$&'()*+,;=:]+\z")
            .expect("IPV_FUTURE is valid")
    })
}

/// `IPV4_ADDRESS`: four `DEC_OCTET`s.
fn ipv4_address(address: &str) -> bool {
    let octets: Vec<&str> = address.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|octet| {
            (1..=3).contains(&octet.len())
                && octet.bytes().all(|byte| byte.is_ascii_digit())
                && (octet.len() == 1 || !octet.starts_with('0'))
                && octet.parse::<u16>().is_ok_and(|value| value <= 255)
        })
}

/// `#ipv6_address?`: RFC 3986's `IPv6address`.
fn ipv6_address(address: &str) -> bool {
    if address.is_empty() {
        return false;
    }
    let halves: Vec<&str> = address.split("::").collect();
    if halves.len() > 2 {
        return false;
    }
    let mut halves: Vec<Vec<&str>> = halves
        .into_iter()
        .map(|half| {
            if half.is_empty() {
                Vec::new()
            } else {
                half.split(':').collect()
            }
        })
        .collect();

    let mut groups = 0;
    let last = halves.last_mut().expect("split returns a piece");
    if let Some(tail) = last.last().filter(|tail| tail.contains('.')) {
        if !ipv4_address(tail) {
            return false;
        }
        last.pop();
        groups = 2;
    }

    let pieces: Vec<&str> = halves.iter().flatten().copied().collect();
    // `IPV6_PIECE`
    if !pieces.iter().all(|piece| {
        (1..=4).contains(&piece.len()) && piece.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        return false;
    }
    groups += pieces.len();

    if halves.len() == 2 {
        groups <= 7
    } else {
        groups == 8
    }
}

/// `#ip_literal?`: brackets around an IPv6 address or an IPvFuture literal.
fn ip_literal(host: &str) -> bool {
    let Some(inner) = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .filter(|inner| !inner.contains(['[', ']']))
    else {
        return false;
    };

    ipv_future().is_match(inner) || ipv6_address(inner)
}

impl Uri {
    pub fn scheme(&self) -> Option<&str> {
        self.scheme.as_deref()
    }

    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    pub fn port(&self) -> Option<&str> {
        self.port.as_deref()
    }

    pub fn port_number(&self) -> Option<u32> {
        self.port.as_deref()?.parse().ok()
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// `#query_values` (as a Hash): `None` without a query; a later repeat of a key replaces
    /// its value in place; a key without `=` maps to `None`. `+` reads as a space in keys and
    /// values when the normalized scheme is http, https or absent.
    pub fn query_values(&self) -> Option<indexmap::IndexMap<String, Option<String>>> {
        let query = self.query.as_deref()?;
        let form_encoded = matches!(
            self.normalized_scheme().as_deref(),
            None | Some("http" | "https")
        );
        let unencode = |value: &str| {
            let value = if form_encoded {
                value.replace('+', " ")
            } else {
                value.to_owned()
            };
            String::from_utf8_lossy(&unencode_bytes(value.as_bytes(), b"")).into_owned()
        };
        let mut values = indexmap::IndexMap::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = match pair.split_once('=') {
                Some((key, value)) => (key, Some(value)),
                None => (pair, None),
            };
            values.insert(unencode(key), value.map(unencode));
        }
        Some(values)
    }

    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }

    pub fn hostname(&self) -> Option<&str> {
        let host = self.host.as_deref()?;

        Some(
            match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
                Some(inner) => inner,
                None => host,
            },
        )
    }

    pub fn new(components: Components) -> Result<Self> {
        let Components {
            scheme,
            user,
            password,
            host,
            port,
            path,
            query,
            fragment,
        } = components;

        let mut uri = Uri {
            scheme: None,
            user: None,
            password: None,
            host: None,
            port: None,
            path: String::new(),
            query: None,
            fragment: None,
        };

        if let Some(scheme) = scheme {
            uri.set_scheme(&scheme)?;
        }
        if let Some(user) = user {
            uri.assign_user(&user);
        }
        if let Some(password) = password {
            uri.assign_password(&password);
        }
        if let Some(host) = host {
            uri.host = Some(host);
        }
        if let Some(port) = port {
            uri.set_port_string(&port)?;
        }
        if let Some(path) = path {
            uri.set_path(&path);
        }
        if let Some(query) = query {
            uri.query = Some(query);
        }
        if let Some(fragment) = fragment {
            uri.fragment = Some(fragment);
        }

        uri.validate()?;

        uri.check_serializable()?;

        Ok(uri)
    }

    fn with_authority(
        scheme: Option<String>,
        authority: Option<String>,
        path: Option<String>,
        query: Option<String>,
        fragment: Option<String>,
    ) -> Result<Self> {
        let mut uri = Uri {
            scheme: None,
            user: None,
            password: None,
            host: None,
            port: None,
            path: String::new(),
            query: None,
            fragment: None,
        };

        if let Some(scheme) = scheme {
            uri.set_scheme(&scheme)?;
        }
        if let Some(authority) = authority {
            let (user, password, host, port) = split_authority(&authority);

            if let Some(password) = password {
                uri.assign_password(&password);
            }
            if let Some(user) = user {
                uri.assign_user(&user);
            }
            uri.host = Some(host);
            if let Some(port) = port {
                uri.set_port_string(&port)?;
            }
        }
        if let Some(path) = path {
            uri.set_path(&path);
        }
        if let Some(query) = query {
            uri.query = Some(query);
        }
        if let Some(fragment) = fragment {
            uri.fragment = Some(fragment);
        }

        uri.validate()?;
        uri.check_serializable()?;

        Ok(uri)
    }

    pub fn parse(uri: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(uri).map_err(|_| Error::InvalidEncoding)?;

        let captures = uri_regex()
            .captures(text)
            .expect("URIREGEX matches every string");

        let scheme = captures.get(2).map(|m| m.as_str().to_owned());
        let authority = captures.get(4).map(|m| m.as_str().to_owned());
        let path = captures.get(5).map(|m| m.as_str().to_owned());
        let query = captures.get(7).map(|m| m.as_str().to_owned());
        let fragment = captures.get(9).map(|m| m.as_str().to_owned());

        let (user, password, host, port) = match authority.as_deref() {
            Some(authority) => {
                let (user, password, host, port) = split_authority(authority);
                (user, password, Some(host), port)
            }
            None => (None, None, None, None),
        };

        let mut uri = Uri {
            scheme: None,
            user: None,
            password: None,
            host: None,
            port: None,
            path: String::new(),
            query: None,
            fragment: None,
        };

        if let Some(scheme) = scheme {
            uri.set_scheme(&scheme)?;
        }
        if let Some(user) = user {
            uri.assign_user(&user);
        }
        if let Some(password) = password {
            uri.assign_password(&password);
        }
        if let Some(host) = host {
            uri.host = Some(host);
        }
        if let Some(port) = port {
            uri.set_port_string(&port)?;
        }
        if let Some(path) = path {
            uri.set_path(&path);
        }
        if let Some(query) = query {
            uri.query = Some(query);
        }
        if let Some(fragment) = fragment {
            uri.fragment = Some(fragment);
        }

        uri.validate()?;
        uri.check_serializable()?;

        Ok(uri)
    }

    pub fn parse_str(uri: &str) -> Result<Self> {
        Uri::parse(uri.as_bytes())
    }

    pub fn set_scheme(&mut self, scheme: &str) -> Result<()> {
        if !scheme_format().is_match(scheme) {
            return Err(Error::InvalidUri);
        }

        self.scheme = if ruby_strip(scheme).is_empty() {
            None
        } else {
            Some(scheme.to_owned())
        };

        Ok(())
    }

    /// `#user=`: assigns the user, then validates the URI.
    pub fn set_user(&mut self, user: &str) -> Result<()> {
        self.assign_user(user);
        self.validate()
    }

    /// `#password=`: assigns the password (and an empty user if there is none), then validates.
    pub fn set_password(&mut self, password: &str) -> Result<()> {
        self.assign_password(password);
        self.validate()
    }

    /// `#user=` inside `defer_validation`, while a URI is being built.
    fn assign_user(&mut self, user: &str) {
        self.user = Some(user.to_owned());
    }

    /// `#password=` inside `defer_validation`, while a URI is being built.
    fn assign_password(&mut self, password: &str) {
        self.password = Some(password.to_owned());

        if self.user.is_none() {
            self.user = Some(String::new());
        }
    }

    /// `#port=` with a `String`. The port is kept as its digits without leading zeros; `0` is
    /// no port.
    fn set_port_string(&mut self, port: &str) -> Result<()> {
        let decoded = unencode_bytes(port.as_bytes(), b"");
        let decoded = String::from_utf8(decoded).map_err(|_| Error::InvalidUri)?;

        if decoded.is_empty() || !decoded.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::InvalidUri);
        }

        let digits = decoded.trim_start_matches('0');
        if digits.len() > LARGEST_PORT.len()
            || (digits.len() == LARGEST_PORT.len() && digits > LARGEST_PORT)
        {
            return Err(Error::InvalidUri);
        }

        self.port = (!digits.is_empty()).then(|| digits.to_owned());

        Ok(())
    }

    pub fn set_path(&mut self, path: &str) {
        let mut path = path.to_owned();

        if !path.is_empty() && !path.starts_with('/') && self.host.is_some() {
            path.insert(0, '/');
        }

        self.path = path;
    }

    pub fn set_query(&mut self, query: Option<&str>) {
        self.query = query.map(str::to_owned);
    }

    pub fn set_fragment(&mut self, fragment: Option<&str>) {
        self.fragment = fragment.map(str::to_owned);
    }

    fn ip_based(&self) -> bool {
        match &self.scheme {
            Some(scheme) => default_port(&ruby_strip(scheme).to_lowercase()).is_some(),
            None => false,
        }
    }

    fn validate(&self) -> Result<()> {
        if self.scheme.is_some()
            && self.ip_based()
            && self.host.as_deref().unwrap_or("").is_empty()
            && self.path.is_empty()
        {
            return Err(Error::InvalidUri);
        }

        if let Some(port) = &self.port {
            let out_of_range = !port
                .parse::<u32>()
                .is_ok_and(|port| port <= LARGEST_TRANSPORT_PORT);
            if out_of_range
                && self
                    .normalized_scheme()
                    .is_some_and(|scheme| default_port(&scheme).is_some())
            {
                return Err(Error::InvalidUri);
            }
        }

        if self.host.is_none()
            && (self.port.is_some() || self.user.is_some() || self.password.is_some())
        {
            return Err(Error::InvalidUri);
        }

        if !self.path.is_empty() && !self.path.starts_with('/') && self.authority().is_some() {
            return Err(Error::InvalidUri);
        }

        if self.path.starts_with("//") && self.authority().is_none() {
            return Err(Error::InvalidUri);
        }

        if let Some(host) = &self.host {
            if host.chars().any(|c| {
                matches!(
                    c,
                    '<' | '>' | '{' | '}' | '/' | '\\' | '?' | '#' | '@' | '"'
                ) || c.is_whitespace()
            }) {
                return Err(Error::InvalidUri);
            }

            if host.contains(['[', ']']) && !ip_literal(host) {
                return Err(Error::InvalidUri);
            }

            if host.contains(':') && !host.starts_with('[') {
                return Err(Error::InvalidUri);
            }
        }

        if self
            .user
            .as_deref()
            .is_some_and(|user| user.contains(['/', '?', '#', '[', ']', '\\', ':']))
        {
            return Err(Error::InvalidUri);
        }

        if self
            .password
            .as_deref()
            .is_some_and(|password| password.contains(['/', '?', '#', '[', ']', '\\']))
        {
            return Err(Error::InvalidUri);
        }

        Ok(())
    }

    fn check_serializable(&self) -> Result<()> {
        if self.scheme.is_none() && !self.path.is_empty() && normpath(&self.path) {
            return Err(Error::InvalidUri);
        }

        Ok(())
    }

    fn userinfo(&self) -> Option<String> {
        match (&self.user, &self.password) {
            (Some(user), Some(password)) => Some(format!("{user}:{password}")),
            (Some(user), None) => Some(user.clone()),
            _ => None,
        }
    }

    pub fn authority(&self) -> Option<String> {
        let host = self.host.as_ref()?;

        let mut authority = String::new();
        if let Some(userinfo) = self.userinfo() {
            authority.push_str(&userinfo);
            authority.push('@');
        }
        authority.push_str(host);
        if let Some(port) = &self.port {
            authority.push(':');
            authority.push_str(port);
        }

        Some(authority)
    }

    pub fn normalized_scheme(&self) -> Option<String> {
        let scheme = self.scheme.as_ref()?;

        if ssh_svn().is_match(scheme) {
            return Some("svn+ssh".to_owned());
        }

        let normalized = normalize_component(
            ruby_strip(scheme).to_lowercase().as_bytes(),
            CharClass::Scheme,
            b"",
        );

        Some(String::from_utf8(normalized).expect("normalize_component returns ASCII"))
    }

    pub fn normalized_user(&self) -> Option<String> {
        let user = self.user.as_ref()?;

        let http_like = self
            .normalized_scheme()
            .is_some_and(|scheme| scheme.contains("http"));

        if http_like
            && ruby_strip(user).is_empty()
            && self
                .password
                .as_ref()
                .is_none_or(|password| ruby_strip(password).is_empty())
        {
            return None;
        }

        let normalized =
            normalize_component(ruby_strip(user).as_bytes(), CharClass::Unreserved, b"");

        Some(String::from_utf8(normalized).expect("normalize_component returns ASCII"))
    }

    pub fn normalized_password(&self) -> Option<String> {
        let password = self.password.as_ref()?;

        let http_like = self
            .normalized_scheme()
            .is_some_and(|scheme| scheme.contains("http"));

        if http_like
            && ruby_strip(password).is_empty()
            && self
                .user
                .as_ref()
                .is_none_or(|user| ruby_strip(user).is_empty())
        {
            return None;
        }

        let normalized =
            normalize_component(ruby_strip(password).as_bytes(), CharClass::Unreserved, b"");

        Some(String::from_utf8(normalized).expect("normalize_component returns ASCII"))
    }

    fn normalized_userinfo(&self) -> Option<String> {
        match (self.normalized_user(), self.normalized_password()) {
            (Some(user), Some(password)) => Some(format!("{user}:{password}")),
            (Some(user), None) => Some(user),
            _ => None,
        }
    }

    /// `#normalized_host`. A host IDNA rejects is kept, with ASCII letters lowercased, and a
    /// host that decodes to invalid UTF-8 keeps its escapes.
    pub fn normalized_host(&self) -> Option<String> {
        let host = self.host.as_ref()?;

        let stripped = ruby_strip(host);
        if stripped.is_empty() {
            return Some(String::new());
        }

        let lowercased = ruby_downcase(stripped);
        let mut result = match String::from_utf8(unencode_bytes(lowercased.as_bytes(), b"")) {
            Ok(unencoded) => match idna2003::to_ascii(&ruby_downcase(&unencoded)) {
                Ok(ascii) => ascii.replace('%', "%25"),
                // `rescue *IDNA::CONVERSION_ERRORS`: `host.strip.tr("A-Z", "a-z")`
                Err(_) => stripped.to_ascii_lowercase(),
            },
            Err(_) => lowercased,
        };

        // `/[^\.]\.\z/`
        if result
            .strip_suffix('.')
            .and_then(|body| body.chars().next_back())
            .is_some_and(|before| before != '.')
        {
            result.pop();
        }

        // `IP_LITERAL` (`/\A\[.*\]\z/m`) is matched against the host as written.
        let class = if host.len() >= 2 && host.starts_with('[') && host.ends_with(']') {
            CharClass::Host
        } else {
            CharClass::RegName
        };

        Some(
            String::from_utf8(normalize_component(result.as_bytes(), class, b""))
                .expect("normalize_component returns ASCII"),
        )
    }

    pub fn normalized_port(&self) -> Option<String> {
        let port = self.port.as_ref()?;

        let default = self
            .normalized_scheme()
            .and_then(|scheme| default_port(&scheme))
            .map(|default| default.to_string());

        match default.as_deref() == Some(port.as_str()) {
            true => None,
            false => Some(port.clone()),
        }
    }

    pub fn normalized_site(&self) -> Option<String> {
        let (Some(scheme), Some(host)) = (self.normalized_scheme(), self.normalized_host()) else {
            return None;
        };
        let mut site = format!("{scheme}://{host}");
        if let Some(port) = self.normalized_port() {
            site.push(':');
            site.push_str(&port);
        }
        Some(site)
    }

    fn normalized_authority(&self) -> Option<String> {
        self.authority()?;

        let mut authority = String::new();
        if let Some(userinfo) = self.normalized_userinfo() {
            authority.push_str(&userinfo);
            authority.push('@');
        }
        authority.push_str(&self.normalized_host().unwrap_or_default());
        if let Some(port) = self.normalized_port() {
            authority.push(':');
            authority.push_str(&port);
        }

        Some(authority)
    }

    pub fn normalized_path(&self) -> String {
        // `LEAVE_IN_SEGMENT`
        let segments: Vec<String> = ruby_strip(&self.path)
            .split('/')
            .map(|segment| {
                String::from_utf8(normalize_component(
                    segment.as_bytes(),
                    CharClass::PositionPchar,
                    b"%",
                ))
                .expect("normalize_component returns ASCII")
            })
            .collect();

        let result = encode_relative_colons(normalize_path(&segments.join("/")), self.scheme());

        if result.is_empty()
            && self
                .normalized_scheme()
                .is_some_and(|s| matches!(s.as_str(), "http" | "https" | "ftp" | "tftp"))
        {
            return "/".to_owned();
        }

        result
    }

    pub fn normalized_query(&self) -> Option<String> {
        let query = self.query.as_ref()?;

        let component = query
            .split('&')
            .map(normalize_query_pair)
            .collect::<Vec<_>>()
            .join("&");

        if component.is_empty() {
            None
        } else {
            Some(component)
        }
    }

    pub fn normalized_fragment(&self) -> Option<String> {
        let fragment = self.fragment.as_ref()?;

        // `LEAVE_IN_FRAGMENT`
        let normalized = String::from_utf8(normalize_component(
            fragment.as_bytes(),
            CharClass::PositionFragment,
            b"%",
        ))
        .expect("normalize_component returns ASCII");

        if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        }
    }

    pub fn normalize(&self) -> Result<Uri> {
        if self.normalized_scheme().as_deref() == Some("feed") {
            let serialized = self.to_s();
            if let Some(inner) = feed_http().captures(&serialized).and_then(|c| c.get(1)) {
                return Uri::parse_str(inner.as_str())?.normalize();
            }
        }

        Uri::with_authority(
            self.normalized_scheme(),
            self.normalized_authority(),
            Some(self.normalized_path()),
            self.normalized_query(),
            self.normalized_fragment(),
        )
    }

    /// `#display_uri`: the normalized URI, its host in Unicode.
    pub fn display_uri(&self) -> Result<Uri> {
        let mut display_uri = self.normalize()?;
        if let Some(host) = display_uri.host.take() {
            display_uri.host = Some(idna2003::to_unicode(&host));
            display_uri.validate()?;
        }
        Ok(display_uri)
    }

    pub fn join(&self, reference: &Uri) -> Result<Uri> {
        if reference.to_s().is_empty() {
            return Ok(self.clone());
        }

        struct Resolved {
            scheme: Option<String>,
            user: Option<String>,
            password: Option<String>,
            host: Option<String>,
            port: Option<String>,
            path: String,
            query: Option<String>,
        }

        let resolved = if reference.scheme.is_some() {
            Resolved {
                scheme: reference.scheme.clone(),
                user: reference.user.clone(),
                password: reference.password.clone(),
                host: reference.host.clone(),
                port: reference.port.clone(),
                path: normalize_path(&reference.path),
                query: reference.query.clone(),
            }
        } else if reference.authority().is_some() {
            Resolved {
                scheme: self.scheme.clone(),
                user: reference.user.clone(),
                password: reference.password.clone(),
                host: reference.host.clone(),
                port: reference.port.clone(),
                path: normalize_path(&reference.path),
                query: reference.query.clone(),
            }
        } else {
            let (path, query) = if reference.path.is_empty() {
                let query = match &reference.query {
                    Some(query) => Some(query.clone()),
                    None => self.query.clone(),
                };

                (self.path.clone(), query)
            } else if reference.path.starts_with('/') {
                (normalize_path(&reference.path), reference.query.clone())
            } else {
                let mut base_path = normalize_path(&self.path);

                base_path = if base_path.contains('/') {
                    last_segment().replace_all(&base_path, "/").into_owned()
                } else {
                    String::new()
                };

                if base_path.is_empty() && self.authority().is_some() {
                    base_path = "/".to_owned();
                }

                (
                    normalize_path(&format!("{base_path}{}", reference.path)),
                    reference.query.clone(),
                )
            };

            Resolved {
                scheme: self.scheme.clone(),
                user: self.user.clone(),
                password: self.password.clone(),
                host: self.host.clone(),
                port: self.port.clone(),
                path,
                query,
            }
        };

        let Resolved {
            scheme: joined_scheme,
            user: joined_user,
            password: joined_password,
            host: joined_host,
            port: joined_port,
            path: joined_path,
            query: joined_query,
        } = resolved;

        Uri::new(Components {
            scheme: joined_scheme,
            user: joined_user,
            password: joined_password,
            host: joined_host,
            port: joined_port,
            path: Some(joined_path),
            query: joined_query,
            fragment: reference.fragment.clone(),
        })
    }

    pub fn to_s(&self) -> String {
        let mut out = String::new();

        if let Some(scheme) = &self.scheme {
            out.push_str(scheme);
            out.push(':');
        }
        if let Some(authority) = self.authority() {
            out.push_str("//");
            out.push_str(&authority);
        }
        out.push_str(&self.path);
        if let Some(query) = &self.query {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = &self.fragment {
            out.push('#');
            out.push_str(fragment);
        }

        out
    }
}

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_s())
    }
}

fn feed_http() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^feed:/*(http:/*.*)").expect("feed regex is valid"))
}

fn last_segment() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/[^/]+$").expect("last segment is valid"))
}

fn split_authority(authority: &str) -> (Option<String>, Option<String>, String, Option<String>) {
    let mut user = None;
    let mut password = None;

    if let Some(captures) = userinfo_prefix().captures(authority) {
        let userinfo = ruby_strip(
            captures
                .get(1)
                .expect("group 1 always participates")
                .as_str(),
        );

        let (u, p) = match userinfo.find(':') {
            Some(index) => (&userinfo[..index], Some(userinfo[index + 1..].to_owned())),
            None => (userinfo, None),
        };

        user = Some(u.to_owned());

        password = p.map(|p| match p.find('\n') {
            Some(index) => p[..index].to_owned(),
            None => p,
        });
    }

    let without_userinfo = userinfo_prefix().replace(authority, "");
    let host = trailing_port().replace(&without_userinfo, "").into_owned();

    let port = trailing_port()
        .captures(authority)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
        .filter(|port| !port.is_empty());

    (user, password, host, port)
}

#[cfg(test)]
mod tests {

    #[test]
    fn query_values_match_addressable() {
        // Outputs of `Addressable::URI.parse(url).query_values`.
        let values = |url: &str| {
            Uri::parse_str(url)
                .unwrap()
                .query_values()
                .map(|values| values.into_iter().collect::<Vec<_>>())
        };
        let some = |value: &str| Some(value.to_owned());
        assert_eq!(
            values("https://x.example/a?a=1&b=a+b%20c&&a=2&k"),
            Some(vec![
                ("a".to_owned(), some("2")),
                ("b".to_owned(), some("a b c")),
                ("k".to_owned(), None),
            ])
        );
        assert_eq!(
            values("myapp://cb?b=a+b&c=%41"),
            Some(vec![
                ("b".to_owned(), some("a+b")),
                ("c".to_owned(), some("A"))
            ])
        );
        assert_eq!(values("https://x.example/a"), None);
        assert_eq!(values("https://x.example/a?"), Some(Vec::new()));
    }

    use super::*;

    fn parse(uri: &str) -> Uri {
        Uri::parse_str(uri).unwrap_or_else(|err| panic!("{uri:?} should parse, got {err:?}"))
    }

    fn normalized(uri: &str) -> String {
        parse(uri)
            .normalize()
            .unwrap_or_else(|err| panic!("{uri:?} should normalize, got {err:?}"))
            .to_s()
    }

    #[test]
    fn parses_the_rfc_example() {
        let uri = parse("http://user:pass@example.com:8080/a/b?q=1#f");

        assert_eq!(uri.scheme(), Some("http"));
        assert_eq!(uri.user(), Some("user"));
        assert_eq!(uri.password(), Some("pass"));
        assert_eq!(uri.host(), Some("example.com"));
        assert_eq!(uri.port(), Some("8080"));
        assert_eq!(uri.path(), "/a/b");
        assert_eq!(uri.query(), Some("q=1"));
        assert_eq!(uri.fragment(), Some("f"));
    }

    #[test]
    fn a_default_port_is_elided_by_normalization() {
        assert_eq!(normalized("http://example.com:80/"), "http://example.com/");
        assert_eq!(
            normalized("https://example.com:443/"),
            "https://example.com/"
        );

        assert_eq!(
            normalized("https://example.com:80/"),
            "https://example.com:80/"
        );
    }

    #[test]
    fn unencode_rejects_invalid_utf8_but_normalize_component_does_not() {
        assert_eq!(unencode(b"a\xFFb", b""), Err(Error::InvalidEncoding));
        assert_eq!(
            normalize_component(b"a\xFFb", CharClass::Pchar, b""),
            b"a%FFb"
        );
    }

    #[test]
    fn parse_rejects_invalid_utf8() {
        assert_eq!(Uri::parse(b"http://a/\xFF"), Err(Error::InvalidEncoding));
    }

    #[test]
    fn a_newline_truncates_the_fragment() {
        let uri = parse("http://a/b#f\nrag");

        assert_eq!(uri.fragment(), Some("f"));
        assert_eq!(uri.to_s(), "http://a/b#f");
    }

    #[test]
    fn a_host_may_not_contain_unicode_whitespace() {
        assert!(Uri::parse_str("http://a\u{a0}b.com/").is_err());

        assert!(Uri::parse_str("http://a\u{0}b.com/").is_ok());
        assert!(Uri::parse_str("http://a\u{200b}b.com/").is_ok());
    }

    #[test]
    fn resolves_the_rfc_3986_examples() {
        let base = parse("http://a/b/c/d;p?q");

        for (reference, expected) in [
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q#s"),
            ("../g", "http://a/b/g"),
            ("../../g", "http://a/g"),
        ] {
            let joined = base.join(&parse(reference)).expect("joins");
            assert_eq!(joined.to_s(), expected, "base + {reference:?}");
        }
    }

    #[test]
    fn a_protocol_relative_reference_replaces_the_host() {
        let base = parse("https://example.com/page");
        let joined = base.join(&parse("//evil.com/x")).expect("joins");

        assert_eq!(joined.host(), Some("evil.com"));
        assert_eq!(joined.to_s(), "https://evil.com/x");
    }

    #[test]
    fn dotted_segments_cannot_escape_the_root() {
        assert_eq!(normalize_path("/../../a"), "/a");
        assert_eq!(normalize_path("../a"), "a");
        assert_eq!(normalize_path("/a/b/../../../c"), "/c");
    }

    #[test]
    fn an_empty_reference_returns_the_base_unchanged() {
        let base = parse("http://a/b/c/d;p?q");

        assert_eq!(
            base.join(&parse("")).expect("joins").to_s(),
            "http://a/b/c/d;p?q"
        );
    }

    #[test]
    fn feed_urls_are_unwrapped() {
        assert_eq!(
            normalized("feed:http://example.com/x"),
            "http://example.com/x"
        );
    }

    #[test]
    fn an_empty_host_keeps_its_slashes() {
        assert_eq!(parse("http:///p").to_s(), "http:///p");
        assert_eq!(parse("http:///p").authority().as_deref(), Some(""));
    }

    #[test]
    fn a_password_without_a_user_gets_an_empty_user() {
        let uri = Uri::new(Components {
            password: Some("p".to_owned()),
            host: Some("a".to_owned()),
            ..Components::default()
        })
        .expect("constructs");

        assert_eq!(uri.user(), Some(""));
        assert_eq!(uri.normalized_userinfo().as_deref(), Some(":p"));
    }

    #[test]
    fn the_http_userinfo_rule_matches_any_scheme_containing_http() {
        let http_like = Uri::new(Components {
            scheme: Some("xhttpy".to_owned()),
            host: Some("a".to_owned()),
            user: Some(String::new()),
            password: Some(String::new()),
            ..Components::default()
        })
        .expect("constructs");
        assert_eq!(http_like.normalized_userinfo(), None);

        let other = Uri::new(Components {
            scheme: Some("ftp".to_owned()),
            host: Some("a".to_owned()),
            user: Some(String::new()),
            password: Some(String::new()),
            ..Components::default()
        })
        .expect("constructs");
        assert_eq!(other.normalized_userinfo().as_deref(), Some(":"));
    }
}
