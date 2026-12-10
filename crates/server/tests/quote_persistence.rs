use mastodon::models::quote::{Quote, State};
use mastodon::models::status_stat::StatusStat;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const AUTHOR: i64 = 9_691_001;
const QUOTED: i64 = 9_691_002;
const STATUS: i64 = 9_691_101;
const QUOTED_STATUS: i64 = 9_691_102;
const LEGACY_STATUS: i64 = 9_691_103;
const QUOTE_ID: i64 = 9_691_201;
const LEGACY_QUOTE: i64 = 9_691_202;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(AUTHOR, "author"), (QUOTED, "quoted")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("quotemodel-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    for (id, account) in [
        (STATUS, AUTHOR),
        (QUOTED_STATUS, QUOTED),
        (LEGACY_STATUS, AUTHOR),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, 'hello', 0, now(), now())",
        )
        .bind(id)
        .bind(account)
        .execute(pool)
        .await
        .unwrap();
    }

    for (id, legacy, status) in [
        (QUOTE_ID, false, STATUS),
        (LEGACY_QUOTE, true, LEGACY_STATUS),
    ] {
        sqlx::query(
            "INSERT INTO quotes (id, account_id, quoted_account_id, status_id, quoted_status_id, \
             state, legacy, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 0, $6, now(), now())",
        )
        .bind(id)
        .bind(AUTHOR)
        .bind(QUOTED)
        .bind(status)
        .bind(QUOTED_STATUS)
        .bind(legacy)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM quotes WHERE id = ANY($1)")
        .bind(vec![QUOTE_ID, LEGACY_QUOTE])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM mentions WHERE status_id = $1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id = ANY($1)")
        .bind(vec![STATUS, QUOTED_STATUS, LEGACY_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(vec![STATUS, QUOTED_STATUS, LEGACY_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![AUTHOR, QUOTED])
        .execute(pool)
        .await;
}

async fn quotes_count(pool: &PgPool) -> i64 {
    StatusStat::find_by_status(pool, QUOTED_STATUS)
        .await
        .unwrap()
        .map(|stat| stat.quotes_count)
        .unwrap_or(0)
}

#[tokio::test]
async fn accepting_and_rejecting_move_the_state_and_the_quotes_counter() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let mut quote = Quote::find(&pool, QUOTE_ID).await.unwrap().unwrap();
    assert_eq!(quote.state(), Some(State::Pending));
    assert!(quote.is_acceptable(), "a non-legacy quote is acceptable");
    assert_eq!(quotes_count(&pool).await, 0);

    quote
        .accept(&pool, &mut redis, Some("https://example.com/approvals/1"))
        .await
        .unwrap();
    assert_eq!(quote.state(), Some(State::Accepted));
    assert_eq!(
        quote.approval_uri.as_deref(),
        Some("https://example.com/approvals/1")
    );
    assert_eq!(quotes_count(&pool).await, 1);

    quote.accept(&pool, &mut redis, None).await.unwrap();
    assert_eq!(
        quotes_count(&pool).await,
        1,
        "re-accepting an accepted quote does not double count"
    );

    quote.reject(&pool).await.unwrap();
    assert_eq!(
        quote.state(),
        Some(State::Revoked),
        "rejecting an accepted quote revokes it"
    );
    assert!(quote.approval_uri.is_none());
    assert_eq!(quotes_count(&pool).await, 0);

    quote.reject(&pool).await.unwrap();
    assert_eq!(
        quote.state(),
        Some(State::Revoked),
        "a revoked quote stays revoked"
    );
    assert_eq!(quotes_count(&pool).await, 0);

    let mut legacy = Quote::find(&pool, LEGACY_QUOTE).await.unwrap().unwrap();
    assert!(!legacy.is_acceptable());
    legacy.accept(&pool, &mut redis, None).await.unwrap();
    assert_eq!(
        quotes_count(&pool).await,
        0,
        "a legacy quote never touches the counter"
    );

    quote.ensure_quoted_access(&pool).await.unwrap();
    let mentions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mentions WHERE status_id = $1 AND account_id = $2 AND silent",
    )
    .bind(STATUS)
    .bind(QUOTED)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(mentions, 1);

    quote
        .ensure_quoted_access(&pool)
        .await
        .expect("a duplicate silent mention is swallowed");

    cleanup(&pool).await;
}
