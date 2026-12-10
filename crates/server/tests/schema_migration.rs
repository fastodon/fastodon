use std::process::Command;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, Executor, PgConnection, PgPool};

const GOLDEN: &str = include_str!("fixtures/schema/rails_schema.normalized.sql");
const HISTORICAL_GOLDEN: &str = include_str!("fixtures/schema/rails_historical.normalized.sql");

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

fn dump_normalized(db: &str) -> Option<String> {
    let out = Command::new("pg_dump")
        .args(["--schema-only", "--no-owner", "--no-privileges", db])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(normalize(&strip_sqlx_bookkeeping(&text)))
}

fn normalize(text: &str) -> String {
    let mut kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            !(l.starts_with("\\restrict ")
                || l.starts_with("\\unrestrict ")
                || l.starts_with("SET transaction_timeout = ")
                || l.trim_start().starts_with("--"))
        })
        .collect();
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    let named_not_null = regex::Regex::new(r" CONSTRAINT \S+ NOT NULL").unwrap();
    normalize_timestamp_salt(&named_not_null.replace_all(&kept.join("\n"), " NOT NULL"))
}

fn timestamp_salt_range(text: &str) -> Option<std::ops::Range<usize>> {
    let marker = "md5(table_name || '";
    let start = text.find(marker)? + marker.len();
    let end = start + text[start..].find("' || time_part")?;
    Some(start..end)
}

fn timestamp_salt(text: &str) -> Option<&str> {
    timestamp_salt_range(text).map(|range| &text[range])
}

fn normalize_timestamp_salt(text: &str) -> String {
    let mut output = text.to_owned();
    if let Some(range) = timestamp_salt_range(text) {
        output.replace_range(range, "<random>");
    }
    output
}

fn strip_sqlx_bookkeeping(text: &str) -> String {
    const ENTRY: &str = "\n--\n-- Name: ";
    text.split(ENTRY)
        .filter(|entry| !entry.contains("_sqlx_migrations"))
        .collect::<Vec<_>>()
        .join(ENTRY)
}

async fn provision(base: &str, scratch: &str) -> Option<()> {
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
    Some(())
}

async fn teardown(base: &str, scratch: &str) {
    if let Ok(mut conn) = PgConnection::connect(&with_db(base, "postgres")).await {
        let _ = conn
            .execute(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE IF EXISTS {scratch} WITH (FORCE)"
            )))
            .await;
        conn.close().await.ok();
    }
}

async fn scratch_pool(url: &str) -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .max_connections(1)
        .connect(url)
        .await
        .expect("connect to scratch database")
}

#[tokio::test]
async fn ported_historical_migrations_match_rails() {
    let base = base_url();
    let scratch = "mastodon_rs_first_historical_migrations_test";
    if provision(&base, scratch).await.is_none() {
        return;
    }
    let scratch_url = with_db(&base, scratch);
    let pool = scratch_pool(&scratch_url).await;
    pool.execute("CREATE TABLE schema_migrations (version character varying NOT NULL PRIMARY KEY)")
        .await
        .expect("create Rails migration ledger");
    let mut connection = pool.acquire().await.expect("acquire migration connection");
    let applied = mastodon::db::historical_migrations::run(&mut connection, "default_env", true)
        .await
        .expect("apply historical migrations");
    drop(connection);
    assert_eq!(
        applied,
        mastodon::db::historical_migrations::MIGRATIONS.len()
            + mastodon::db::historical_migrations::POST_MIGRATIONS.len()
    );
    let Some(dumped) = dump_normalized(&scratch_url_dbname(scratch, &base)) else {
        pool.close().await;
        teardown(&base, scratch).await;
        eprintln!("skipping: pg_dump unavailable");
        return;
    };
    pool.close().await;
    teardown(&base, scratch).await;
    assert_eq!(dumped, normalize(HISTORICAL_GOLDEN));
}

#[tokio::test]
async fn schema_roundtrips_to_rails() {
    let base = base_url();
    let scratch = "mastodon_rs_schema_roundtrip_test";
    if provision(&base, scratch).await.is_none() {
        return;
    }
    let scratch_url = with_db(&base, scratch);
    let pool = scratch_pool(&scratch_url).await;
    mastodon::db::MIGRATOR
        .run(&pool)
        .await
        .expect("apply sqlx migrations");
    pool.close().await;

    let Some(dumped) = dump_normalized(&scratch_url_dbname(scratch, &base)) else {
        teardown(&base, scratch).await;
        eprintln!("skipping: pg_dump unavailable");
        return;
    };
    let golden = normalize(GOLDEN);

    teardown(&base, scratch).await;

    assert_eq!(
        dumped, golden,
        "sqlx migration schema diverged from the Rails schema; regenerate with the gen_schema_migration.sh fixture generator"
    );
}

fn scratch_url_dbname(scratch: &str, base: &str) -> String {
    with_db(base, scratch)
}

#[tokio::test]
async fn sqlx_migrator_applies() {
    let base = base_url();
    let scratch = "mastodon_rs_migrator_apply_test";
    if provision(&base, scratch).await.is_none() {
        return;
    }
    let scratch_url = with_db(&base, scratch);
    let pool = scratch_pool(&scratch_url).await;

    assert!(
        mastodon::models::admin_server_check::database_schema_runner::needs_migration(&pool)
            .await
            .expect("schema check before migration")
    );

    mastodon::db::migrate(&pool)
        .await
        .expect("sqlx migrator applies cleanly");

    let versions: Vec<i64> = mastodon::db::historical_migrations::versions().collect();
    let rails_versions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM schema_migrations WHERE version::bigint = ANY($1)",
    )
    .bind(&versions)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rails_versions, versions.len() as i64);

    assert!(
        !mastodon::models::admin_server_check::database_schema_runner::needs_migration(&pool)
            .await
            .expect("schema check after migration")
    );
    assert!(mastodon::db::has_migrated(&pool).await.unwrap());
    mastodon::db::migrate(&pool)
        .await
        .expect("current Rails database migration is a no-op");

    let has_fn: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_proc WHERE proname = 'timestamp_id')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(has_fn, "timestamp_id function created by migration");
    let definition: String =
        sqlx::query_scalar("SELECT pg_get_functiondef('timestamp_id(text)'::regprocedure)")
            .fetch_one(&pool)
            .await
            .unwrap();
    let salt = timestamp_salt(&definition).expect("timestamp_id salt");
    assert_eq!(salt.len(), 32);
    assert!(salt.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(
        Some(salt),
        timestamp_salt(include_str!("../src/db/migrations/0001_initial_schema.sql")),
        "a fresh schema gets its own timestamp_id salt"
    );

    let has_accounts: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM information_schema.tables WHERE table_name = 'accounts')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(has_accounts, "accounts table created by migration");

    mastodon::db::migrate(&pool)
        .await
        .expect("second migrate run is a no-op");

    pool.close().await;
    teardown(&base, scratch).await;
}

async fn assert_current_without_sqlx_metadata(pool: &PgPool) {
    assert!(
        !mastodon::models::admin_server_check::database_schema_runner::needs_migration(pool)
            .await
            .expect("check Rails schema")
    );
    assert!(mastodon::db::has_migrated(pool).await.unwrap());
    mastodon::db::migrate(pool)
        .await
        .expect("current Rails database migration is a no-op");
    let sqlx_exists: bool = sqlx::query_scalar(
        "SELECT to_regclass(current_schema() || '._sqlx_migrations') IS NOT NULL",
    )
    .fetch_one(pool)
    .await
    .expect("check SQLx metadata");
    assert!(!sqlx_exists);
}

#[tokio::test]
async fn rails_schema_is_current_without_sqlx_metadata() {
    let base = base_url();
    let scratch = "mastodon_rs_rails_schema_status_test";
    if provision(&base, scratch).await.is_none() {
        return;
    }
    let scratch_url = with_db(&base, scratch);
    let pool = scratch_pool(&scratch_url).await;
    pool.execute(include_str!("../src/db/migrations/0001_initial_schema.sql"))
        .await
        .expect("load Rails schema");
    let versions: Vec<i64> = mastodon::db::historical_migrations::versions().collect();
    sqlx::query(
        "INSERT INTO schema_migrations (version) SELECT version::text FROM unnest($1::bigint[]) AS version",
    )
    .bind(&versions)
    .execute(&pool)
    .await
    .expect("record Rails migration set");

    assert_current_without_sqlx_metadata(&pool).await;

    pool.close().await;
    teardown(&base, scratch).await;
}

#[tokio::test]
async fn pending_rails_migrations_apply_without_sqlx_metadata() {
    let base = base_url();
    let scratch = "mastodon_rs_rails_pending_migrations_test";
    if provision(&base, scratch).await.is_none() {
        return;
    }
    let scratch_url = with_db(&base, scratch);
    let pool = scratch_pool(&scratch_url).await;
    let versions: Vec<i64> = mastodon::db::historical_migrations::versions().collect();
    let pending = versions[versions.len() - 1].to_string();
    pool.execute("CREATE TABLE schema_migrations (version character varying NOT NULL PRIMARY KEY)")
        .await
        .expect("create Rails migration ledger");
    sqlx::query("INSERT INTO schema_migrations (version) VALUES ($1)")
        .bind(&pending)
        .execute(&pool)
        .await
        .expect("hold back final Rails migration");
    let mut connection = pool.acquire().await.expect("acquire migration connection");
    mastodon::db::historical_migrations::run(&mut connection, "default_env", true)
        .await
        .expect("apply earlier Rails migrations");
    drop(connection);
    sqlx::query("DELETE FROM schema_migrations WHERE version = $1")
        .bind(&pending)
        .execute(&pool)
        .await
        .expect("record incomplete Rails migration set");

    assert!(
        mastodon::models::admin_server_check::database_schema_runner::needs_migration(&pool)
            .await
            .expect("check incomplete Rails schema")
    );
    mastodon::db::migrate(&pool)
        .await
        .expect("pending Rails migrations are applied");
    let final_recorded: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = $1)")
            .bind(&pending)
            .fetch_one(&pool)
            .await
            .expect("check final Rails migration");
    assert!(final_recorded);
    let summaries_kind: String = sqlx::query_scalar(
        "SELECT relkind::text FROM pg_class WHERE relname = 'account_summaries'",
    )
    .fetch_one(&pool)
    .await
    .expect("check final Rails migration effect");
    assert_eq!(summaries_kind, "r");

    assert_current_without_sqlx_metadata(&pool).await;

    pool.close().await;
    teardown(&base, scratch).await;
}
