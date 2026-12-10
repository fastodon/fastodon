use std::time::Duration;

use mastodon::app::lib::collection_reach_finder::find_inboxes;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const OWNER: i64 = 9_685_000_001;
const FOLLOWER: i64 = 9_685_000_002;
const PENDING: i64 = 9_685_000_003;
const ACCEPTED: i64 = 9_685_000_004;
const REJECTED: i64 = 9_685_000_005;
const REVOKED: i64 = 9_685_000_006;
const OSTATUS: i64 = 9_685_000_007;
const COLLECTION: i64 = 9_685_000_101;
const ITEM_BASE: i64 = 9_685_000_200;

const ACCOUNTS: [i64; 7] = [
    OWNER, FOLLOWER, PENDING, ACCEPTED, REJECTED, REVOKED, OSTATUS,
];

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM collection_items WHERE collection_id=$1")
        .bind(COLLECTION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM collections WHERE id=$1")
        .bind(COLLECTION)
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ACCOUNTS[..])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn account_and_pending_or_accepted_member_reach_are_composed() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    cleanup(&pool).await;

    for (id, name, protocol) in [
        (OWNER, "owner", 1),
        (FOLLOWER, "follower", 1),
        (PENDING, "pending", 1),
        (ACCEPTED, "accepted", 1),
        (REJECTED, "rejected", 1),
        (REVOKED, "revoked", 1),
        (OSTATUS, "ostatus", 0),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,domain,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(id)
        .bind(format!("collection-reach-{name}"))
        .bind(format!("{name}.collection-reach.example"))
        .bind(format!("https://{name}.collection-reach.example/inbox"))
        .bind(protocol)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(FOLLOWER)
    .bind(OWNER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO collections \
         (id,account_id,name,local,sensitive,discoverable,created_at,updated_at) \
         VALUES ($1,$2,'reach',TRUE,FALSE,TRUE,now(),now())",
    )
    .bind(COLLECTION)
    .bind(OWNER)
    .execute(&pool)
    .await
    .unwrap();
    for (offset, account_id, state) in [
        (1, Some(PENDING), 0),
        (2, Some(ACCEPTED), 1),
        (3, Some(REJECTED), 2),
        (4, Some(REVOKED), 3),
        (5, Some(OSTATUS), 0),
        (6, None, 0),
    ] {
        sqlx::query(
            "INSERT INTO collection_items \
             (id,collection_id,account_id,state,position,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(ITEM_BASE + offset)
        .bind(COLLECTION)
        .bind(account_id)
        .bind(state)
        .bind(offset as i32)
        .execute(&pool)
        .await
        .unwrap();
    }

    let inboxes = find_inboxes(&pool, COLLECTION).await.unwrap();
    for included in ["follower", "pending", "accepted"] {
        let url = format!("https://{included}.collection-reach.example/inbox");
        assert!(inboxes.contains(&url), "{inboxes:?}");
    }
    for excluded in ["rejected", "revoked", "ostatus"] {
        let url = format!("https://{excluded}.collection-reach.example/inbox");
        assert!(!inboxes.contains(&url), "{inboxes:?}");
    }

    cleanup(&pool).await;
}
