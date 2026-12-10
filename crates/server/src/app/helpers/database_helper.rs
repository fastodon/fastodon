use sqlx::PgPool;

use crate::config::database::{self, DbConfig, Role};
use crate::config::env::{Env, RailsEnv};

pub const REPLICA_KEYS: [&str; 3] = ["REPLICA_DB_NAME", "REPLICA_DB_HOST", "REPLICA_DATABASE_URL"];

pub fn replica_enabled(env: &Env) -> bool {
    REPLICA_KEYS.iter().any(|key| env.contains_key(*key))
}

#[derive(Debug, Clone)]
pub struct Database {
    primary: PgPool,
    replica: Option<PgPool>,
}

impl Database {
    pub fn new(primary: PgPool, replica: Option<PgPool>) -> Self {
        Self { primary, replica }
    }

    pub async fn connect(
        env: &Env,
        rails_env: RailsEnv,
        worker_server: bool,
    ) -> Result<Self, sqlx::Error> {
        let primary = database::connect(&DbConfig::resolve(
            env,
            rails_env,
            Role::Primary,
            worker_server,
        ))
        .await?;

        let replica = if replica_enabled(env) {
            Some(
                database::connect(&DbConfig::resolve(
                    env,
                    rails_env,
                    Role::Replica,
                    worker_server,
                ))
                .await?,
            )
        } else {
            None
        };

        Ok(Self::new(primary, replica))
    }

    pub fn writing(&self) -> &PgPool {
        &self.primary
    }

    pub fn reading(&self) -> &PgPool {
        self.replica.as_ref().unwrap_or(&self.primary)
    }

    pub fn pools(&self) -> Vec<(&'static str, PgPool)> {
        let mut pools = vec![("primary", self.primary.clone())];
        if let Some(replica) = &self.replica {
            pools.push(("replica", replica.clone()));
        }
        pools
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    use crate::config::env::from_pairs as env;

    #[test]
    fn any_of_the_three_variables_enables_the_replica() {
        assert!(!replica_enabled(&env(&[])));
        assert!(replica_enabled(&env(&[("REPLICA_DB_NAME", "replica")])));
        assert!(replica_enabled(&env(&[(
            "REPLICA_DB_HOST",
            "replica.host"
        )])));
        assert!(replica_enabled(&env(&[(
            "REPLICA_DATABASE_URL",
            "postgresql://replica.example/db"
        )])));
        assert!(!replica_enabled(&env(&[("REPLICA_DB_USER", "replica")])));
    }

    #[tokio::test]
    async fn an_empty_variable_still_enables_it() {
        assert!(replica_enabled(&env(&[("REPLICA_DB_NAME", "")])));
        assert!(replica_enabled(&env(&[("REPLICA_DB_HOST", "")])));
        assert!(replica_enabled(&env(&[("REPLICA_DATABASE_URL", "")])));

        let primary =
            PgPoolOptions::new().connect_lazy_with(PgConnectOptions::new().database("primary"));
        let replica =
            PgPoolOptions::new().connect_lazy_with(PgConnectOptions::new().database("replica"));
        let database = Database::new(primary, Some(replica));
        assert_eq!(
            database.writing().connect_options().get_database(),
            Some("primary")
        );
        assert_eq!(
            database.reading().connect_options().get_database(),
            Some("replica")
        );

        let primary =
            PgPoolOptions::new().connect_lazy_with(PgConnectOptions::new().database("primary"));
        let database = Database::new(primary, None);
        assert_eq!(
            database.reading().connect_options().get_database(),
            Some("primary")
        );
    }
}
