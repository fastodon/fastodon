use mastodon::models::account_conversation::AccountConversation;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const RECIPIENT: i64 = 9_697_000_001;
const SENDER: i64 = 9_697_000_002;
const THIRD: i64 = 9_697_000_003;
const CONVERSATION: i64 = 9_697_000_010;
const HIGH_STATUS: i64 = 9_697_000_102;
const LOW_STATUS: i64 = 9_697_000_101;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM account_conversations WHERE account_id=$1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM mentions WHERE status_id=ANY($1)")
        .bind(vec![LOW_STATUS, HIGH_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(vec![LOW_STATUS, HIGH_STATUS])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id=$1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(vec![RECIPIENT, SENDER, THIRD])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn add_and_remove_match_the_model_callbacks() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES \
         ($1,'ac-recipient',now(),now()),($2,'ac-sender',now(),now()),\
         ($3,'ac-third',now(),now())",
    )
    .bind(RECIPIENT)
    .bind(SENDER)
    .bind(THIRD)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1,now(),now())")
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,conversation_id,text,created_at,updated_at) VALUES \
         ($1,$2,$3,'high',now(),now()),($4,$5,$3,'low',now(),now())",
    )
    .bind(HIGH_STATUS)
    .bind(SENDER)
    .bind(CONVERSATION)
    .bind(LOW_STATUS)
    .bind(THIRD)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (status_id,account_id,silent,created_at,updated_at) VALUES \
         ($1,$2,FALSE,now(),now()),($1,$3,FALSE,now(),now()),\
         ($4,$2,FALSE,now(),now()),($4,$5,FALSE,now(),now()),\
         ($1,$5,TRUE,now(),now())",
    )
    .bind(HIGH_STATUS)
    .bind(RECIPIENT)
    .bind(THIRD)
    .bind(LOW_STATUS)
    .bind(SENDER)
    .execute(&pool)
    .await
    .unwrap();

    let first = AccountConversation::add_status(&pool, &mut redis, RECIPIENT, HIGH_STATUS)
        .await
        .unwrap();
    assert_eq!(first.participant_account_ids, vec![SENDER, THIRD]);
    assert_eq!(first.status_ids, vec![HIGH_STATUS]);
    assert_eq!(first.last_status_id, Some(HIGH_STATUS));
    assert!(first.unread);

    let second = AccountConversation::add_status(&pool, &mut redis, RECIPIENT, LOW_STATUS)
        .await
        .unwrap();
    assert_eq!(second.id, first.id, "same compound conversation identity");
    assert_eq!(second.status_ids, vec![LOW_STATUS, HIGH_STATUS]);
    assert_eq!(second.last_status_id, Some(HIGH_STATUS));
    assert!(second.unread);
    assert_eq!(second.lock_version, first.lock_version + 1);

    let duplicate = AccountConversation::add_status(&pool, &mut redis, RECIPIENT, LOW_STATUS)
        .await
        .unwrap();
    assert_eq!(
        duplicate.lock_version, second.lock_version,
        "an existing status returns before save/callback"
    );

    let after_high = AccountConversation::remove_status(&pool, &mut redis, RECIPIENT, HIGH_STATUS)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_high.status_ids, vec![LOW_STATUS]);
    assert_eq!(after_high.last_status_id, Some(LOW_STATUS));

    let destroyed = AccountConversation::remove_status(&pool, &mut redis, RECIPIENT, LOW_STATUS)
        .await
        .unwrap()
        .unwrap();
    assert!(destroyed.status_ids.is_empty());
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM account_conversations WHERE id=$1")
        .bind(first.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    cleanup(&pool).await;
}
