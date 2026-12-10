use std::{fs, path::Path};

use mastodon::support::mastodon::cli::maintenance;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const CATEGORY_1: i64 = 130_300_000_000_000_001;
const CATEGORY_2: i64 = 130_300_000_000_000_002;
const ACCOUNT: i64 = 130_300_000_000_000_011;
const CONVERSATION_1: i64 = 130_300_000_000_000_021;
const CONVERSATION_2: i64 = 130_300_000_000_000_022;
const ACCOUNT_CONVERSATION: i64 = 130_300_000_000_000_031;

#[test]
fn maintenance_text_matches_the_ruby_oracle() {
    let fixture: serde_json::Value = serde_json::from_slice(
        &fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_maintenance.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(maintenance::MIN_SUPPORTED_VERSION, fixture["minimum"]);
    assert_eq!(maintenance::MAX_SUPPORTED_VERSION, fixture["maximum"]);
    assert_eq!(
        maintenance::Error::SchemaTooOld.to_string(),
        fixture["too_old"]
    );
    assert_eq!(
        maintenance::Error::SchemaTooNew.to_string(),
        fixture["too_new"]
    );
    assert_eq!(
        "Your version of the database schema is more recent than this script, this may cause unexpected errors.\n",
        fixture["newer_warning"]
    );
    assert_eq!(
        maintenance::output(&maintenance::Summary {
            messages: vec!["Finished!".to_owned()]
        }),
        fixture["finished"]
    );
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

#[tokio::test]
async fn maintenance_deduplicates_data_restores_indexes_refreshes_views_and_clears_cache() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    sqlx::query("DROP INDEX IF EXISTS index_custom_emoji_categories_on_name")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP INDEX IF EXISTS index_conversations_on_uri")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM account_conversations WHERE id=$1")
        .bind(ACCOUNT_CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM conversations WHERE id=ANY($1)")
        .bind(vec![CONVERSATION_1, CONVERSATION_2])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "DELETE FROM custom_emoji_categories WHERE id=ANY($1) OR name='cli-maintenance-duplicate'",
    )
    .bind(vec![CATEGORY_1, CATEGORY_2])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'cli-maintenance-account',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversations (id,uri,created_at,updated_at) VALUES ($1,'https://cli-maintenance.example/conversation',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),($2,'https://cli-maintenance.example/conversation',TIMESTAMP '2021-01-01',TIMESTAMP '2021-01-01')",
    )
    .bind(CONVERSATION_1)
    .bind(CONVERSATION_2)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_conversations (id,account_id,conversation_id) VALUES ($1,$2,$3)",
    )
    .bind(ACCOUNT_CONVERSATION)
    .bind(ACCOUNT)
    .bind(CONVERSATION_1)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_emoji_categories (id,name,created_at,updated_at) VALUES ($1,'cli-maintenance-duplicate',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),($2,'cli-maintenance-duplicate',TIMESTAMP '2021-01-01',TIMESTAMP '2021-01-01')",
    )
    .bind(CATEGORY_1)
    .bind(CATEGORY_2)
    .execute(&pool)
    .await
    .unwrap();
    redis::cmd("SET")
        .arg("cache:cli-maintenance-cache")
        .arg("present")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    let summary = maintenance::fix_duplicates(&pool, &mut redis, |_| {
        Err(maintenance::Error::InvalidSelection)
    })
    .await
    .unwrap();
    assert_eq!(
        summary.messages.last().map(String::as_str),
        Some("Finished!")
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM custom_emoji_categories WHERE name='cli-maintenance-duplicate'",
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE schemaname='public' AND indexname='index_custom_emoji_categories_on_name')",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT conversation_id FROM account_conversations WHERE id=$1",
        )
        .bind(ACCOUNT_CONVERSATION)
        .fetch_one(&pool)
        .await
        .unwrap(),
        CONVERSATION_2
    );
    assert!(!sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=$1)"
    )
    .bind(CONVERSATION_1)
    .fetch_one(&pool)
    .await
    .unwrap());
    let cached: bool = redis::cmd("EXISTS")
        .arg("cache:cli-maintenance-cache")
        .query_async(&mut redis)
        .await
        .unwrap();
    assert!(!cached);
    sqlx::query("DELETE FROM custom_emoji_categories WHERE id=ANY($1)")
        .bind(vec![CATEGORY_1, CATEGORY_2])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM account_conversations WHERE id=$1")
        .bind(ACCOUNT_CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM conversations WHERE id=ANY($1)")
        .bind(vec![CONVERSATION_1, CONVERSATION_2])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn maintenance_readiness_ignores_stale_sidekiq_entries_and_rejects_live_processes() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let stale = "cli-maintenance-stale-process";
    let active = "cli-maintenance-active-process";
    redis::cmd("DEL")
        .arg(stale)
        .arg(active)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    redis::cmd("SADD")
        .arg("processes")
        .arg(stale)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    let readiness = maintenance::readiness(&pool, &mut redis).await.unwrap();
    assert!(readiness.schema_version >= maintenance::MIN_SUPPORTED_VERSION);
    let stale_present: bool = redis::cmd("SISMEMBER")
        .arg("processes")
        .arg(stale)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert!(!stale_present);
    redis::cmd("HSET")
        .arg(active)
        .arg("info")
        .arg("{}")
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    redis::cmd("SADD")
        .arg("processes")
        .arg(active)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    assert!(matches!(
        maintenance::readiness(&pool, &mut redis).await,
        Err(maintenance::Error::SidekiqRunning)
    ));
    redis::cmd("SREM")
        .arg("processes")
        .arg(active)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
    redis::cmd("DEL")
        .arg(active)
        .query_async::<()>(&mut redis)
        .await
        .unwrap();
}
