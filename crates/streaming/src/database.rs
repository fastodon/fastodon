use crate::env::Env;
use crate::pg_connection_string::{self, Ssl, SslObject};
use crate::utils::parse_int_from_env_value;
use deadpool_postgres::{
    Config as DeadpoolConfig, ManagerConfig, Pool, RecyclingMethod, Runtime, SslMode,
};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SslSetting {
    Disabled,
    Options(SslObject),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PoolConfig {
    pub user: Option<String>,
    pub password: Option<String>,
    pub database: Option<String>,
    pub host: Option<String>,
    pub port: Option<i64>,
    pub options: Option<String>,
    pub ssl: Option<SslSetting>,
    pub max: i64,
    pub connection_timeout_millis: u64,
    pub application_name: String,
}

const PG_DEFAULT_HOST: &str = "localhost";
const PG_DEFAULT_PORT: i64 = 5432;

fn production_config(env: &Env) -> Result<PoolConfig, String> {
    Ok(PoolConfig {
        user: Some(env.falsy_or("DB_USER", "mastodon").to_string()),
        password: Some(env.falsy_or("DB_PASS", "").to_string()),
        database: Some(env.falsy_or("DB_NAME", "mastodon_production").to_string()),
        host: Some(env.falsy_or("DB_HOST", "localhost").to_string()),
        port: Some(parse_int_from_env_value(
            env.get("DB_PORT"),
            5432,
            "DB_PORT",
        )?),
        ..Default::default()
    })
}

pub fn config_from_env(env: &Env) -> Result<PoolConfig, String> {
    parse_int_from_env_value(env.get("DB_PORT"), PG_DEFAULT_PORT, "DB_PORT")?;

    let mut base_config = if env.has_non_empty("DATABASE_URL") {
        let database_url = env.get("DATABASE_URL").unwrap_or_default();
        let parsed_url = pg_connection_string::parse(database_url, false).map_err(|err| err.0)?;

        let mut base_config = PoolConfig {
            password: parsed_url.password.clone(),
            host: parsed_url.host.clone(),
            user: parsed_url.user.clone(),
            database: parsed_url.database.clone(),
            options: parsed_url.options.clone(),
            ..Default::default()
        };

        if let Some(port) = parsed_url.port.as_deref().filter(|port| !port.is_empty()) {
            base_config.port = Some(port.parse().map_err(|_| {
                "Invalid port specified in DATABASE_URL environment variable".to_string()
            })?);
        }

        base_config.ssl = match parsed_url.ssl {
            Some(Ssl::Bool(false)) => Some(SslSetting::Disabled),
            Some(Ssl::Bool(true)) => Some(SslSetting::Options(SslObject::default())),
            Some(Ssl::Object(object)) => Some(SslSetting::Options(object)),
            Some(Ssl::Raw(_)) | None => None,
        };

        if base_config
            .password
            .as_deref()
            .unwrap_or_default()
            .is_empty()
            && env.has_non_empty("DB_PASS")
        {
            base_config.password = env.get("DB_PASS").map(String::from);
        }

        base_config
    } else {
        let mut base_config = production_config(env)?;

        if env.has_non_empty("DB_SSLMODE") {
            base_config.ssl = match env.get("DB_SSLMODE").unwrap_or_default() {
                "disable" | "" => Some(SslSetting::Disabled),
                "no-verify" => Some(SslSetting::Options(SslObject {
                    reject_unauthorized: Some(false),
                    ..Default::default()
                })),
                _ => Some(SslSetting::Options(SslObject::default())),
            };
        }

        base_config
    };

    base_config.max = parse_int_from_env_value(env.get("DB_POOL"), 10, "DB_POOL")?;
    base_config.connection_timeout_millis = 15000;
    base_config.application_name = String::new();

    Ok(base_config)
}

fn effective_pool_config(config: &PoolConfig, env: &Env) -> Result<PoolConfig, String> {
    let mut effective = config.clone();

    if effective.user.as_deref().unwrap_or_default().is_empty() {
        effective.user = env
            .get("PGUSER")
            .filter(|value| !value.is_empty())
            .or_else(|| env.get("USER").filter(|value| !value.is_empty()))
            .map(String::from);
    }
    if effective.password.as_deref().unwrap_or_default().is_empty() {
        effective.password = env
            .get("PGPASSWORD")
            .filter(|value| !value.is_empty())
            .map(String::from);
    }
    if effective.database.as_deref().unwrap_or_default().is_empty() {
        effective.database = env
            .get("PGDATABASE")
            .filter(|value| !value.is_empty())
            .map(String::from)
            .or_else(|| effective.user.clone());
    }
    if effective.host.as_deref().unwrap_or_default().is_empty() {
        effective.host = Some(
            env.get("PGHOST")
                .filter(|value| !value.is_empty())
                .unwrap_or(PG_DEFAULT_HOST)
                .to_string(),
        );
    }
    if effective.port.is_none() || effective.port == Some(0) {
        effective.port = Some(parse_int_from_env_value(
            env.get("PGPORT"),
            PG_DEFAULT_PORT,
            "PGPORT",
        )?);
    }
    if effective.options.as_deref().unwrap_or_default().is_empty() {
        effective.options = env
            .get("PGOPTIONS")
            .filter(|value| !value.is_empty())
            .map(String::from);
    }
    if effective.ssl.is_none() {
        effective.ssl = match env.get("PGSSLMODE") {
            Some("disable") => Some(SslSetting::Disabled),
            Some("prefer" | "require" | "verify-ca" | "verify-full") => {
                Some(SslSetting::Options(SslObject::default()))
            }
            Some("no-verify") => Some(SslSetting::Options(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            })),
            _ => None,
        };
    }

    Ok(effective)
}

fn deadpool_config(config: &PoolConfig, env: &Env) -> Result<DeadpoolConfig, String> {
    let config = effective_pool_config(config, env)?;
    let mut pool = DeadpoolConfig::new();
    pool.user = config.user.clone();
    pool.password = config.password.clone();
    pool.dbname = config.database.clone();
    pool.options = config.options.clone();
    pool.host = config.host.clone();
    pool.port = config
        .port
        .map(|port| u16::try_from(port).map_err(|_| format!("Invalid PostgreSQL port: {port}")))
        .transpose()?;
    let timeout = Duration::from_millis(config.connection_timeout_millis);
    pool.connect_timeout = Some(timeout);
    pool.application_name = Some(config.application_name.clone());
    pool.ssl_mode = Some(match &config.ssl {
        Some(SslSetting::Options(_)) => SslMode::Require,
        None | Some(SslSetting::Disabled) => SslMode::Disable,
    });
    pool.manager = Some(ManagerConfig {
        recycling_method: RecyclingMethod::Fast,
    });
    let max = usize::try_from(config.max)
        .ok()
        .filter(|max| *max > 0)
        .ok_or_else(|| format!("Invalid DB_POOL environment variable: {}", config.max))?;
    let mut managed = deadpool_postgres::PoolConfig::new(max);
    managed.timeouts.wait = Some(timeout);
    managed.timeouts.create = Some(timeout);
    pool.pool = Some(managed);

    Ok(pool)
}

pub fn create_pool(config: &PoolConfig) -> Result<Pool, String> {
    create_pool_with_env(config, &Env::from_process())
}

pub fn create_pool_with_env(config: &PoolConfig, env: &Env) -> Result<Pool, String> {
    let effective = effective_pool_config(config, env)?;
    let pool = deadpool_config(config, env)?;

    match &effective.ssl {
        None | Some(SslSetting::Disabled) => pool
            .create_pool(Some(Runtime::Tokio1), tokio_postgres::NoTls)
            .map_err(|error| error.to_string()),
        Some(SslSetting::Options(ssl)) => {
            let mut builder = native_tls::TlsConnector::builder();
            if ssl.reject_unauthorized == Some(false) {
                builder.danger_accept_invalid_certs(true);
                builder.danger_accept_invalid_hostnames(true);
            } else if ssl.check_server_identity {
                builder.danger_accept_invalid_hostnames(true);
            }
            if let Some(ca) = &ssl.ca {
                let certificate = native_tls::Certificate::from_pem(ca.as_bytes())
                    .map_err(|error| format!("Invalid PostgreSQL CA certificate: {error}"))?;
                builder.add_root_certificate(certificate);
            }
            match (&ssl.cert, &ssl.key) {
                (Some(cert), Some(key)) => {
                    let identity =
                        native_tls::Identity::from_pkcs8(cert.as_bytes(), key.as_bytes()).map_err(
                            |error| format!("Invalid PostgreSQL client identity: {error}"),
                        )?;
                    builder.identity(identity);
                }
                (None, None) => {}
                _ => {
                    return Err(
                        "PostgreSQL SSL client certificate and key must be supplied together"
                            .to_owned(),
                    )
                }
            }
            let connector = builder
                .build()
                .map(postgres_native_tls::MakeTlsConnector::new)
                .map_err(|error| format!("Invalid PostgreSQL TLS configuration: {error}"))?;
            pool.create_pool(Some(Runtime::Tokio1), connector)
                .map_err(|error| error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<const N: usize>(vars: [(&str, &str); N]) -> Env {
        vars.into_iter().collect()
    }

    #[test]
    fn production_defaults() {
        let config = config_from_env(&env([])).unwrap();
        assert_eq!(config.user.as_deref(), Some("mastodon"));
        assert_eq!(config.password.as_deref(), Some(""));
        assert_eq!(config.database.as_deref(), Some("mastodon_production"));
        assert_eq!(config.host.as_deref(), Some("localhost"));
        assert_eq!(config.port, Some(5432));
        assert_eq!(config.max, 10);
        assert_eq!(config.connection_timeout_millis, 15000);
        assert_eq!(config.application_name, "");
        assert_eq!(config.ssl, None);
    }

    #[test]
    fn empty_env_values_fall_through_to_defaults() {
        let config = config_from_env(&env([("DB_USER", ""), ("DB_NAME", "")])).unwrap();
        assert_eq!(config.user.as_deref(), Some("mastodon"));
        assert_eq!(config.database.as_deref(), Some("mastodon_production"));
    }

    #[test]
    fn database_url_takes_precedence() {
        let config = config_from_env(&env([
            ("DATABASE_URL", "postgres://u:p@dbhost:5433/mydb"),
            ("DB_HOST", "ignored"),
            ("DB_NAME", "ignored"),
        ]))
        .unwrap();

        assert_eq!(config.host.as_deref(), Some("dbhost"));
        assert_eq!(config.database.as_deref(), Some("mydb"));
        assert_eq!(config.user.as_deref(), Some("u"));
        assert_eq!(config.password.as_deref(), Some("p"));
        assert_eq!(config.port, Some(5433));
    }

    #[test]
    fn an_empty_database_url_falls_through_to_the_environment_config() {
        let config =
            config_from_env(&env([("DATABASE_URL", ""), ("DB_NAME", "from_env")])).unwrap();
        assert_eq!(config.database.as_deref(), Some("from_env"));
    }

    #[test]
    fn db_pass_overrides_a_url_without_a_password() {
        let config = config_from_env(&env([
            ("DATABASE_URL", "postgres://u@dbhost/mydb"),
            ("DB_PASS", "secret"),
        ]))
        .unwrap();
        assert_eq!(config.password.as_deref(), Some("secret"));
    }

    #[test]
    fn db_pass_does_not_override_a_password_in_the_url() {
        let config = config_from_env(&env([
            ("DATABASE_URL", "postgres://u:fromurl@dbhost/mydb"),
            ("DB_PASS", "secret"),
        ]))
        .unwrap();
        assert_eq!(config.password.as_deref(), Some("fromurl"));
    }

    #[test]
    fn absent_url_port_leaves_the_key_unset() {
        let config =
            config_from_env(&env([("DATABASE_URL", "postgres://u:p@dbhost/mydb")])).unwrap();
        assert_eq!(config.port, None);
    }

    #[test]
    fn db_sslmode_variants() {
        let disabled = config_from_env(&env([("DB_SSLMODE", "disable")])).unwrap();
        assert_eq!(disabled.ssl, Some(SslSetting::Disabled));

        let no_verify = config_from_env(&env([("DB_SSLMODE", "no-verify")])).unwrap();
        assert_eq!(
            no_verify.ssl,
            Some(SslSetting::Options(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            }))
        );

        let other = config_from_env(&env([("DB_SSLMODE", "require")])).unwrap();
        assert_eq!(other.ssl, Some(SslSetting::Options(SslObject::default())));

        let empty = config_from_env(&env([("DB_SSLMODE", "")])).unwrap();
        assert_eq!(empty.ssl, None);
    }

    #[test]
    fn db_sslmode_is_ignored_when_database_url_is_set() {
        let config = config_from_env(&env([
            ("DATABASE_URL", "postgres://u:p@dbhost/mydb"),
            ("DB_SSLMODE", "no-verify"),
        ]))
        .unwrap();
        assert_eq!(config.ssl, None);
    }

    #[test]
    fn a_malformed_db_port_is_rejected_even_when_it_would_go_unused() {
        let expected = "Invalid DB_PORT environment variable: abc";

        let err = config_from_env(&env([
            ("DATABASE_URL", "postgres://u:p@dbhost:5433/mydb"),
            ("DB_PORT", "abc"),
        ]))
        .unwrap_err();
        assert_eq!(err, expected);

        let err = config_from_env(&env([("DB_PORT", "abc")])).unwrap_err();
        assert_eq!(err, expected);

        let err = config_from_env(&env([("DB_PORT", "abc"), ("DB_POOL", "lots")])).unwrap_err();
        assert_eq!(err, expected);

        let err = config_from_env(&env([
            ("DATABASE_URL", "postgres://u:p@dbhost:notaport/mydb"),
            ("DB_PORT", "abc"),
        ]))
        .unwrap_err();
        assert_eq!(err, expected);
    }

    #[test]
    fn db_pool_is_configurable() {
        let config = config_from_env(&env([("DB_POOL", "25")])).unwrap();
        assert_eq!(config.max, 25);

        let err = config_from_env(&env([("DB_POOL", "lots")])).unwrap_err();
        assert_eq!(err, "Invalid DB_POOL environment variable: lots");
    }

    #[test]
    fn pool_creation_wires_plain_and_tls_configs() {
        let plain = config_from_env(&env([])).unwrap();
        let wired = deadpool_config(&plain, &env([])).unwrap();
        assert_eq!(wired.options, None);
        assert_eq!(
            wired.connect_timeout,
            Some(Duration::from_millis(plain.connection_timeout_millis))
        );
        let managed = wired.pool.unwrap();
        assert_eq!(managed.timeouts.wait, wired.connect_timeout);
        assert_eq!(managed.timeouts.create, wired.connect_timeout);
        assert_eq!(wired.ssl_mode, Some(SslMode::Disable));
        assert!(create_pool(&plain).is_ok());

        let tls = config_from_env(&env([("DB_SSLMODE", "no-verify")])).unwrap();
        let wired = deadpool_config(&tls, &env([])).unwrap();
        assert_eq!(wired.ssl_mode, Some(SslMode::Require));
        assert!(create_pool(&tls).is_ok());
    }

    #[test]
    fn connection_options_reach_the_driver() {
        let config = config_from_env(&env([(
            "DATABASE_URL",
            "postgres://u:p@dbhost/mydb?options=-c%20statement_timeout%3D5000",
        )]))
        .unwrap();
        let wired = deadpool_config(&config, &env([])).unwrap();
        assert_eq!(wired.options.as_deref(), Some("-c statement_timeout=5000"));
    }

    #[test]
    fn pg_environment_fills_values_left_to_the_driver() {
        let config =
            config_from_env(&env([("DATABASE_URL", "postgres:///"), ("DB_PASS", "")])).unwrap();
        let runtime_env = env([
            ("PGUSER", "pg-user"),
            ("PGPASSWORD", "pg-password"),
            ("PGDATABASE", "pg-database"),
            ("PGHOST", "pg-host"),
            ("PGPORT", "5544"),
            ("PGOPTIONS", "-c search_path=public"),
            ("PGSSLMODE", "no-verify"),
        ]);
        let effective = effective_pool_config(&config, &runtime_env).unwrap();
        assert_eq!(effective.user.as_deref(), Some("pg-user"));
        assert_eq!(effective.password.as_deref(), Some("pg-password"));
        assert_eq!(effective.database.as_deref(), Some("pg-database"));
        assert_eq!(effective.host.as_deref(), Some("pg-host"));
        assert_eq!(effective.port, Some(5544));
        assert_eq!(effective.options.as_deref(), Some("-c search_path=public"));
        assert_eq!(
            effective.ssl,
            Some(SslSetting::Options(SslObject {
                reject_unauthorized: Some(false),
                ..Default::default()
            }))
        );
    }

    #[test]
    fn pool_creation_rejects_values_that_would_wrap() {
        let mut config = config_from_env(&env([])).unwrap();
        config.port = Some(70_000);
        assert_eq!(
            create_pool(&config).unwrap_err(),
            "Invalid PostgreSQL port: 70000"
        );

        config.port = Some(5432);
        config.max = -1;
        assert_eq!(
            create_pool(&config).unwrap_err(),
            "Invalid DB_POOL environment variable: -1"
        );
    }
}
