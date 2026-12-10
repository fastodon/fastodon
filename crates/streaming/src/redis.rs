use crate::env::Env;
use crate::utils::parse_int_from_env_value;

fn percent_encode_userinfo(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());

    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            _ => mastodon_core::hex::push_percent_upper(&mut encoded, byte),
        }
    }

    encoded
}

fn redis_url_host(host: &str) -> String {
    if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
        format!("[{host}]")
    } else {
        host.to_owned()
    }
}

#[derive(Clone)]
pub enum RedisConnector {
    Direct(redis::Client),
    Sentinel(SentinelOptions),
}

impl RedisConnector {
    pub async fn connect(&self) -> Result<redis::Client, String> {
        match self {
            Self::Direct(client) => Ok(client.clone()),
            Self::Sentinel(options) => sentinel_client(options).await,
        }
    }

    pub fn is_sentinel(&self) -> bool {
        matches!(self, Self::Sentinel(_))
    }
}

impl From<redis::Client> for RedisConnector {
    fn from(client: redis::Client) -> Self {
        Self::Direct(client)
    }
}

impl From<&redis::Client> for RedisConnector {
    fn from(client: &redis::Client) -> Self {
        Self::Direct(client.clone())
    }
}

impl From<&RedisConnector> for RedisConnector {
    fn from(connector: &RedisConnector) -> Self {
        connector.clone()
    }
}

pub async fn create_client(config: &RedisConfiguration) -> Result<RedisConnector, String> {
    let url = match &config.options {
        RedisOptions::Url { url, .. } => url.clone(),
        RedisOptions::Direct(options) => {
            let mut url = String::from("redis://");

            if options.password.is_some() || options.username.is_some() {
                if let Some(username) = &options.username {
                    url.push_str(&percent_encode_userinfo(username));
                }
                if let Some(password) = &options.password {
                    url.push(':');
                    url.push_str(&percent_encode_userinfo(password));
                }
                url.push('@');
            }

            url.push_str(&redis_url_host(&options.host));
            url.push(':');
            url.push_str(&options.port.to_string());
            url.push('/');
            url.push_str(&options.db.to_string());
            url
        }
        RedisOptions::Sentinel(options) => return Ok(RedisConnector::Sentinel(options.clone())),
    };

    redis::Client::open(url)
        .map(RedisConnector::Direct)
        .map_err(|err| format!("Invalid Redis configuration: {err}"))
}

async fn sentinel_client(options: &crate::redis::SentinelOptions) -> Result<redis::Client, String> {
    let addresses = options
        .sentinels
        .iter()
        .map(|sentinel| {
            let port = sentinel.port.resolve()?;
            let mut url = String::from("redis://");

            if options.sentinel_password.is_some() || options.sentinel_username.is_some() {
                if let Some(username) = &options.sentinel_username {
                    url.push_str(&percent_encode_userinfo(username));
                }
                if let Some(password) = &options.sentinel_password {
                    url.push(':');
                    url.push_str(&percent_encode_userinfo(password));
                }
                url.push('@');
            }

            url.push_str(&redis_url_host(&sentinel.host));
            url.push(':');
            url.push_str(&port.to_string());
            Ok(url)
        })
        .collect::<Result<Vec<_>, String>>()?;

    let mut sentinel = redis::sentinel::Sentinel::build(addresses)
        .map_err(|err| format!("Invalid Redis Sentinel configuration: {err}"))?;

    let mut connection_info = redis::RedisConnectionInfo::default().set_db(options.db);
    if let Some(username) = &options.username {
        connection_info = connection_info.set_username(username);
    }
    if let Some(password) = &options.password {
        connection_info = connection_info.set_password(password);
    }

    let node_info = redis::sentinel::SentinelNodeConnectionInfo::default()
        .set_redis_connection_info(connection_info);

    sentinel
        .async_master_for(&options.name, Some(&node_info))
        .await
        .map_err(|err| format!("Failed to resolve Redis Sentinel master: {err}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentinelAddress {
    pub host: String,
    pub port: SentinelPort,
    pub family: u8,
}
#[cfg(test)]
mod client_tests {
    use super::*;

    #[test]
    fn structural_characters_are_encoded() {
        assert_eq!(percent_encode_userinfo("p@ss"), "p%40ss");
        assert_eq!(percent_encode_userinfo("p#ss"), "p%23ss");
        assert_eq!(percent_encode_userinfo("p/ss"), "p%2Fss");
        assert_eq!(percent_encode_userinfo("p?ss"), "p%3Fss");
        assert_eq!(percent_encode_userinfo("p:ss"), "p%3Ass");
        assert_eq!(percent_encode_userinfo("p ss"), "p%20ss");
    }

    #[test]
    fn unreserved_characters_are_left_alone() {
        assert_eq!(percent_encode_userinfo("aZ09-._~"), "aZ09-._~");
        assert_eq!(percent_encode_userinfo(""), "");
    }

    #[test]
    fn non_ascii_is_encoded_as_utf8_bytes() {
        assert_eq!(percent_encode_userinfo("pässwörd"), "p%C3%A4ssw%C3%B6rd");
    }

    #[test]
    fn ipv6_hosts_are_bracketed_only_when_needed() {
        assert_eq!(redis_url_host("::1"), "[::1]");
        assert_eq!(redis_url_host("2001:db8::1"), "[2001:db8::1]");
        assert_eq!(redis_url_host("[::1]"), "[::1]");
        assert_eq!(redis_url_host("redis.internal"), "redis.internal");
    }

    #[test]
    fn direct_ipv6_configuration_builds_a_client() {
        let config = RedisConfiguration {
            url: None,
            options: RedisOptions::Direct(crate::redis::DirectOptions {
                host: "::1".to_owned(),
                port: 6379,
                db: 0,
                username: None,
                password: None,
                family: 0,
            }),
        };

        let connector = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(create_client(&config))
            .expect("IPv6 Redis configuration builds");
        let client = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(connector.connect())
            .expect("direct client resolves");
        assert_eq!(client.get_connection_info().addr().to_string(), "::1:6379");
    }

    #[test]
    fn a_password_cannot_smuggle_a_different_host() {
        let config = RedisConfiguration {
            url: None,
            options: RedisOptions::Direct(crate::redis::DirectOptions {
                host: "realhost".to_string(),
                port: 6379,
                db: 0,
                username: None,
                password: Some("pa#ss@evil.example".to_string()),
                family: 0,
            }),
        };

        let connector = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(create_client(&config))
            .expect("client builds");
        let client = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(connector.connect())
            .expect("direct client resolves");

        let info = client.get_connection_info();
        assert_eq!(info.addr().to_string(), "realhost:6379");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentinelPort {
    FromAddress(String),
    Inherited(i64),
}

impl SentinelPort {
    pub fn resolve(&self) -> Result<u16, String> {
        match self {
            Self::FromAddress(port) => port
                .parse()
                .map_err(|_| format!("Invalid sentinel port: {port}")),
            Self::Inherited(port) => {
                u16::try_from(*port).map_err(|_| format!("Invalid REDIS_SENTINEL_PORT: {port}"))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentinelOptions {
    pub db: i64,
    pub name: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub sentinel_username: Option<String>,
    pub sentinel_password: Option<String>,
    pub sentinels: Vec<SentinelAddress>,
    pub family: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectOptions {
    pub host: String,
    pub port: i64,
    pub db: i64,
    pub username: Option<String>,
    pub password: Option<String>,
    pub family: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedisOptions {
    Url { url: String, family: u8 },
    Sentinel(SentinelOptions),
    Direct(DirectOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedisConfiguration {
    pub url: Option<String>,
    pub options: RedisOptions,
}

const COMMON_FAMILY: u8 = 0;

fn has_sentinel_configuration(env: &Env) -> bool {
    env.has_non_empty("REDIS_SENTINELS") && env.has_non_empty("REDIS_SENTINEL_MASTER")
}

fn split_sentinel_address(sentinel: &str, default_port: i64) -> (String, SentinelPort) {
    if let Some(rest) = sentinel.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            let port = match after.strip_prefix(':') {
                Some(port) => SentinelPort::FromAddress(port.to_string()),
                None => SentinelPort::Inherited(default_port),
            };
            return (host.to_string(), port);
        }
    }

    if sentinel.matches(':').count() > 1 {
        return (sentinel.to_string(), SentinelPort::Inherited(default_port));
    }

    match sentinel.split_once(':') {
        Some((host, port)) => (
            host.to_string(),
            SentinelPort::FromAddress(port.to_string()),
        ),
        None => (sentinel.to_string(), SentinelPort::Inherited(default_port)),
    }
}

fn get_sentinel_configuration(env: &Env) -> Result<SentinelOptions, String> {
    let redis_database = parse_int_from_env_value(env.get("REDIS_DB"), 0, "REDIS_DB")?;
    let sentinel_port =
        parse_int_from_env_value(env.get("REDIS_SENTINEL_PORT"), 26379, "REDIS_SENTINEL_PORT")?;

    let sentinels = env
        .get("REDIS_SENTINELS")
        .unwrap_or_default()
        .split(',')
        .map(|sentinel| {
            let (host, port) = split_sentinel_address(sentinel, sentinel_port);

            SentinelAddress {
                host,
                port,
                family: COMMON_FAMILY,
            }
        })
        .collect();

    let redis_user = env.get("REDIS_USER").map(String::from);
    let redis_password = env.get("REDIS_PASSWORD").map(String::from);

    Ok(SentinelOptions {
        db: redis_database,
        name: env
            .get("REDIS_SENTINEL_MASTER")
            .unwrap_or_default()
            .to_string(),
        username: redis_user.clone(),
        password: redis_password.clone(),
        sentinel_username: env
            .get("REDIS_SENTINEL_USERNAME")
            .map(String::from)
            .or(redis_user),
        sentinel_password: env
            .get("REDIS_SENTINEL_PASSWORD")
            .map(String::from)
            .or(redis_password),
        sentinels,
        family: COMMON_FAMILY,
    })
}

pub fn config_from_env(env: &Env) -> Result<RedisConfiguration, String> {
    if env.has_non_empty("REDIS_URL") {
        let url = env.get("REDIS_URL").unwrap_or_default().to_string();
        return Ok(RedisConfiguration {
            url: Some(url.clone()),
            options: RedisOptions::Url {
                url,
                family: COMMON_FAMILY,
            },
        });
    }

    if has_sentinel_configuration(env) {
        return Ok(RedisConfiguration {
            url: None,
            options: RedisOptions::Sentinel(get_sentinel_configuration(env)?),
        });
    }

    let redis_port = parse_int_from_env_value(env.get("REDIS_PORT"), 6379, "REDIS_PORT")?;
    let redis_database = parse_int_from_env_value(env.get("REDIS_DB"), 0, "REDIS_DB")?;

    Ok(RedisConfiguration {
        url: None,
        options: RedisOptions::Direct(DirectOptions {
            host: env.nullish_or("REDIS_HOST", "127.0.0.1").to_string(),
            port: redis_port,
            db: redis_database,
            username: env.get("REDIS_USER").map(String::from),
            password: env.get("REDIS_PASSWORD").map(String::from),
            family: COMMON_FAMILY,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<const N: usize>(vars: [(&str, &str); N]) -> Env {
        vars.into_iter().collect()
    }

    #[test]
    fn defaults_to_localhost() {
        let config = config_from_env(&env([])).unwrap();
        assert_eq!(config.url, None);
        assert_eq!(
            config.options,
            RedisOptions::Direct(DirectOptions {
                host: "127.0.0.1".to_string(),
                port: 6379,
                db: 0,
                username: None,
                password: None,
                family: 0,
            })
        );
    }

    #[test]
    fn redis_url_wins_over_everything_else() {
        let config = config_from_env(&env([
            ("REDIS_URL", "redis://example.com:1234"),
            ("REDIS_HOST", "ignored"),
            ("REDIS_SENTINELS", "a:1"),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
        ]))
        .unwrap();

        assert_eq!(config.url.as_deref(), Some("redis://example.com:1234"));
        assert_eq!(
            config.options,
            RedisOptions::Url {
                url: "redis://example.com:1234".to_string(),
                family: 0,
            }
        );
    }

    #[test]
    fn sentinel_requires_both_variables() {
        let config = config_from_env(&env([("REDIS_SENTINELS", "a:1")])).unwrap();
        assert!(matches!(config.options, RedisOptions::Direct(_)));

        let config = config_from_env(&env([("REDIS_SENTINEL_MASTER", "mymaster")])).unwrap();
        assert!(matches!(config.options, RedisOptions::Direct(_)));
    }

    #[test]
    fn parses_sentinel_addresses() {
        let config = config_from_env(&env([
            ("REDIS_SENTINELS", "one:1234,two,three:5678"),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
        ]))
        .unwrap();

        let RedisOptions::Sentinel(options) = config.options else {
            panic!("expected sentinel options");
        };

        assert_eq!(options.name, "mymaster");
        assert_eq!(
            options.sentinels,
            vec![
                SentinelAddress {
                    host: "one".to_string(),
                    port: SentinelPort::FromAddress("1234".to_string()),
                    family: 0,
                },
                SentinelAddress {
                    host: "two".to_string(),
                    port: SentinelPort::Inherited(26379),
                    family: 0,
                },
                SentinelAddress {
                    host: "three".to_string(),
                    port: SentinelPort::FromAddress("5678".to_string()),
                    family: 0,
                },
            ]
        );
    }

    #[test]
    fn sentinel_whitespace_is_preserved_like_javascript_split() {
        let config = config_from_env(&env([
            ("REDIS_SENTINELS", " one:1234,two:5678 "),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
        ]))
        .unwrap();

        let RedisOptions::Sentinel(options) = config.options else {
            panic!("expected sentinel options");
        };
        assert_eq!(options.sentinels[0].host, " one");
        assert_eq!(
            options.sentinels[1].port,
            SentinelPort::FromAddress("5678 ".to_owned())
        );
    }

    #[test]
    fn sentinel_credentials_fall_back_to_the_redis_ones() {
        let config = config_from_env(&env([
            ("REDIS_SENTINELS", "one:1234"),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
            ("REDIS_USER", "user"),
            ("REDIS_PASSWORD", "pass"),
        ]))
        .unwrap();

        let RedisOptions::Sentinel(options) = config.options else {
            panic!("expected sentinel options");
        };

        assert_eq!(options.sentinel_username.as_deref(), Some("user"));
        assert_eq!(options.sentinel_password.as_deref(), Some("pass"));

        let config = config_from_env(&env([
            ("REDIS_SENTINELS", "one:1234"),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
            ("REDIS_USER", "user"),
            ("REDIS_SENTINEL_USERNAME", "sentinel-user"),
        ]))
        .unwrap();

        let RedisOptions::Sentinel(options) = config.options else {
            panic!("expected sentinel options");
        };

        assert_eq!(options.sentinel_username.as_deref(), Some("sentinel-user"));
    }

    #[test]
    fn ipv6_sentinel_addresses_are_parsed_unlike_in_the_js() {
        for (input, expected_host, expected_port) in [
            ("::1", "::1", SentinelPort::Inherited(26379)),
            ("[::1]", "::1", SentinelPort::Inherited(26379)),
            (
                "[::1]:1234",
                "::1",
                SentinelPort::FromAddress("1234".into()),
            ),
            (
                "[2001:db8::1]:6379",
                "2001:db8::1",
                SentinelPort::FromAddress("6379".into()),
            ),
            ("fe80::1", "fe80::1", SentinelPort::Inherited(26379)),
        ] {
            let config = config_from_env(&env([
                ("REDIS_SENTINELS", input),
                ("REDIS_SENTINEL_MASTER", "mymaster"),
            ]))
            .unwrap();

            let RedisOptions::Sentinel(options) = config.options else {
                panic!("expected sentinel options");
            };

            assert_eq!(options.sentinels[0].host, expected_host, "host for {input}");
            assert_eq!(options.sentinels[0].port, expected_port, "port for {input}");
        }
    }

    #[test]
    fn a_trailing_colon_yields_an_empty_port() {
        let config = config_from_env(&env([
            ("REDIS_SENTINELS", "host:"),
            ("REDIS_SENTINEL_MASTER", "mymaster"),
            ("REDIS_SENTINEL_PORT", "9999"),
        ]))
        .unwrap();

        let RedisOptions::Sentinel(options) = config.options else {
            panic!("expected sentinel options");
        };

        assert_eq!(
            options.sentinels[0].port,
            SentinelPort::FromAddress(String::new())
        );
        assert!(options.sentinels[0].port.resolve().is_err());
    }

    #[test]
    fn invalid_port_is_reported_with_its_variable_name() {
        let err = config_from_env(&env([("REDIS_PORT", "not-a-port")])).unwrap_err();
        assert_eq!(err, "Invalid REDIS_PORT environment variable: not-a-port");
    }
}
