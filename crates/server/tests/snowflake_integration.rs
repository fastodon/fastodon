use std::time::Duration;

use mastodon::support::snowflake;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, Executor, PgConnection, PgPool, Row};

fn base_url() -> String {
    std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned())
}

fn with_db(url: &str, db: &str) -> String {
    match url.rsplit_once('/') {
        Some((prefix, _)) => format!("{prefix}/{db}"),
        None => format!("{url}/{db}"),
    }
}

async fn provision(base: &str, scratch: &str) -> Option<PgPool> {
    let maintenance = with_db(base, "postgres");
    let mut conn = match PgConnection::connect(&maintenance).await {
        Ok(c) => c,
        Err(_) => {
            eprintln!("skipping: PostgreSQL unavailable");
            return None;
        }
    };
    let _ = conn
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {scratch} WITH (FORCE)"
        )))
        .await;
    conn.execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {scratch}")))
        .await
        .expect("create scratch database");
    conn.close().await.ok();

    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .max_connections(2)
        .connect(&with_db(base, scratch))
        .await
        .expect("connect to scratch database");
    mastodon::db::migrate(&pool).await.expect("run migrations");
    Some(pool)
}

async fn teardown(base: &str, scratch: &str, pool: PgPool) {
    pool.close().await;
    if let Ok(mut conn) = PgConnection::connect(&with_db(base, "postgres")).await {
        let _ = conn
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE IF EXISTS {scratch} WITH (FORCE)"
            )))
            .await;
        conn.close().await.ok();
    }
}

fn assert_recent(id: i64) {
    let decoded = snowflake::to_time_seconds(id);
    let now = chrono::Utc::now().timestamp();
    assert!(
        (now - decoded).abs() < 86_400,
        "id {id} decodes to epoch {decoded}, far from now {now}"
    );
}

#[tokio::test]
async fn timestamp_id_function_and_sequences_and_retry() {
    let base = base_url();
    let scratch = "mastodon_rs_snowflake_test";
    let Some(pool) = provision(&base, scratch).await else {
        return;
    };

    assert!(snowflake::timestamp_id_defined(&pool).await.unwrap());
    snowflake::define_timestamp_id(&mut pool.acquire().await.unwrap())
        .await
        .unwrap();
    assert!(snowflake::timestamp_id_defined(&pool).await.unwrap());

    pool.execute(
        "CREATE TABLE snowflake_probe (\
             id bigint PRIMARY KEY DEFAULT timestamp_id('snowflake_probe'::text), \
             val integer NOT NULL)",
    )
    .await
    .unwrap();

    snowflake::ensure_id_sequences_exist(&mut pool.acquire().await.unwrap())
        .await
        .unwrap();
    let seq_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_class WHERE relkind = 'S' AND relname = 'snowflake_probe_id_seq')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(seq_exists, "ensure_id_sequences_exist created the sequence");

    let default_id: i64 = sqlx::query("INSERT INTO snowflake_probe (val) VALUES (1) RETURNING id")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get(0);
    assert_recent(default_id);

    let occupied: i64 = 9_000_000_000_000_000;
    sqlx::query("INSERT INTO snowflake_probe (id, val) VALUES ($1, 2)")
        .bind(occupied)
        .execute(&pool)
        .await
        .unwrap();

    let mut attempts = 0;
    let inserted: i64 = snowflake::insert_with_snowflake(Some(occupied), |id| {
        attempts += 1;
        let pool = pool.clone();
        async move {
            let id = id.expect("backdated path supplies an id");
            sqlx::query("INSERT INTO snowflake_probe (id, val) VALUES ($1, 3)")
                .bind(id)
                .execute(&pool)
                .await
                .map(|_| id)
        }
    })
    .await
    .expect("retry eventually finds a free id");
    assert!(attempts >= 2, "the first attempt must have collided");
    assert!(inserted >= occupied, "retry bumps the id upward");
    assert_ne!(inserted, occupied);

    snowflake::reinstall_timestamp_id(&pool).await.unwrap();
    let after_reinstall: i64 =
        sqlx::query("INSERT INTO snowflake_probe (val) VALUES (4) RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get(0);
    assert_recent(after_reinstall);

    teardown(&base, scratch, pool).await;
}
