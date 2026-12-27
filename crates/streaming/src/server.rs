#[cfg(unix)]
use std::path::{Path, PathBuf};

use crate::env::Env;
use crate::utils::is_ecmascript_whitespace;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindTarget {
    UnixSocket(String),
    Tcp { bind: String, port: u16 },
}

pub const SOCKET_MODE: u32 = 0o666;

#[cfg(unix)]
#[derive(Debug)]
pub struct UnixSocketGuard {
    device: u64,
    inode: u64,
    path: PathBuf,
}

#[cfg(unix)]
impl UnixSocketGuard {
    /// Removes the socket at `path` on drop, unless another socket has replaced it.
    pub fn new(path: &Path, metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            path: path.to_owned(),
        }
    }
}

#[cfg(unix)]
impl Drop for UnixSocketGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};

        let Ok(metadata) = std::fs::symlink_metadata(&self.path) else {
            return;
        };
        if metadata.file_type().is_socket()
            && metadata.dev() == self.device
            && metadata.ino() == self.inode
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(unix)]
fn address_in_use(path: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::AddrInUse,
        format!("there is already a filesystem entry at {}", path.display()),
    )
}

#[cfg(unix)]
async fn prepare_unix_socket(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let metadata = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(metadata) if metadata.file_type().is_socket() => metadata,
        Ok(_) => return Err(address_in_use(path)),
    };

    match tokio::net::UnixStream::connect(path).await {
        Ok(_) => return Err(address_in_use(path)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {}
        Err(error) => return Err(error),
    }

    let current = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(current) => current,
    };
    if !current.file_type().is_socket()
        || current.dev() != metadata.dev()
        || current.ino() != metadata.ino()
    {
        return Err(address_in_use(path));
    }

    std::fs::remove_file(path)
}

#[cfg(unix)]
pub async fn bind_unix_socket(
    path: impl AsRef<Path>,
) -> std::io::Result<(tokio::net::UnixListener, UnixSocketGuard)> {
    use std::os::unix::fs::PermissionsExt;

    let path = path.as_ref();
    prepare_unix_socket(path).await?;
    let listener = tokio::net::UnixListener::bind(path)?;
    let metadata = std::fs::symlink_metadata(path)?;
    let guard = UnixSocketGuard::new(path, &metadata);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(SOCKET_MODE))?;
    Ok((listener, guard))
}

fn js_number(value: &str) -> Option<f64> {
    let trimmed = value.trim_matches(is_ecmascript_whitespace);

    if trimmed.is_empty() {
        return Some(0.0);
    }

    for (lower, upper, radix) in [("0x", "0X", 16), ("0o", "0O", 8), ("0b", "0B", 2)] {
        if let Some(digits) = trimmed
            .strip_prefix(lower)
            .or_else(|| trimmed.strip_prefix(upper))
        {
            return u64::from_str_radix(digits, radix)
                .ok()
                .map(|value| value as f64);
        }
    }

    trimmed.parse::<f64>().ok()
}

fn parse_port(value: &str) -> Option<u16> {
    let value = js_number(value)?;
    if value.is_finite() && value.fract() == 0.0 && (0.0..=65535.0).contains(&value) {
        Some(value as u16)
    } else {
        None
    }
}

pub fn bind_target(env: &Env) -> Result<BindTarget, String> {
    if env.has_non_empty("SOCKET") {
        return Ok(BindTarget::UnixSocket(
            env.get("SOCKET").unwrap_or_default().to_string(),
        ));
    }

    let port = match env.get("PORT").filter(|port| !port.is_empty()) {
        Some(port) => {
            parse_port(port).ok_or_else(|| format!("Invalid PORT environment variable: {port}"))?
        }
        None => 4000,
    };

    let mut bind = env.nullish_or("BIND", "127.0.0.1").to_string();

    if bind.starts_with('[') && bind.ends_with(']') && bind.len() >= 2 {
        bind = bind[1..bind.len() - 1].to_string();
    }

    Ok(BindTarget::Tcp { bind, port })
}

pub const SSE_HEADERS: [(&str, &str); 3] = [
    ("Content-Type", "text/event-stream"),
    ("Cache-Control", "private, no-store"),
    ("Transfer-Encoding", "chunked"),
];

pub const SSE_PREAMBLE: &str = ":)\n";

pub const SSE_HEARTBEAT: &str = ":thump\n\n";

pub const SSE_HEARTBEAT_INTERVAL_MS: u64 = 15_000;

pub const WS_PING_INTERVAL_MS: u64 = 30_000;

pub const WS_MAX_PAYLOAD_BYTES: usize = 100 * 1024 * 1024;

pub const WS_UNSUPPORTED_DATA: u16 = 1003;

pub const WS_BINARY_MESSAGE_REASON: &str =
    "The mastodon streaming server does not support binary messages";

pub fn sse_event(event: &str, payload: &str) -> String {
    format!("event: {event}\ndata: {payload}\n\n")
}

pub fn ws_message(stream_name: &[String], event: &str, payload: &str) -> String {
    #[derive(serde::Serialize)]
    struct WsMessage<'a> {
        stream: &'a [String],
        event: &'a str,
        payload: &'a str,
    }
    serde_json::to_string(&WsMessage {
        stream: stream_name,
        event,
        payload,
    })
    .expect("websocket message serializes")
}

pub fn ws_error(message: &str, status: u16) -> String {
    serde_json::json!({
        "error": message,
        "status": status,
    })
    .to_string()
}

pub fn ws_unsubscribe_error() -> String {
    serde_json::json!({ "error": "Error unsubscribing from channel" }).to_string()
}

pub fn http_not_found_body() -> String {
    serde_json::json!({ "error": "Not found" }).to_string()
}

pub fn http_error_body(message: &str) -> String {
    serde_json::json!({ "error": message }).to_string()
}

pub const HEALTH_BODY: &str = "OK";

#[cfg(test)]
mod tests {
    use super::*;

    fn env<const N: usize>(vars: [(&str, &str); N]) -> Env {
        vars.into_iter().collect()
    }

    #[test]
    fn defaults_to_localhost_4000() {
        assert_eq!(
            bind_target(&env([])).unwrap(),
            BindTarget::Tcp {
                bind: "127.0.0.1".to_string(),
                port: 4000,
            }
        );
    }

    #[test]
    fn socket_takes_precedence() {
        assert_eq!(
            bind_target(&env([("SOCKET", "/tmp/streaming.sock"), ("PORT", "5000")])).unwrap(),
            BindTarget::UnixSocket("/tmp/streaming.sock".to_string())
        );
        assert!(matches!(
            bind_target(&env([("SOCKET", "")])).unwrap(),
            BindTarget::Tcp { .. }
        ));
    }

    #[tokio::test]
    async fn unix_socket_lifecycle_is_safe_and_restartable() {
        use std::os::unix::fs::PermissionsExt;

        let path = PathBuf::from(format!("/tmp/streaming-{}.sock", uuid::Uuid::new_v4()));
        let (listener, guard) = bind_unix_socket(&path).await.unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            SOCKET_MODE
        );
        assert_eq!(
            prepare_unix_socket(&path).await.unwrap_err().kind(),
            std::io::ErrorKind::AddrInUse
        );
        drop(listener);
        drop(guard);
        assert!(!path.exists());

        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        drop(listener);
        prepare_unix_socket(&path).await.unwrap();
        assert!(!path.exists());

        std::fs::write(&path, b"keep").unwrap();
        assert_eq!(
            prepare_unix_socket(&path).await.unwrap_err().kind(),
            std::io::ErrorKind::AddrInUse
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        std::fs::remove_file(&path).unwrap();

        let (listener, guard) = bind_unix_socket(&path).await.unwrap();
        drop(listener);
        std::fs::remove_file(&path).unwrap();
        let replacement = tokio::net::UnixListener::bind(&path).unwrap();
        drop(guard);
        assert!(path.exists());
        drop(replacement);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn strips_ipv6_brackets() {
        assert_eq!(
            bind_target(&env([("BIND", "[::1]")])).unwrap(),
            BindTarget::Tcp {
                bind: "::1".to_string(),
                port: 4000,
            }
        );
        assert_eq!(
            bind_target(&env([("BIND", "[::1")])).unwrap(),
            BindTarget::Tcp {
                bind: "[::1".to_string(),
                port: 4000,
            }
        );
    }

    #[test]
    fn an_empty_bind_is_preserved() {
        assert_eq!(
            bind_target(&env([("BIND", "")])).unwrap(),
            BindTarget::Tcp {
                bind: String::new(),
                port: 4000,
            }
        );
    }

    #[test]
    fn port_uses_number_coercion_not_parse_int() {
        assert_eq!(parse_port("4000"), Some(4000));
        assert_eq!(parse_port(" 4000 "), Some(4000));
        assert_eq!(parse_port("0x10"), Some(16));
        assert_eq!(parse_port("0o20"), Some(16));
        assert_eq!(parse_port("0b10000"), Some(16));
        assert_eq!(parse_port("4e3"), Some(4000));
        assert_eq!(parse_port("4000.0"), Some(4000));
        assert_eq!(parse_port("-0"), Some(0));
        assert_eq!(parse_port("4000.5"), None);
        assert_eq!(parse_port("65536"), None);
        assert_eq!(parse_port("-1"), None);
        assert_eq!(js_number("12abc"), None);
        assert_eq!(js_number("abc"), None);

        let err = bind_target(&env([("PORT", "12abc")])).unwrap_err();
        assert_eq!(err, "Invalid PORT environment variable: 12abc");

        let err = bind_target(&env([("PORT", "70000")])).unwrap_err();
        assert_eq!(err, "Invalid PORT environment variable: 70000");
    }

    #[test]
    fn an_empty_port_falls_back_to_the_default() {
        assert_eq!(
            bind_target(&env([("PORT", "")])).unwrap(),
            BindTarget::Tcp {
                bind: "127.0.0.1".to_string(),
                port: 4000,
            }
        );
    }

    #[test]
    fn sse_framing_is_byte_exact() {
        assert_eq!(SSE_PREAMBLE, ":)\n");
        assert_eq!(SSE_HEARTBEAT, ":thump\n\n");
        assert_eq!(
            sse_event("update", "{\"id\":\"1\"}"),
            "event: update\ndata: {\"id\":\"1\"}\n\n"
        );
    }

    #[test]
    fn websocket_envelope_field_order() {
        let stream = vec!["hashtag".to_string(), "rust".to_string()];
        assert_eq!(
            ws_message(&stream, "update", "{}"),
            r#"{"stream":["hashtag","rust"],"event":"update","payload":"{}"}"#
        );
    }

    #[test]
    fn websocket_error_envelopes() {
        assert_eq!(
            ws_error("Invalid access token", 401),
            r#"{"error":"Invalid access token","status":401}"#
        );
        assert_eq!(
            ws_unsubscribe_error(),
            r#"{"error":"Error unsubscribing from channel"}"#
        );
    }

    #[test]
    fn http_error_bodies() {
        assert_eq!(http_not_found_body(), r#"{"error":"Not found"}"#);
        assert_eq!(
            http_error_body("An unexpected error occurred"),
            r#"{"error":"An unexpected error occurred"}"#
        );
    }

    #[test]
    fn keep_alive_timings() {
        assert_eq!(SSE_HEARTBEAT_INTERVAL_MS, 15_000);
        assert_eq!(WS_PING_INTERVAL_MS, 30_000);
        assert_eq!(WS_MAX_PAYLOAD_BYTES, 104_857_600);
    }
}
