use mastodon::support::mastodon::cli::cache::{self, RecountType, Summary};
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

const ACCOUNT_A: i64 = 9_845_100_001;
const ACCOUNT_B: i64 = 9_845_100_002;
const ROOT_STATUS: i64 = 9_845_200_001;
const REPLY_STATUS: i64 = 9_845_200_002;
const DIRECT_REPLY_STATUS: i64 = 9_845_200_003;
const REBLOG_STATUS: i64 = 9_845_200_004;
const DELETED_STATUS: i64 = 9_845_200_005;
const QUOTING_STATUS: i64 = 9_845_200_006;
const IDS: [i64; 6] = [
    ROOT_STATUS,
    REPLY_STATUS,
    DIRECT_REPLY_STATUS,
    REBLOG_STATUS,
    DELETED_STATUS,
    QUOTING_STATUS,
];

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM quotes WHERE status_id=ANY($1) OR quoted_status_id=ANY($1)")
        .bind(&IDS[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM favourites WHERE status_id=ANY($1)")
        .bind(&IDS[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&IDS[..])
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&[ACCOUNT_A, ACCOUNT_B][..])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&[ACCOUNT_A, ACCOUNT_B][..])
        .execute(pool)
        .await;
}

async fn status(
    pool: &PgPool,
    id: i64,
    visibility: i32,
    reply_to: Option<i64>,
    reblog_of: Option<i64>,
    deleted: bool,
) {
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,visibility,in_reply_to_id,reblog_of_id,deleted_at,created_at,updated_at) \
         VALUES ($1,$2,'',$3,$4,$5,CASE WHEN $6 THEN now() ELSE NULL END,now(),now())",
    )
    .bind(id)
    .bind(ACCOUNT_A)
    .bind(visibility)
    .bind(reply_to)
    .bind(reblog_of)
    .bind(deleted)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn cache_recount_matches_ruby_counts_scope_and_messages() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES \
         ($1,'cli-cache-a',now(),now()),($2,'cli-cache-b',now(),now())",
    )
    .bind(ACCOUNT_A)
    .bind(ACCOUNT_B)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_stats \
         (account_id,following_count,followers_count,statuses_count,created_at,updated_at) \
         VALUES ($1,123,123,123,now(),now()),($2,123,123,123,now(),now())",
    )
    .bind(ACCOUNT_A)
    .bind(ACCOUNT_B)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now()),($2,$1,now(),now())",
    )
    .bind(ACCOUNT_A)
    .bind(ACCOUNT_B)
    .execute(&pool)
    .await
    .unwrap();
    status(&pool, ROOT_STATUS, 0, None, None, false).await;
    status(&pool, REPLY_STATUS, 0, Some(ROOT_STATUS), None, false).await;
    status(
        &pool,
        DIRECT_REPLY_STATUS,
        3,
        Some(ROOT_STATUS),
        None,
        false,
    )
    .await;
    status(&pool, REBLOG_STATUS, 0, None, Some(ROOT_STATUS), false).await;
    status(&pool, DELETED_STATUS, 0, None, Some(ROOT_STATUS), true).await;
    status(&pool, QUOTING_STATUS, 0, None, None, false).await;
    sqlx::query(
        "INSERT INTO status_stats \
         (status_id,replies_count,reblogs_count,favourites_count,quotes_count,created_at,updated_at) \
         VALUES ($1,123,123,123,123,now(),now())",
    )
    .bind(ROOT_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) VALUES ($1,$2,now(),now())",
    )
    .bind(ACCOUNT_B)
    .bind(ROOT_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO quotes (account_id,quoted_account_id,status_id,quoted_status_id,state,created_at,updated_at) \
         VALUES ($1,$1,$2,$3,1,now(),now())",
    )
    .bind(ACCOUNT_A)
    .bind(QUOTING_STATUS)
    .bind(ROOT_STATUS)
    .execute(&pool)
    .await
    .unwrap();

    let accounts = cache::recount(&pool, RecountType::Accounts, 2, false)
        .await
        .unwrap();
    assert!(accounts.processed >= 2);
    let account_counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT following_count,followers_count,statuses_count FROM account_stats WHERE account_id=$1",
    )
    .bind(ACCOUNT_A)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(account_counts, (1, 1, 4));

    let statuses = cache::recount(&pool, RecountType::Statuses, 2, false)
        .await
        .unwrap();
    assert!(statuses.processed >= 5);
    let status_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT replies_count,reblogs_count,favourites_count,quotes_count \
         FROM status_stats WHERE status_id=$1",
    )
    .bind(ROOT_STATUS)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(status_counts, (1, 1, 1, 1));

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_cache.json")).unwrap();
    assert_eq!(
        format!(
            "\n{}\n",
            cache::recount_message(&Summary {
                processed: 2,
                errors: Vec::new()
            })
        ),
        fixture["accounts"].as_str().unwrap()
    );
    assert_eq!(
        cache::recount_type("other-type").unwrap_err().to_string(),
        fixture["unknown"].as_str().unwrap()
    );
    assert!(matches!(
        cache::recount(&pool, RecountType::Accounts, 0, false).await,
        Err(cache::Error::InvalidConcurrency)
    ));
    cache::clear(None).await.unwrap();
    if let Ok(mut redis) = mastodon::config::redis::connect().await {
        let namespace = format!("cli-cache-test-{ACCOUNT_A}");
        let matching = format!("{namespace}:entry");
        let survivor = format!("{namespace}-other:entry");
        redis.set::<_, _, ()>(&matching, "cached").await.unwrap();
        redis.set::<_, _, ()>(&survivor, "kept").await.unwrap();
        cache::clear_namespace(&mut redis, &namespace)
            .await
            .unwrap();
        assert!(!redis.exists::<_, bool>(&matching).await.unwrap());
        assert_eq!(redis.get::<_, String>(&survivor).await.unwrap(), "kept");
        redis.del::<_, ()>(&survivor).await.unwrap();
    }
    cleanup(&pool).await;
}
