use crate::vendor::ruby_string::is_blank;
use std::collections::BTreeMap;

pub const DEFAULT_HOST: &str = "localhost";
pub const DEFAULT_PORT: u16 = 6379;
pub const DEFAULT_DB: i64 = 0;
pub const DEFAULT_SENTINEL_PORT: u16 = 26_379;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentinel {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub url: String,
    pub driver: Driver,
    pub sentinels: Option<SentinelConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Ruby,
    Hiredis,
}

impl Driver {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ruby => "ruby",
            Self::Hiredis => "hiredis",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentinelConfig {
    pub name: String,
    pub sentinels: Vec<Sentinel>,
    pub username: Option<String>,
    pub password: Option<String>,
}

pub fn parse_sentinels(list: Option<&str>, default_port: u16) -> Option<Vec<Sentinel>> {
    let list = list.unwrap_or("");

    let sentinels: Vec<Sentinel> = split_ruby(list, ',')
        .into_iter()
        .map(|entry| {
            let (host, port) = split_host_port(entry);

            Sentinel {
                host: host.to_owned(),
                port: port.map(parse_port).unwrap_or(default_port),
            }
        })
        .collect();

    (!sentinels.is_empty()).then_some(sentinels)
}

fn split_host_port(entry: &str) -> (&str, Option<&str>) {
    if let Some(rest) = entry.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((host, after)) => (host, after.strip_prefix(':').filter(|p| !p.is_empty())),
            None => (entry, None),
        };
    }

    match entry.split_once(':') {
        Some((host, port)) => (host, Some(port).filter(|p| !p.is_empty())),
        None => (entry, None),
    }
}

fn parse_port(value: &str) -> u16 {
    let digits: String = value
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();

    digits.parse().unwrap_or(0)
}

fn split_ruby(value: &str, separator: char) -> Vec<&str> {
    let mut parts: Vec<&str> = value.split(separator).collect();

    while parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }

    parts
}

/// `RedisConfiguration#construct_uri`. `Addressable::URI` raises `InvalidURIError` for a URI it
/// cannot build: that error is the `Err`.
pub fn construct_uri(
    host: &str,
    port: Option<u16>,
    db: Option<i64>,
    user: Option<&str>,
    password: Option<&str>,
) -> Result<Option<String>, crate::vendor::addressable_uri::Error> {
    if is_blank(host) {
        return Ok(None);
    }

    let port_part = port.map(|p| p.to_string()).unwrap_or_default();
    let db_part = db.map(|d| d.to_string()).unwrap_or_default();

    let raw = format!("redis://{host}:{port_part}/{db_part}");

    let mut uri = crate::vendor::addressable_uri::Uri::parse(raw.as_bytes())?;

    // `Addressable::URI.encode_component(value, Addressable::URI::CharacterClasses::UNRESERVED)`
    let encode = |value: &str| {
        String::from_utf8(crate::vendor::addressable_uri::encode_component(
            value.as_bytes(),
            crate::vendor::addressable_uri::CharClass::Unreserved,
            b"",
        ))
        .unwrap_or_default()
    };

    if let Some(user) = user.filter(|u| !is_blank(u)) {
        uri.set_user(&encode(user))?;
    }

    if let Some(password) = password.filter(|p| !is_blank(p)) {
        uri.set_password(&encode(password))?;
    }

    Ok(Some(uri.normalize()?.to_s()))
}

/// `construct_uri` while the configuration is read: upstream reads it in the initializers, where
/// the `InvalidURIError` stops the boot.
fn boot_uri(
    prefix: &str,
    host: &str,
    port: Option<u16>,
    db: Option<i64>,
    user: Option<&str>,
    password: Option<&str>,
) -> Option<String> {
    construct_uri(host, port, db, user, password).unwrap_or_else(|error| {
        panic!("Addressable::URI::InvalidURIError ({error:?}): the {prefix}REDIS_* settings do not form a valid URI")
    })
}

pub type Env = BTreeMap<String, String>;

fn fetch<'a>(env: &'a Env, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str)
}

impl Config {
    pub fn resolve(env: &Env, prefix: &str, is_base: bool, is_test: bool) -> Config {
        let key = |name: &str| format!("{prefix}REDIS_{name}");

        let driver = match fetch(env, "REDIS_DRIVER") {
            Some("ruby") => Driver::Ruby,
            _ => Driver::Hiredis,
        };

        if let Some(url) = fetch(env, &key("URL")) {
            return Config {
                url: url.to_owned(),
                driver,
                sentinels: None,
            };
        }

        let user = fetch(env, &key("USER"));
        let password = fetch(env, &key("PASSWORD"));

        let default_host = is_base.then_some(DEFAULT_HOST);
        let default_port = is_base.then_some(DEFAULT_PORT);
        let default_db = is_base.then_some(DEFAULT_DB);

        let mut host = fetch(env, &key("HOST"))
            .map(str::to_owned)
            .or_else(|| default_host.map(str::to_owned));
        let mut port = fetch(env, &key("PORT")).map(parse_port).or(default_port);
        let mut db = if is_test {
            Some(crate::vendor::ruby_coerce::to_i(fetch(env, "TEST_ENV_NUMBER").unwrap_or("")) + 1)
        } else {
            fetch(env, &key("DB"))
                .map(|value| parse_port(value) as i64)
                .or(default_db)
        };

        let sentinels = setup_sentinels(env, prefix, user, password);

        if let Some(sentinel_config) = &sentinels {
            host = Some(sentinel_config.name.clone());
            port = None;
            db = db.or(Some(0));
        }

        let url = host
            .as_deref()
            .and_then(|host| boot_uri(prefix, host, port, db, user, password));

        match url {
            Some(url) => Config {
                url,
                driver,
                sentinels,
            },
            None if is_base => Config {
                url: boot_uri(
                    prefix,
                    DEFAULT_HOST,
                    Some(DEFAULT_PORT),
                    Some(DEFAULT_DB),
                    user,
                    password,
                )
                .expect("the default host is not blank"),
                driver,
                sentinels,
            },
            None => Config::resolve(env, "", true, is_test),
        }
    }

    pub fn base(env: &Env) -> Config {
        Config::base_in(env, false)
    }

    pub fn base_in(env: &Env, is_test: bool) -> Config {
        Config::resolve(env, "", true, is_test)
    }

    pub fn sidekiq(env: &Env) -> Config {
        Config::sidekiq_in(env, false)
    }

    pub fn sidekiq_in(env: &Env, is_test: bool) -> Config {
        Config::resolve(env, "SIDEKIQ_", false, is_test)
    }

    pub fn cache(env: &Env) -> Config {
        Config::cache_in(env, false)
    }

    pub fn cache_in(env: &Env, is_test: bool) -> Config {
        Config::resolve(env, "CACHE_", false, is_test)
    }

    pub fn cache_config(env: &Env, worker_concurrency: Option<i64>) -> CacheConfig {
        Config::cache_config_in(env, false, worker_concurrency)
    }

    pub fn cache_config_in(
        env: &Env,
        is_test: bool,
        worker_concurrency: Option<i64>,
    ) -> CacheConfig {
        CacheConfig {
            config: Config::cache_in(env, is_test),
            namespace: CACHE_NAMESPACE,
            expires_in: CACHE_EXPIRES_IN,
            connect_timeout: CACHE_CONNECT_TIMEOUT,
            pool: PoolConfig {
                size: worker_concurrency.unwrap_or_else(|| max_threads(env)),
                timeout: CACHE_POOL_TIMEOUT,
            },
        }
    }
}

pub const CACHE_NAMESPACE: &str = "cache";
pub const CACHE_EXPIRES_IN: i64 = 600;
pub const CACHE_CONNECT_TIMEOUT: i64 = 5;
pub const CACHE_POOL_TIMEOUT: i64 = 5;
pub const DEFAULT_MAX_THREADS: i64 = 5;

fn max_threads(env: &Env) -> i64 {
    match fetch(env, "MAX_THREADS") {
        Some(value) => value.trim().parse().unwrap_or(DEFAULT_MAX_THREADS),
        None => DEFAULT_MAX_THREADS,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolConfig {
    pub size: i64,
    pub timeout: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheConfig {
    pub config: Config,
    pub namespace: &'static str,
    pub expires_in: i64,
    pub connect_timeout: i64,
    pub pool: PoolConfig,
}

pub fn setup_sentinels(
    env: &Env,
    prefix: &str,
    default_user: Option<&str>,
    default_password: Option<&str>,
) -> Option<SentinelConfig> {
    let key = |name: &str| format!("{prefix}REDIS_{name}");

    let name = fetch(env, &key("SENTINEL_MASTER"))?;
    let sentinel_port = fetch(env, &key("SENTINEL_PORT"))
        .map(parse_port)
        .unwrap_or(DEFAULT_SENTINEL_PORT);

    let sentinels = parse_sentinels(fetch(env, &key("SENTINELS")), sentinel_port)?;

    if is_blank(name) {
        return None;
    }

    Some(SentinelConfig {
        name: name.to_owned(),
        sentinels,
        username: fetch(env, &key("SENTINEL_USERNAME"))
            .or(default_user)
            .map(str::to_owned),
        password: fetch(env, &key("SENTINEL_PASSWORD"))
            .or(default_password)
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn cache_config_carries_the_fixed_options() {
        let cfg = Config::cache_config(&env(&[]), None);
        assert_eq!(cfg.config, Config::cache(&env(&[])));
        assert_eq!(cfg.namespace, "cache");
        assert_eq!(cfg.expires_in, 600);
        assert_eq!(cfg.connect_timeout, 5);
        assert_eq!(cfg.pool.timeout, 5);
        assert_eq!(cfg.pool.size, 5);
        assert_eq!(
            Config::cache_config(&env(&[("MAX_THREADS", "8")]), None)
                .pool
                .size,
            8
        );
        assert_eq!(
            Config::cache_config(&env(&[("MAX_THREADS", "x")]), None)
                .pool
                .size,
            5
        );
        assert_eq!(
            Config::cache_config(&env(&[("MAX_THREADS", "8")]), Some(25))
                .pool
                .size,
            25
        );
    }

    #[test]
    fn a_url_wins_over_every_component() {
        let config = Config::base(&env(&[
            ("REDIS_URL", "redis://explicit.example/9"),
            ("REDIS_HOST", "ignored"),
        ]));

        assert_eq!(config.url, "redis://explicit.example/9");
    }

    #[test]
    fn the_defaults_build_a_localhost_url() {
        let config = Config::base(&env(&[]));
        assert_eq!(config.url, "redis://localhost:6379/0");
        assert_eq!(config.driver, Driver::Hiredis);
        assert_eq!(
            Config::base_in(&env(&[]), true).url,
            "redis://localhost:6379/1"
        );
        assert_eq!(
            Config::base_in(&env(&[("TEST_ENV_NUMBER", "4")]), true).url,
            "redis://localhost:6379/5"
        );
        assert_eq!(
            Config::cache_config_in(&env(&[("TEST_ENV_NUMBER", "2")]), true, None)
                .config
                .url,
            "redis://localhost:6379/3"
        );
    }

    #[test]
    fn the_driver_is_hiredis_unless_exactly_ruby() {
        assert_eq!(
            Config::base(&env(&[("REDIS_DRIVER", "ruby")])).driver,
            Driver::Ruby
        );
        assert_eq!(
            Config::base(&env(&[("REDIS_DRIVER", "Ruby")])).driver,
            Driver::Hiredis
        );
        assert_eq!(Config::base(&env(&[])).driver, Driver::Hiredis);
    }

    #[test]
    fn a_blank_host_falls_back_instead_of_recursing() {
        for value in ["", "   "] {
            let config = Config::base(&env(&[("REDIS_HOST", value)]));
            assert_eq!(
                config.url, "redis://localhost:6379/0",
                "REDIS_HOST={value:?}"
            );
        }
    }

    #[test]
    fn bracketed_ipv6_sentinels_survive() {
        let parsed = parse_sentinels(Some("[::1]:26379"), DEFAULT_SENTINEL_PORT).unwrap();

        assert_eq!(
            parsed,
            vec![Sentinel {
                host: "::1".into(),
                port: 26_379
            }]
        );

        let several = parse_sentinels(Some("[fe80::1]:1,[::2]:2"), DEFAULT_SENTINEL_PORT).unwrap();
        assert_eq!(several.len(), 2);
        assert_eq!(several[0].host, "fe80::1");
        assert_eq!(several[1].port, 2);
    }

    #[test]
    fn sentinels_need_both_a_master_and_a_list() {
        let both = Config::base(&env(&[
            ("REDIS_SENTINEL_MASTER", "mymaster"),
            ("REDIS_SENTINELS", "a:1"),
        ]));
        assert!(both.sentinels.is_some());
        assert_eq!(both.url, "redis://mymaster/0");

        assert!(Config::base(&env(&[("REDIS_SENTINEL_MASTER", "m")]))
            .sentinels
            .is_none());
        assert!(Config::base(&env(&[("REDIS_SENTINELS", "a:1")]))
            .sentinels
            .is_none());
    }

    #[test]
    fn sentinel_credentials_default_to_the_redis_ones() {
        let config = Config::base(&env(&[
            ("REDIS_SENTINEL_MASTER", "m"),
            ("REDIS_SENTINELS", "a"),
            ("REDIS_USER", "u"),
            ("REDIS_PASSWORD", "p"),
        ]));

        let sentinels = config.sentinels.expect("configured");
        assert_eq!(sentinels.username.as_deref(), Some("u"));
        assert_eq!(sentinels.password.as_deref(), Some("p"));
        assert_eq!(sentinels.sentinels[0].port, DEFAULT_SENTINEL_PORT);
    }

    #[test]
    fn credentials_are_percent_encoded() {
        let url = construct_uri("h", Some(6379), Some(0), Some("us er"), Some("p@ss word"))
            .expect("a valid uri")
            .expect("a url");

        assert_eq!(url, "redis://us%20er:p%40ss%20word@h:6379/0");
    }

    #[test]
    fn credentials_that_would_split_the_userinfo_are_encoded() {
        for (user, password, url) in [
            ("user", "p@ss#word", "redis://user:p%40ss%23word@h:6379/0"),
            ("u/ser", "pa?ss", "redis://u%2Fser:pa%3Fss@h:6379/0"),
            ("us:er", "pass", "redis://us%3Aer:pass@h:6379/0"),
        ] {
            assert_eq!(
                construct_uri("h", Some(6379), Some(0), Some(user), Some(password)),
                Ok(Some(url.to_owned())),
                "{user:?} {password:?}"
            );
        }
    }
}
