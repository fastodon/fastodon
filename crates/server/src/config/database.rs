use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::PgPool;

use crate::config::env::{self, Env, RailsEnv};
use crate::vendor::ruby_coerce;

pub const DEFAULT_POOL: u32 = 5;
pub const CHECKOUT_TIMEOUT_MS: u64 = 5_000;
pub const CONNECT_TIMEOUT_SECONDS: u64 = 15;
/// A pooled connection idle this long is pinged before reuse; a busier one is handed out as is.
/// Short, so that connections left over from a database restart, all idle through the outage, are
/// replaced before a query fails on them.
pub const IDLE_PING_AFTER: Duration = Duration::from_secs(1);
pub const DEFAULT_SSLMODE: &str = "prefer";
pub const DEFAULT_SIDEKIQ_CONCURRENCY: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Replica,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Replica => "replica",
        }
    }

    fn url_key(self) -> &'static str {
        match self {
            Self::Primary => "DATABASE_URL",
            Self::Replica => "REPLICA_DATABASE_URL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbConfig {
    pub role: Role,
    pub url: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub password: String,
    pub database: String,
    pub pool: u32,
    pub sslmode: String,
    pub encoding: String,
    pub prepared_statements: bool,
    pub database_tasks: bool,
    pub application_name: String,
    pub connect_timeout: Duration,
    pub checkout_timeout: Duration,
}

pub fn sidekiq_concurrency(env: &Env) -> u32 {
    match env::get(env, "SIDEKIQ_CONCURRENCY") {
        None | Some("") => DEFAULT_SIDEKIQ_CONCURRENCY,
        Some(value) => ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32,
    }
}

fn pool_size(env: &Env, worker_server: bool) -> u32 {
    let base = if let Some(value) = env::get(env, "DB_POOL") {
        if value.is_empty() {
            DEFAULT_POOL
        } else {
            ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32
        }
    } else if worker_server {
        sidekiq_concurrency(env)
    } else {
        match env::get(env, "MAX_THREADS") {
            None | Some("") => DEFAULT_POOL,
            Some(value) => ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32,
        }
    };
    if worker_server {
        base
    } else {
        base.saturating_mul(crate::config::puma::web_processes(env))
    }
}

fn boolean_env<'a>(env: &'a Env, keys: &[&str], default_value: &'a str) -> bool {
    keys.iter()
        .find_map(|key| env::get(env, key))
        .unwrap_or(default_value)
        == "true"
}

fn first<'a>(env: &'a Env, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| env::get(env, key))
}

impl DbConfig {
    pub fn resolve(env: &Env, rails_env: RailsEnv, role: Role, worker_server: bool) -> Self {
        let replica_overrides = role == Role::Replica && rails_env.is_production();

        let (database, user, password, host, port, prepared_statements) = match rails_env {
            RailsEnv::Test => {
                let database = format!(
                    "{}_test{}",
                    env::get(env, "DB_NAME").unwrap_or("mastodon"),
                    env::get(env, "TEST_ENV_NUMBER").unwrap_or_default()
                );
                (
                    database,
                    env::get(env, "DB_USER").map(str::to_owned),
                    env::get(env, "DB_PASS").unwrap_or_default().to_owned(),
                    env::get(env, "DB_HOST").map(str::to_owned),
                    env::get(env, "DB_PORT").map(str::to_owned),
                    true,
                )
            }
            RailsEnv::Production if replica_overrides => (
                first(env, &["REPLICA_DB_NAME", "DB_NAME"])
                    .unwrap_or("mastodon_production")
                    .to_owned(),
                Some(
                    first(env, &["REPLICA_DB_USER", "DB_USER"])
                        .unwrap_or("mastodon")
                        .to_owned(),
                ),
                first(env, &["REPLICA_DB_PASS", "DB_PASS"])
                    .unwrap_or_default()
                    .to_owned(),
                Some(
                    first(env, &["REPLICA_DB_HOST", "DB_HOST"])
                        .unwrap_or("localhost")
                        .to_owned(),
                ),
                Some(
                    first(env, &["REPLICA_DB_PORT", "DB_PORT"])
                        .unwrap_or("5432")
                        .to_owned(),
                ),
                boolean_env(
                    env,
                    &["REPLICA_PREPARED_STATEMENTS", "PREPARED_STATEMENTS"],
                    "true",
                ),
            ),
            RailsEnv::Production => (
                env::get(env, "DB_NAME")
                    .unwrap_or("mastodon_production")
                    .to_owned(),
                Some(env::get(env, "DB_USER").unwrap_or("mastodon").to_owned()),
                env::get(env, "DB_PASS").unwrap_or_default().to_owned(),
                Some(env::get(env, "DB_HOST").unwrap_or("localhost").to_owned()),
                Some(env::get(env, "DB_PORT").unwrap_or("5432").to_owned()),
                boolean_env(env, &["PREPARED_STATEMENTS"], "true"),
            ),
        };

        Self {
            role,
            url: env::get(env, role.url_key()).map(str::to_owned),
            host,
            port: port.map(|port| ruby_coerce::to_i(&port).clamp(0, i64::from(u16::MAX)) as u16),
            user,
            password,
            database,
            pool: pool_size(env, worker_server),
            sslmode: env::fetch(env, "DB_SSLMODE", DEFAULT_SSLMODE).to_owned(),
            encoding: "UTF8".to_owned(),
            prepared_statements,
            database_tasks: role != Role::Replica
                || !rails_env.is_production()
                || boolean_env(env, &["REPLICA_DB_TASKS"], "true"),
            application_name: String::new(),
            connect_timeout: Duration::from_secs(CONNECT_TIMEOUT_SECONDS),
            checkout_timeout: Duration::from_millis(CHECKOUT_TIMEOUT_MS),
        }
    }

    pub fn from_env() -> Self {
        let env = env::process();
        let rails_env = RailsEnv::from_env(env);
        Self::resolve(env, rails_env, Role::Primary, false)
    }

    pub fn connect_options(&self) -> Result<PgConnectOptions, sqlx::Error> {
        let mut options = vec![
            ("timezone".to_owned(), "UTC".to_owned()),
            ("client_encoding".to_owned(), self.encoding.clone()),
        ];
        if self.role == Role::Replica {
            options.push(("default_transaction_read_only".to_owned(), "on".to_owned()));
        }
        Ok(self.base_connect_options()?.options(options))
    }

    fn base_connect_options(&self) -> Result<PgConnectOptions, sqlx::Error> {
        let ssl_mode = PgSslMode::from_str(sslmode_alias(&self.sslmode))?;

        let mut opts = match &self.url {
            Some(url) => {
                let url = url
                    .replace("sslmode=no-verify", "sslmode=require")
                    .replace("ssl-mode=no-verify", "ssl-mode=require");
                let parsed: PgConnectOptions = url.parse()?;
                if url.contains("sslmode=") || url.contains("ssl-mode=") {
                    parsed
                } else {
                    parsed.ssl_mode(ssl_mode)
                }
            }
            None => {
                let mut opts = PgConnectOptions::new()
                    .ssl_mode(ssl_mode)
                    .database(&self.database);
                if let Some(host) = &self.host {
                    opts = opts.host(host);
                }
                if let Some(port) = self.port {
                    opts = opts.port(port);
                }
                if let Some(user) = &self.user {
                    opts = opts.username(user);
                }
                if !self.password.is_empty() {
                    opts = opts.password(&self.password);
                }
                opts
            }
        };

        if opts.get_application_name().is_none() {
            opts = opts.application_name(&self.application_name);
        }
        if !self.prepared_statements {
            opts = opts.statement_cache_capacity(0);
        }
        Ok(opts)
    }
}

/// Deviation: Mastodon's streaming server reads `DB_SSLMODE` with node-postgres's rules, where
/// `no-verify` means "encrypt, but do not check the certificate". Fastodon reads it with
/// PostgreSQL's rules everywhere, where that is `require`, and keeps `no-verify` as its alias.
fn sslmode_alias(sslmode: &str) -> &str {
    match sslmode {
        "no-verify" => "require",
        other => other,
    }
}

pub async fn connect(config: &DbConfig) -> Result<PgPool, sqlx::Error> {
    let connecting = PgPoolOptions::new()
        .max_connections(config.pool)
        .acquire_timeout(config.checkout_timeout)
        // sqlx pings every connection before handing it out, a round trip in front of every
        // query. Only a connection that sat idle long enough to go stale is pinged here; a broken
        // one is closed and the pool opens another.
        .test_before_acquire(false)
        .before_acquire(|conn, meta| {
            Box::pin(async move {
                use sqlx::Connection;
                if meta.idle_for < IDLE_PING_AFTER {
                    return Ok(true);
                }
                Ok(conn.ping().await.is_ok())
            })
        })
        .connect_with(config.connect_options()?);

    match tokio::time::timeout(config.connect_timeout, connecting).await {
        Ok(pool) => pool,
        Err(_) => Err(sqlx::Error::PoolTimedOut),
    }
}

pub async fn create(config: &DbConfig) -> Result<(), sqlx::Error> {
    let target = config
        .connect_options()?
        .get_database()
        .unwrap_or(&config.database)
        .to_owned();
    let options = config.connect_options()?.database("postgres");
    let connecting = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(config.checkout_timeout)
        .connect_with(options);
    let pool = match tokio::time::timeout(config.connect_timeout, connecting).await {
        Ok(pool) => pool?,
        Err(_) => return Err(sqlx::Error::PoolTimedOut),
    };
    let identifier = target.replace('"', "\"\"");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE \"{identifier}\""
    )))
    .execute(&pool)
    .await?;
    pool.close().await;
    Ok(())
}

pub async fn test_server_connection(config: &DbConfig) -> Result<(), sqlx::Error> {
    let options = config.connect_options()?.database("postgres");
    let connecting = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(config.checkout_timeout)
        .connect_with(options);
    let pool = match tokio::time::timeout(config.connect_timeout, connecting).await {
        Ok(pool) => pool?,
        Err(_) => return Err(sqlx::Error::PoolTimedOut),
    };
    sqlx::query("SELECT 1").execute(&pool).await?;
    pool.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn each_environment_names_its_own_database() {
        let blank = env(&[]);
        assert_eq!(
            DbConfig::resolve(&blank, RailsEnv::Test, Role::Primary, false).database,
            "mastodon_test"
        );
        assert_eq!(
            DbConfig::resolve(&blank, RailsEnv::Production, Role::Primary, false).database,
            "mastodon_production"
        );

        let numbered = env(&[("DB_NAME", "mastodon"), ("TEST_ENV_NUMBER", "3")]);
        assert_eq!(
            DbConfig::resolve(&numbered, RailsEnv::Test, Role::Primary, false).database,
            "mastodon_test3"
        );
    }

    #[test]
    fn only_production_gives_the_replica_its_own_credentials() {
        let pairs = env(&[
            ("DB_NAME", "primary_db"),
            ("DB_HOST", "primary.host"),
            ("DB_USER", "primary_user"),
            ("DB_PASS", "primary_pass"),
            ("DB_PORT", "5432"),
            ("REPLICA_DB_NAME", "replica_db"),
            ("REPLICA_DB_HOST", "replica.host"),
            ("REPLICA_DB_USER", "replica_user"),
            ("REPLICA_DB_PASS", "replica_pass"),
            ("REPLICA_DB_PORT", "5433"),
        ]);

        let replica = DbConfig::resolve(&pairs, RailsEnv::Production, Role::Replica, false);
        assert_eq!(replica.role, Role::Replica);
        assert_eq!(replica.database, "replica_db");
        assert_eq!(replica.host.as_deref(), Some("replica.host"));
        assert_eq!(replica.user.as_deref(), Some("replica_user"));
        assert_eq!(replica.password, "replica_pass");
        assert_eq!(replica.port, Some(5433));
        assert!(replica.database_tasks);
        assert_eq!(
            replica.connect_options().unwrap().get_options(),
            Some("-c timezone=UTC -c client_encoding=UTF8 -c default_transaction_read_only=on")
        );
    }

    #[test]
    fn production_falls_back_to_the_primary_then_to_the_yaml_literals() {
        let only_host = env(&[("REPLICA_DB_HOST", "replica.host")]);
        let replica = DbConfig::resolve(&only_host, RailsEnv::Production, Role::Replica, false);
        assert_eq!(replica.database, "mastodon_production");
        assert_eq!(replica.user.as_deref(), Some("mastodon"));
        assert_eq!(replica.host.as_deref(), Some("replica.host"));
        assert_eq!(replica.port, Some(5432));
        assert_eq!(replica.password, "");
        assert!(replica.prepared_statements);
    }

    #[test]
    fn web_runtime_database_pool_follows_the_erb_fallback_chain() {
        assert_eq!(pool_size(&env(&[]), false), 10);
        assert_eq!(pool_size(&env(&[("MAX_THREADS", "12")]), false), 24);
        assert_eq!(
            pool_size(&env(&[("DB_POOL", "9"), ("MAX_THREADS", "12")]), false),
            18
        );
        assert_eq!(pool_size(&env(&[("MAX_THREADS", "12")]), true), 5);
        assert_eq!(
            pool_size(
                &env(&[("SIDEKIQ_CONCURRENCY", "20"), ("MAX_THREADS", "12")]),
                true
            ),
            20
        );
        assert_eq!(
            pool_size(
                &env(&[("DB_POOL", "9"), ("SIDEKIQ_CONCURRENCY", "20")]),
                true
            ),
            9
        );
        assert_eq!(pool_size(&env(&[("DB_POOL", "")]), false), 10);
        assert_eq!(pool_size(&env(&[("MAX_THREADS", "")]), false), 10);
        assert_eq!(
            pool_size(
                &env(&[("MAX_THREADS", "12"), ("WEB_CONCURRENCY", "3")]),
                false
            ),
            36
        );
        assert_eq!(
            pool_size(
                &env(&[("MAX_THREADS", "12"), ("WEB_CONCURRENCY", "0")]),
                false
            ),
            12
        );
    }

    #[test]
    fn sidekiq_concurrency_matches_the_sidekiq_configuration() {
        assert_eq!(sidekiq_concurrency(&env(&[])), 5);
        assert_eq!(
            sidekiq_concurrency(&env(&[("SIDEKIQ_CONCURRENCY", "25")])),
            25
        );
        assert_eq!(sidekiq_concurrency(&env(&[("DB_POOL", "25")])), 5);
    }

    #[test]
    fn prepared_statements_and_sslmode_read_their_own_switches() {
        let off = env(&[
            ("PREPARED_STATEMENTS", "false"),
            ("DB_SSLMODE", "require"),
            ("REPLICA_DB_TASKS", "false"),
        ]);
        let primary = DbConfig::resolve(&off, RailsEnv::Production, Role::Primary, false);
        assert!(!primary.prepared_statements);
        assert_eq!(primary.sslmode, "require");
        assert_eq!(primary.encoding, "UTF8");
        assert!(primary.database_tasks);
        assert_eq!(
            primary.connect_options().unwrap().get_options(),
            Some("-c timezone=UTC -c client_encoding=UTF8")
        );
        assert!(
            !DbConfig::resolve(&off, RailsEnv::Production, Role::Replica, false)
                .prepared_statements
        );
        assert!(
            !DbConfig::resolve(&off, RailsEnv::Production, Role::Replica, false).database_tasks
        );

        let split = env(&[
            ("PREPARED_STATEMENTS", "false"),
            ("REPLICA_PREPARED_STATEMENTS", "true"),
        ]);
        assert!(
            DbConfig::resolve(&split, RailsEnv::Production, Role::Replica, false)
                .prepared_statements
        );
        assert!(
            !DbConfig::resolve(&split, RailsEnv::Production, Role::Primary, false)
                .prepared_statements
        );

        assert_eq!(
            DbConfig::resolve(&env(&[]), RailsEnv::Production, Role::Primary, false).sslmode,
            "prefer"
        );
    }

    #[test]
    fn no_verify_is_require() {
        assert_eq!(sslmode_alias("no-verify"), "require");
        assert_eq!(sslmode_alias("verify-full"), "verify-full");
        let config = DbConfig::resolve(
            &env(&[("DB_SSLMODE", "no-verify")]),
            RailsEnv::Production,
            Role::Primary,
            false,
        );
        assert!(config.connect_options().is_ok());
        let url = DbConfig::resolve(
            &env(&[("DATABASE_URL", "postgres://u@h/db?sslmode=no-verify")]),
            RailsEnv::Production,
            Role::Primary,
            false,
        );
        assert!(url.connect_options().is_ok());
    }

    #[test]
    fn each_role_reads_the_url_rails_assigns_it() {
        let urls = env(&[
            ("DATABASE_URL", "postgresql://primary.example/one"),
            ("REPLICA_DATABASE_URL", "postgresql://replica.example/two"),
        ]);
        assert_eq!(
            DbConfig::resolve(&urls, RailsEnv::Production, Role::Primary, false).url,
            Some("postgresql://primary.example/one".to_owned())
        );
        assert_eq!(
            DbConfig::resolve(&urls, RailsEnv::Production, Role::Replica, false).url,
            Some("postgresql://replica.example/two".to_owned())
        );

        assert_eq!(
            DbConfig::resolve(
                &env(&[("DATABASE_URL", "postgresql://primary.example/one")]),
                RailsEnv::Production,
                Role::Replica,
                false
            )
            .url,
            None
        );
    }
}
