use std::fmt;

use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SslObject {
    pub cert: Option<String>,
    pub key: Option<String>,
    pub ca: Option<String>,
    pub reject_unauthorized: Option<bool>,
    pub check_server_identity: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ssl {
    Bool(bool),
    Object(SslObject),
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedConnectionString {
    pub user: Option<String>,
    pub password: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub database: Option<String>,
    pub options: Option<String>,
    pub ssl: Option<Ssl>,
    pub client_encoding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

fn encode_uri(str: &str) -> String {
    const KEEP: &str = ";,/?:@&=+$-_.!~*'()#";
    let mut out = String::with_capacity(str.len());
    for byte in str.bytes() {
        let c = byte as char;
        if c.is_ascii_alphanumeric() || KEEP.contains(c) {
            out.push(c);
        } else {
            mastodon_core::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

fn decode_hex(bytes: &[u8], i: usize) -> Option<u8> {
    let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
    if hex.len() == 2 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        u8::from_str_radix(hex, 16).ok()
    } else {
        None
    }
}

fn decode_uri_component(str: &str) -> String {
    let bytes = str.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(decoded) = decode_hex(bytes, i) {
                out.push(decoded);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_uri(str: &str) -> String {
    const PRESERVED: [u8; 11] = *b";/?:@&=+$,#";

    let bytes = str.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(decoded) = decode_hex(bytes, i) {
                if PRESERVED.contains(&decoded) {
                    out.extend_from_slice(&bytes[i..i + 3]);
                } else {
                    out.push(decoded);
                }
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn needs_encoding(str: &str) -> bool {
    let bytes = str.as_bytes();
    for (i, &byte) in bytes.iter().enumerate() {
        if byte == b' ' {
            return true;
        }
        if byte == b'%' {
            match (bytes.get(i + 1), bytes.get(i + 2)) {
                (Some(a), _) if !a.is_ascii_hexdigit() => return true,
                (Some(a), Some(b)) if a.is_ascii_hexdigit() && !b.is_ascii_hexdigit() => {
                    return true
                }
                _ => {}
            }
        }
    }
    false
}

fn restore_double_encoded(str: &str) -> String {
    let bytes = str.as_bytes();
    let mut out = String::with_capacity(str.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"%25") {
            if let (Some(a), Some(b)) = (bytes.get(i + 3), bytes.get(i + 4)) {
                if a.is_ascii_digit() && b.is_ascii_digit() {
                    out.push('%');
                    out.push(*a as char);
                    out.push(*b as char);
                    i += 5;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn read_file(path: &str) -> Result<String, ParseError> {
    std::fs::read_to_string(path).map_err(|err| ParseError(format!("Failed to read {path}: {err}")))
}

pub fn parse(str: &str, use_libpq_compat: bool) -> Result<ParsedConnectionString, ParseError> {
    if str.starts_with('/') {
        let mut config = str.split(' ');
        return Ok(ParsedConnectionString {
            host: config.next().map(String::from),
            database: config.next().map(String::from),
            ..Default::default()
        });
    }

    let str = if needs_encoding(str) {
        restore_double_encoded(&encode_uri(str))
    } else {
        str.to_string()
    };

    let base = Url::parse("postgres://base").expect("base URL is valid");
    let (result, dummy_host) = match Url::options().base_url(Some(&base)).parse(&str) {
        Ok(url) => (url, false),
        Err(_) => {
            let url = Url::options()
                .base_url(Some(&base))
                .parse(&str.replacen("@/", "@___DUMMY___/", 1))
                .map_err(|err| {
                    ParseError(format!(
                        "Invalid connection string: {err} (input *****REDACTED*****)"
                    ))
                })?;
            (url, true)
        }
    };

    let mut config = ParsedConnectionString::default();
    let mut ssl_param: Option<String> = None;
    let mut sslmode: Option<String> = None;
    let mut sslcert: Option<String> = None;
    let mut sslkey: Option<String> = None;
    let mut sslrootcert: Option<String> = None;
    let mut uselibpqcompat: Option<String> = None;

    for (key, value) in result.query_pairs() {
        let value = value.into_owned();
        match key.as_ref() {
            "user" => config.user = Some(value),
            "password" => config.password = Some(value),
            "host" => config.host = Some(value),
            "port" => config.port = Some(value),
            "database" => config.database = Some(value),
            "options" => config.options = Some(value),
            "client_encoding" => config.client_encoding = Some(value),
            "ssl" => ssl_param = Some(value),
            "sslmode" => sslmode = Some(value),
            "sslcert" => sslcert = Some(value),
            "sslkey" => sslkey = Some(value),
            "sslrootcert" => sslrootcert = Some(value),
            "uselibpqcompat" => uselibpqcompat = Some(value),
            _ => {}
        }
    }

    if config.user.as_deref().unwrap_or_default().is_empty() {
        config.user = Some(decode_uri_component(result.username()));
    }
    if config.password.as_deref().unwrap_or_default().is_empty() {
        config.password = Some(decode_uri_component(result.password().unwrap_or_default()));
    }

    if result.scheme() == "socket" {
        config.host = Some(decode_uri(result.path()));
        config.database = result
            .query_pairs()
            .find(|(key, _)| key == "db")
            .map(|(_, value)| value.into_owned());
        config.client_encoding = result
            .query_pairs()
            .find(|(key, _)| key == "encoding")
            .map(|(_, value)| value.into_owned());
        return Ok(config);
    }

    let hostname = if dummy_host {
        ""
    } else {
        result.host_str().unwrap_or_default()
    };

    let mut pathname = result.path().to_string();
    if config.host.as_deref().unwrap_or_default().is_empty() {
        config.host = Some(decode_uri_component(hostname));
    } else if !hostname.is_empty() && hostname.to_lowercase().starts_with("%2f") {
        pathname = format!("{hostname}{pathname}");
    }

    if config.port.as_deref().unwrap_or_default().is_empty() {
        config.port = Some(
            result
                .port()
                .map(|port| port.to_string())
                .unwrap_or_default(),
        );
    }

    let pathname = pathname.strip_prefix('/').unwrap_or(&pathname).to_string();
    config.database = if pathname.is_empty() {
        None
    } else {
        Some(decode_uri(&pathname))
    };

    let mut ssl = match ssl_param.as_deref() {
        Some("true") | Some("1") => Some(Ssl::Bool(true)),
        Some("0") => Some(Ssl::Bool(false)),
        Some(raw) => Some(Ssl::Raw(raw.to_string())),
        None => None,
    };

    if sslcert.is_some() || sslkey.is_some() || sslrootcert.is_some() || sslmode.is_some() {
        ssl = Some(Ssl::Object(SslObject::default()));
    }

    if let Some(Ssl::Object(object)) = ssl.as_mut() {
        if let Some(path) = &sslcert {
            object.cert = Some(read_file(path)?);
        }
        if let Some(path) = &sslkey {
            object.key = Some(read_file(path)?);
        }
        if let Some(path) = &sslrootcert {
            object.ca = Some(read_file(path)?);
        }
    }

    if use_libpq_compat && uselibpqcompat.is_some() {
        return Err(ParseError(
            "Both useLibpqCompat and uselibpqcompat are set. Please use only one of them."
                .to_string(),
        ));
    }

    let libpq = uselibpqcompat.as_deref() == Some("true") || use_libpq_compat;

    if libpq {
        match sslmode.as_deref() {
            Some("disable") => ssl = Some(Ssl::Bool(false)),
            Some("prefer") => {
                if let Some(Ssl::Object(object)) = ssl.as_mut() {
                    object.reject_unauthorized = Some(false);
                }
            }
            Some("require") => {
                if let Some(Ssl::Object(object)) = ssl.as_mut() {
                    if sslrootcert.is_some() {
                        object.check_server_identity = true;
                    } else {
                        object.reject_unauthorized = Some(false);
                    }
                }
            }
            Some("verify-ca") => {
                let has_ca =
                    matches!(ssl.as_ref(), Some(Ssl::Object(object)) if object.ca.is_some());
                if !has_ca {
                    return Err(ParseError(
                        "SECURITY WARNING: Using sslmode=verify-ca requires specifying a CA with \
                         sslrootcert. If a public CA is used, verify-ca allows connections to a \
                         server that somebody else may have registered with the CA, making you \
                         vulnerable to Man-in-the-Middle attacks. Either specify a custom CA \
                         certificate with sslrootcert parameter or use sslmode=verify-full for \
                         proper security."
                            .to_string(),
                    ));
                }
                if let Some(Ssl::Object(object)) = ssl.as_mut() {
                    object.check_server_identity = true;
                }
            }
            _ => {}
        }
    } else {
        match sslmode.as_deref() {
            Some("disable") => ssl = Some(Ssl::Bool(false)),
            Some("prefer") | Some("require") | Some("verify-ca") | Some("verify-full") => {}
            Some("no-verify") => {
                if let Some(Ssl::Object(object)) = ssl.as_mut() {
                    object.reject_unauthorized = Some(false);
                }
            }
            _ => {}
        }
    }

    config.ssl = ssl;

    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(str: &str) -> ParsedConnectionString {
        parse(str, false).expect("connection string parses")
    }

    #[test]
    fn parses_a_full_url() {
        let config = parsed("postgres://user:secret@db.example.com:5433/mastodon");
        assert_eq!(config.user.as_deref(), Some("user"));
        assert_eq!(config.password.as_deref(), Some("secret"));
        assert_eq!(config.host.as_deref(), Some("db.example.com"));
        assert_eq!(config.port.as_deref(), Some("5433"));
        assert_eq!(config.database.as_deref(), Some("mastodon"));
    }

    #[test]
    fn absent_port_is_the_empty_string() {
        let config = parsed("postgres://db.example.com/mastodon");
        assert_eq!(config.port.as_deref(), Some(""));
    }

    #[test]
    fn percent_decodes_credentials() {
        let config = parsed("postgres://us%65r:p%40ss@host/db");
        assert_eq!(config.user.as_deref(), Some("user"));
        assert_eq!(config.password.as_deref(), Some("p@ss"));
    }

    #[test]
    fn unix_socket_paths_are_split_on_spaces() {
        let config = parsed("/var/run/postgresql mastodon_production");
        assert_eq!(config.host.as_deref(), Some("/var/run/postgresql"));
        assert_eq!(config.database.as_deref(), Some("mastodon_production"));
    }

    #[test]
    fn query_params_override_host_and_port_but_not_database() {
        let config =
            parsed("postgres://urlhost:1111/urldb?host=paramhost&port=2222&database=paramdb");
        assert_eq!(config.host.as_deref(), Some("paramhost"));
        assert_eq!(config.port.as_deref(), Some("2222"));
        assert_eq!(config.database.as_deref(), Some("urldb"));
    }

    #[test]
    fn database_uses_decode_uri_not_decode_uri_component() {
        let config = parsed("postgres://host/my%2Fdb");
        assert_eq!(config.database.as_deref(), Some("my%2Fdb"));

        let config = parsed("postgres://host/my%20db");
        assert_eq!(config.database.as_deref(), Some("my db"));
    }

    #[test]
    fn ssl_true_and_numeric_forms() {
        assert_eq!(
            parsed("postgres://h/db?ssl=true").ssl,
            Some(Ssl::Bool(true))
        );
        assert_eq!(parsed("postgres://h/db?ssl=1").ssl, Some(Ssl::Bool(true)));
        assert_eq!(parsed("postgres://h/db?ssl=0").ssl, Some(Ssl::Bool(false)));
        assert_eq!(
            parsed("postgres://h/db?ssl=maybe").ssl,
            Some(Ssl::Raw("maybe".to_string()))
        );
        assert_eq!(parsed("postgres://h/db").ssl, None);
    }

    #[test]
    fn sslmode_resets_a_boolean_ssl_to_an_object() {
        let config = parsed("postgres://h/db?ssl=true&sslmode=verify-full");
        assert_eq!(config.ssl, Some(Ssl::Object(SslObject::default())));
    }

    #[test]
    fn sslmode_disable_wins() {
        assert_eq!(
            parsed("postgres://h/db?sslmode=disable").ssl,
            Some(Ssl::Bool(false))
        );
    }

    #[test]
    fn sslmode_no_verify_disables_verification() {
        let config = parsed("postgres://h/db?sslmode=no-verify");
        assert_eq!(
            config.ssl,
            Some(Ssl::Object(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            }))
        );
    }

    #[test]
    fn deprecated_sslmodes_are_aliases_for_verify_full() {
        for mode in ["prefer", "require", "verify-ca", "verify-full"] {
            let config = parsed(&format!("postgres://h/db?sslmode={mode}"));
            assert_eq!(
                config.ssl,
                Some(Ssl::Object(SslObject::default())),
                "sslmode={mode} should be an empty ssl object"
            );
        }
    }

    #[test]
    fn libpq_compat_changes_prefer_and_require() {
        let config = parsed("postgres://h/db?uselibpqcompat=true&sslmode=prefer");
        assert_eq!(
            config.ssl,
            Some(Ssl::Object(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            }))
        );

        let config = parsed("postgres://h/db?uselibpqcompat=true&sslmode=require");
        assert_eq!(
            config.ssl,
            Some(Ssl::Object(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            }))
        );
    }

    #[test]
    fn libpq_verify_ca_without_a_ca_is_an_error() {
        let err = parse(
            "postgres://h/db?uselibpqcompat=true&sslmode=verify-ca",
            false,
        )
        .unwrap_err();
        assert!(err.0.starts_with("SECURITY WARNING:"));
    }

    #[test]
    fn conflicting_libpq_options_are_an_error() {
        let err = parse("postgres://h/db?uselibpqcompat=true", true).unwrap_err();
        assert_eq!(
            err.0,
            "Both useLibpqCompat and uselibpqcompat are set. Please use only one of them."
        );
    }

    #[test]
    fn encode_uri_matches_js() {
        assert_eq!(encode_uri("a b"), "a%20b");
        assert_eq!(encode_uri("a/b?c=d#e"), "a/b?c=d#e");
        assert_eq!(encode_uri("caf\u{e9}"), "caf%C3%A9");
    }

    #[test]
    fn decode_uri_preserves_reserved_escapes() {
        assert_eq!(decode_uri("a%2Fb"), "a%2Fb");
        assert_eq!(decode_uri("a%20b"), "a b");
        assert_eq!(decode_uri_component("a%2Fb"), "a/b");
    }

    #[test]
    fn needs_encoding_detects_spaces_and_bad_escapes() {
        assert!(needs_encoding("a b"));
        assert!(needs_encoding("a%zz"));
        assert!(needs_encoding("a%2z"));
        assert!(!needs_encoding("a%2F"));
        assert!(!needs_encoding("plain"));
    }
}
