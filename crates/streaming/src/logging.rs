use std::sync::OnceLock;

use regex::Regex;
use uuid::Uuid;

use crate::env::Env;

pub const REDACTED_PATHS: [&str; 5] = [
    "req.headers[\"sec-websocket-key\"]",
    "req.headers[\"sec-websocket-protocol\"]",
    "req.headers.authorization",
    "req.headers.cookie",
    "req.query.access_token",
];

pub const REDACTED_HEADERS: [&str; 4] = [
    "sec-websocket-key",
    "sec-websocket-protocol",
    "authorization",
    "cookie",
];

pub const REDACTED_PLACEHOLDER: &str = "[Redacted]";

pub fn is_redacted_header(name: &str) -> bool {
    REDACTED_HEADERS
        .iter()
        .any(|redacted| name.eq_ignore_ascii_case(redacted))
}

pub fn redacted_headers<'a>(
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<(String, String)> {
    let mut rendered: Vec<(String, String)> = headers
        .into_iter()
        .map(|(name, value)| {
            let value = if is_redacted_header(name) {
                REDACTED_PLACEHOLDER.to_string()
            } else {
                value.to_string()
            };
            (name.to_ascii_lowercase(), value)
        })
        .collect();

    rendered.sort();
    rendered
}

pub fn generate_request_id() -> String {
    Uuid::new_v4().to_string()
}

fn access_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(access_token)=([a-zA-Z0-9\-_]+)").expect("access token regex is valid")
    })
}

pub fn sanitize_request_url(url: &str) -> String {
    if !url.to_ascii_lowercase().contains("access_token") {
        return url.to_string();
    }

    access_token_regex()
        .replace_all(url, "$1=[Redacted]")
        .into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
}

impl LogLevel {
    fn from_label(label: &str) -> Option<Self> {
        match label {
            "trace" => Some(Self::Trace),
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "error" => Some(Self::Error),
            "fatal" => Some(Self::Fatal),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }

    pub fn value(self) -> u16 {
        match self {
            Self::Trace => 10,
            Self::Debug => 20,
            Self::Info => 30,
            Self::Warn => 40,
            Self::Error => 50,
            Self::Fatal => 60,
        }
    }
}

/// Upstream's `initializeLogLevel` also defaults to `debug` in development, which Fastodon
/// does not have.
pub fn resolve_log_level(env: &Env) -> LogLevel {
    env.get("LOG_LEVEL")
        .and_then(LogLevel::from_label)
        .unwrap_or(LogLevel::Info)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<const N: usize>(vars: [(&str, &str); N]) -> Env {
        vars.into_iter().collect()
    }

    #[test]
    fn redacts_access_tokens_in_urls() {
        assert_eq!(
            sanitize_request_url("/api/v1/streaming?access_token=abc123-_XYZ"),
            "/api/v1/streaming?access_token=[Redacted]"
        );
        assert_eq!(
            sanitize_request_url("/api/v1/streaming?stream=user&access_token=secret&x=1"),
            "/api/v1/streaming?stream=user&access_token=[Redacted]&x=1"
        );
    }

    #[test]
    fn leaves_unrelated_urls_alone() {
        assert_eq!(
            sanitize_request_url("/api/v1/streaming?stream=user"),
            "/api/v1/streaming?stream=user"
        );
    }

    #[test]
    fn mixed_case_tokens_are_redacted_unlike_in_the_js() {
        assert_eq!(
            sanitize_request_url("/api/v1/streaming?Access_Token=secret"),
            "/api/v1/streaming?Access_Token=[Redacted]"
        );
        assert_eq!(
            sanitize_request_url("/?ACCESS_TOKEN=secret"),
            "/?ACCESS_TOKEN=[Redacted]"
        );
    }

    #[test]
    fn redacts_case_variants_once_the_guard_is_satisfied() {
        assert_eq!(
            sanitize_request_url("/?access_token=a&Access_Token=b"),
            "/?access_token=[Redacted]&Access_Token=[Redacted]"
        );
    }

    #[test]
    fn resolves_log_level_from_the_environment() {
        assert_eq!(
            resolve_log_level(&env([("LOG_LEVEL", "warn")])),
            LogLevel::Warn
        );
        assert_eq!(resolve_log_level(&env([])), LogLevel::Info);
    }

    #[test]
    fn unrecognised_log_levels_fall_back() {
        assert_eq!(
            resolve_log_level(&env([("LOG_LEVEL", "chatty")])),
            LogLevel::Info
        );
        assert_eq!(resolve_log_level(&env([("LOG_LEVEL", "")])), LogLevel::Info);
        assert_eq!(
            resolve_log_level(&env([("LOG_LEVEL", "silent")])),
            LogLevel::Info
        );
    }

    #[test]
    fn secret_headers_never_reach_the_log_with_their_value() {
        let rendered = redacted_headers([
            ("authorization", "Bearer supersecret"),
            ("Cookie", "session=supersecret"),
            ("Sec-WebSocket-Protocol", "supersecret"),
            ("sec-websocket-key", "supersecret"),
            ("user-agent", "curl/8.0"),
            ("accept", "text/event-stream"),
        ]);

        let flattened = format!("{rendered:?}");
        assert!(
            !flattened.contains("supersecret"),
            "a secret leaked into the log line: {flattened}"
        );

        assert!(flattened.contains("curl/8.0"));
        assert!(flattened.contains("text/event-stream"));
    }

    #[test]
    fn every_redacted_path_has_a_matching_header() {
        let header_paths = REDACTED_PATHS
            .iter()
            .filter(|path| path.starts_with("req.headers"))
            .count();

        assert_eq!(
            header_paths,
            REDACTED_HEADERS.len(),
            "REDACTED_PATHS and REDACTED_HEADERS have drifted apart"
        );

        for header in REDACTED_HEADERS {
            assert!(
                REDACTED_PATHS.iter().any(|path| path.contains(header)),
                "{header} is redacted but not listed in REDACTED_PATHS"
            );
        }
    }

    #[test]
    fn redaction_is_case_insensitive() {
        for name in ["Authorization", "AUTHORIZATION", "authorization"] {
            assert!(is_redacted_header(name), "{name} should be redacted");
        }
        assert!(!is_redacted_header("x-authorization-scheme"));
        assert!(!is_redacted_header("user-agent"));
    }

    #[test]
    fn request_ids_are_unique_uuids() {
        let first = generate_request_id();
        let second = generate_request_id();
        assert_ne!(first, second);
        assert_eq!(first.len(), 36);
    }
}
