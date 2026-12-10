use crate::config::Env;
use std::time::Duration;

pub const DEFAULT_BIND: &str = "127.0.0.1";
pub const DEFAULT_PORT: &str = "3000";
pub const DEFAULT_PERSISTENT_TIMEOUT: &str = "20";
pub const DEFAULT_FIRST_DATA_TIMEOUT_SECONDS: u64 = 30;
pub const DEFAULT_MAX_THREADS: &str = "5";
pub const DEFAULT_WEB_CONCURRENCY: &str = "2";
pub const DEFAULT_BACKLOG: i32 = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bind {
    Unix(UnixBind),
    Tcp(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixBind {
    pub path: String,
    pub mode: u32,
    pub backlog: i32,
}

pub fn bind(env: &Env) -> std::io::Result<Bind> {
    match crate::config::env::get(env, "SOCKET") {
        Some(socket) => parse_unix_bind(socket).map(Bind::Unix),
        None => {
            let host = crate::config::env::get(env, "BIND").unwrap_or(DEFAULT_BIND);
            let port = crate::config::env::get(env, "PORT").unwrap_or(DEFAULT_PORT);
            Ok(Bind::Tcp(format!("{host}:{port}")))
        }
    }
}

fn parse_unix_bind(value: &str) -> std::io::Result<UnixBind> {
    validate_percent_escapes(value)?;
    let value = value.split_once('#').map_or(value, |(value, _)| value);
    let (path, query) = value
        .split_once('?')
        .map_or((value, None), |(path, query)| (path, Some(query)));
    let mut umask = 0_u32;
    let mut mode = None;
    let mut backlog = DEFAULT_BACKLOG;
    let mut seen = [false; 3];
    if let Some(query) = query {
        for pair in query
            .split(['&', ';'])
            .map(|pair| pair.trim_start_matches(' '))
            .filter(|pair| !pair.is_empty())
        {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = decode_query_component(key);
            let Some(index) = ["umask", "mode", "backlog"]
                .iter()
                .position(|candidate| *candidate == key.as_str())
            else {
                continue;
            };
            if seen[index] {
                return Err(invalid_unix_bind(&format!("duplicate {key}")));
            }
            seen[index] = true;
            let value = decode_query_component(value);
            match key.as_str() {
                "umask" => {
                    umask = u32::try_from(parse_bind_integer(&value, "umask")?)
                        .map_err(|_| invalid_unix_bind("umask is out of range"))?;
                }
                "mode" => {
                    mode = Some(
                        u32::try_from(parse_bind_integer(&format!("0{value}"), "mode")?)
                            .map_err(|_| invalid_unix_bind("mode is out of range"))?,
                    );
                }
                _ => {
                    backlog = i32::try_from(parse_bind_integer(&value, "backlog")?)
                        .map_err(|_| invalid_unix_bind("backlog is out of range"))?;
                }
            }
        }
    }
    Ok(UnixBind {
        path: unix_uri_path(path)?.replace("%20", " "),
        mode: mode.unwrap_or(0o777 & !umask),
        backlog,
    })
}

fn unix_uri_path(value: &str) -> std::io::Result<String> {
    let abstract_socket = value.starts_with('@');
    let value = value.strip_prefix('@').unwrap_or(value);
    let path = if value.starts_with('/') {
        value.to_owned()
    } else {
        let boundary = value.find('/').unwrap_or(value.len());
        let authority = &value[..boundary];
        let path = &value[boundary..];
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let host = if host_port.starts_with('[') {
            let end = host_port
                .find(']')
                .ok_or_else(|| invalid_unix_bind("invalid Unix socket URI host"))?;
            let remainder = &host_port[end + 1..];
            validate_unix_uri_port(remainder)?;
            &host_port[..=end]
        } else if let Some((host, port)) = host_port.rsplit_once(':') {
            validate_unix_uri_port(port)?;
            host
        } else {
            host_port
        };
        format!("{host}{path}")
    };
    Ok(if abstract_socket {
        format!("@{path}")
    } else {
        path
    })
}

fn validate_unix_uri_port(value: &str) -> std::io::Result<()> {
    let value = value.strip_prefix(':').unwrap_or(value);
    if value.is_empty() || value.bytes().all(|value| value.is_ascii_digit()) {
        Ok(())
    } else {
        Err(invalid_unix_bind("invalid Unix socket URI port"))
    }
}

fn validate_percent_escapes(value: &str) -> std::io::Result<()> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && (bytes
                .get(index + 1)
                .is_none_or(|value| !value.is_ascii_hexdigit())
                || bytes
                    .get(index + 2)
                    .is_none_or(|value| !value.is_ascii_hexdigit()))
        {
            return Err(invalid_unix_bind("invalid percent escape"));
        }
        index += if bytes[index] == b'%' { 3 } else { 1 };
    }
    Ok(())
}

fn decode_query_component(value: &str) -> String {
    let encoded = format!("={value}");
    url::form_urlencoded::parse(encoded.as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

fn parse_bind_integer(value: &str, name: &str) -> std::io::Result<i64> {
    crate::vendor::ruby_coerce::kernel_integer(value)
        .map_err(|_| invalid_unix_bind(&format!("invalid {name}")))
}

fn invalid_unix_bind(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}

pub fn proxy_protocol_v1(env: &Env) -> bool {
    crate::config::env::is_true(env, "PROXY_PROTO_V1")
}

pub fn persistent_timeout(env: &Env) -> Duration {
    let seconds = crate::vendor::ruby_coerce::to_i(crate::config::env::fetch(
        env,
        "PERSISTENT_TIMEOUT",
        DEFAULT_PERSISTENT_TIMEOUT,
    ));
    Duration::from_secs(u64::try_from(seconds).unwrap_or_default())
}

pub fn first_data_timeout() -> Duration {
    Duration::from_secs(DEFAULT_FIRST_DATA_TIMEOUT_SECONDS)
}

pub fn max_threads(env: &Env) -> u32 {
    let value = crate::config::env::fetch(env, "MAX_THREADS", DEFAULT_MAX_THREADS);
    crate::vendor::ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32
}

pub fn min_threads(env: &Env) -> u32 {
    let fallback = max_threads(env).to_string();
    let value = crate::config::env::get(env, "MIN_THREADS").unwrap_or(&fallback);
    crate::vendor::ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32
}

pub fn web_processes(env: &Env) -> u32 {
    let value = crate::config::env::fetch(env, "WEB_CONCURRENCY", DEFAULT_WEB_CONCURRENCY);
    let workers = crate::vendor::ruby_coerce::to_i(value);
    if workers > 0 {
        workers.min(i64::from(u32::MAX)) as u32
    } else {
        1
    }
}

pub fn aggregate_request_concurrency(env: &Env) -> std::io::Result<usize> {
    let minimum = min_threads(env);
    let maximum = max_threads(env);
    if minimum > maximum {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "the minimum ({minimum}) number of threads must be less than or equal to the max ({maximum})"
            ),
        ));
    }
    if maximum == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the maximum number of threads must be greater than 0",
        ));
    }
    let maximum = usize::try_from(maximum).map_err(std::io::Error::other)?;
    let processes = usize::try_from(web_processes(env)).map_err(std::io::Error::other)?;
    maximum.checked_mul(processes).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "aggregate web concurrency is too large",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn the_default_bind_is_loopback_not_every_interface() {
        assert_eq!(
            bind(&env(&[])).unwrap(),
            Bind::Tcp("127.0.0.1:3000".to_owned())
        );
    }

    #[test]
    fn bind_and_port_are_separate_variables() {
        assert_eq!(
            bind(&env(&[("BIND", "0.0.0.0")])).unwrap(),
            Bind::Tcp("0.0.0.0:3000".to_owned())
        );
        assert_eq!(
            bind(&env(&[("PORT", "4000")])).unwrap(),
            Bind::Tcp("127.0.0.1:4000".to_owned())
        );
        assert_eq!(
            bind(&env(&[("BIND", "0.0.0.0"), ("PORT", "4000")])).unwrap(),
            Bind::Tcp("0.0.0.0:4000".to_owned())
        );
    }

    #[test]
    fn a_socket_wins_over_the_tcp_binding() {
        assert_eq!(
            bind(&env(&[
                ("SOCKET", "/run/mastodon.sock"),
                ("BIND", "0.0.0.0")
            ]))
            .unwrap(),
            Bind::Unix(UnixBind {
                path: "/run/mastodon.sock".to_owned(),
                mode: 0o777,
                backlog: 1024,
            })
        );
        assert_eq!(
            bind(&env(&[("SOCKET", "")])).unwrap(),
            Bind::Unix(UnixBind {
                path: String::new(),
                mode: 0o777,
                backlog: 1024,
            })
        );
    }

    #[test]
    fn web_runtime_unix_socket_options_follow_puma_uri_rules() {
        assert_eq!(
            bind(&env(&[(
                "SOCKET",
                "/run/mastodon%20web%2Fsock?umask=0022&backlog=2_048&ignored=x#fragment"
            )]))
            .unwrap(),
            Bind::Unix(UnixBind {
                path: "/run/mastodon web%2Fsock".to_owned(),
                mode: 0o755,
                backlog: 2048,
            })
        );
        assert_eq!(
            bind(&env(&[("SOCKET", "relative/socket?umask=0077; mode=0600")])).unwrap(),
            Bind::Unix(UnixBind {
                path: "relative/socket".to_owned(),
                mode: 0o600,
                backlog: 1024,
            })
        );
        assert_eq!(
            bind(&env(&[("SOCKET", "User:secret@Host:123/Path")])).unwrap(),
            Bind::Unix(UnixBind {
                path: "Host/Path".to_owned(),
                mode: 0o777,
                backlog: 1024,
            })
        );
        assert_eq!(
            bind(&env(&[("SOCKET", "@Name/Path")])).unwrap(),
            Bind::Unix(UnixBind {
                path: "@Name/Path".to_owned(),
                mode: 0o777,
                backlog: 1024,
            })
        );
        assert!(bind(&env(&[("SOCKET", "/run/x?backlog=invalid")])).is_err());
        assert!(bind(&env(&[("SOCKET", "host:invalid/path")])).is_err());
        assert!(bind(&env(&[("SOCKET", "/run/x%ZZ")])).is_err());
    }

    #[test]
    fn web_runtime_proxy_protocol_and_timeout_follow_puma() {
        assert!(!proxy_protocol_v1(&env(&[])));
        assert!(proxy_protocol_v1(&env(&[("PROXY_PROTO_V1", "true")])));
        assert!(!proxy_protocol_v1(&env(&[("PROXY_PROTO_V1", "TRUE")])));
        assert_eq!(persistent_timeout(&env(&[])), Duration::from_secs(20));
        assert_eq!(
            persistent_timeout(&env(&[("PERSISTENT_TIMEOUT", "7junk")])),
            Duration::from_secs(7)
        );
        assert_eq!(first_data_timeout(), Duration::from_secs(30));
    }

    #[test]
    fn web_runtime_thread_and_process_capacity_follow_puma() {
        assert_eq!(max_threads(&env(&[])), 5);
        assert_eq!(min_threads(&env(&[])), 5);
        assert_eq!(web_processes(&env(&[])), 2);
        assert_eq!(aggregate_request_concurrency(&env(&[])).unwrap(), 10);
        assert_eq!(
            aggregate_request_concurrency(&env(&[
                ("MIN_THREADS", "2"),
                ("MAX_THREADS", "7junk"),
                ("WEB_CONCURRENCY", "3workers")
            ]))
            .unwrap(),
            21
        );
        assert_eq!(min_threads(&env(&[("MIN_THREADS", "2")])), 2);
        assert_eq!(web_processes(&env(&[("WEB_CONCURRENCY", "0")])), 1);
        assert_eq!(web_processes(&env(&[("WEB_CONCURRENCY", "-3")])), 1);
        assert!(aggregate_request_concurrency(&env(&[("MAX_THREADS", "")])).is_err());
        assert!(
            aggregate_request_concurrency(&env(&[("MIN_THREADS", "8"), ("MAX_THREADS", "7")]))
                .is_err()
        );
    }
}
