use chrono::{TimeZone, Utc};
use mastodon::models::concerns::status::fetch_replies_concern::{self, Scope};
use mastodon::models::status::StatusRow;
use sqlx::PgPool;

const AUTHOR_ID: i64 = 9_673_022_001;
const FOLLOWER_ID: i64 = 9_673_022_002;
const ELIGIBLE_ID: i64 = 9_673_022_011;
const RECENT_ID: i64 = 9_673_022_012;
const FETCHED_ID: i64 = 9_673_022_013;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&[ELIGIBLE_ID, RECENT_ID, FETCHED_ID][..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id=$1 OR target_account_id=$2")
        .bind(FOLLOWER_ID)
        .bind(AUTHOR_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&[AUTHOR_ID, FOLLOWER_ID][..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn fetch_reply_predicate_scopes_and_unsubscribed_scope_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let now = Utc.with_ymd_and_hms(2026, 8, 2, 12, 0, 0).unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,uri,created_at,updated_at) VALUES ($1,'reply-author','remote.example','https://remote.example/users/reply-author',now(),now()),($2,'reply-follower',NULL,NULL,now(),now())",
    )
    .bind(AUTHOR_ID)
    .bind(FOLLOWER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,local,uri,visibility,created_at,updated_at,fetched_replies_at) VALUES ($1,$4,'eligible',FALSE,'https://remote.example/s/eligible',0,$5,$5,NULL),($2,$4,'recent',FALSE,'https://remote.example/s/recent',0,$6,$6,NULL),($3,$4,'fetched',FALSE,'https://remote.example/s/fetched',0,$5,$5,$7)",
    )
    .bind(ELIGIBLE_ID)
    .bind(RECENT_ID)
    .bind(FETCHED_ID)
    .bind(AUTHOR_ID)
    .bind((now - chrono::Duration::hours(1)).naive_utc())
    .bind((now - chrono::Duration::minutes(1)).naive_utc())
    .bind((now - chrono::Duration::minutes(1)).naive_utc())
    .execute(&pool)
    .await
    .unwrap();

    let eligible = StatusRow::find(&pool, ELIGIBLE_ID).await.unwrap();
    assert!(eligible.should_fetch_replies(&pool, now).await.unwrap());
    assert!(!StatusRow::find(&pool, RECENT_ID)
        .await
        .unwrap()
        .should_fetch_replies(&pool, now)
        .await
        .unwrap());
    assert!(!StatusRow::find(&pool, FETCHED_ID)
        .await
        .unwrap()
        .should_fetch_replies(&pool, now)
        .await
        .unwrap());
    let fetchable = fetch_replies_concern::ids(&pool, Scope::ShouldFetchReplies, now)
        .await
        .unwrap();
    assert!(fetchable.contains(&ELIGIBLE_ID));
    assert!(!fetchable.contains(&RECENT_ID));
    assert!(!fetchable.contains(&FETCHED_ID));
    assert!(fetch_replies_concern::ids(&pool, Scope::Unsubscribed, now)
        .await
        .unwrap()
        .contains(&ELIGIBLE_ID));

    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) VALUES ($1,$2,$3,$3)",
    )
    .bind(FOLLOWER_ID)
    .bind(AUTHOR_ID)
    .bind((now - chrono::Duration::hours(2)).naive_utc())
    .execute(&pool)
    .await
    .unwrap();
    assert!(!fetch_replies_concern::ids(&pool, Scope::Unsubscribed, now)
        .await
        .unwrap()
        .contains(&ELIGIBLE_ID));
    cleanup(&pool).await;
}
