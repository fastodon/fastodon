use std::time::Duration;

use chrono::NaiveDateTime;
use mastodon::app::lib::account_reach_finder::find_inboxes_at;
use mastodon::support::snowflake::id_at_seconds;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

const SUBJECT: i64 = 9_684_000_001;
const FOLLOWER: i64 = 9_684_000_002;
const REPORTER: i64 = 9_684_000_003;
const MENTIONED: i64 = 9_684_000_004;
const FOLLOWED: i64 = 9_684_000_005;
const REQUESTED: i64 = 9_684_000_006;
const OLD: i64 = 9_684_000_007;
const OSTATUS: i64 = 9_684_000_008;
const REPORT: i64 = 9_684_000_101;

const ACCOUNTS: [i64; 8] = [
    SUBJECT, FOLLOWER, REPORTER, MENTIONED, FOLLOWED, REQUESTED, OLD, OSTATUS,
];

async fn cleanup(pool: &PgPool, statuses: &[i64]) {
    let _ = sqlx::query("DELETE FROM mentions WHERE status_id=ANY($1)")
        .bind(statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM reports WHERE id=$1")
        .bind(REPORT)
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ACCOUNTS[..])
            .execute(pool)
            .await;
    let _ = sqlx::query(
        "DELETE FROM follow_requests WHERE account_id=ANY($1) OR target_account_id=ANY($1)",
    )
    .bind(&ACCOUNTS[..])
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn every_reach_source_is_wired_to_activitypub_inboxes() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    let now = NaiveDateTime::parse_from_str("2026-07-29 12:00:00", "%F %T").unwrap();
    let suspension = NaiveDateTime::parse_from_str("2026-07-20 12:00:00", "%F %T").unwrap();
    let included = NaiveDateTime::parse_from_str("2026-07-19 12:00:00", "%F %T").unwrap();
    let excluded = NaiveDateTime::parse_from_str("2026-07-17 12:00:00", "%F %T").unwrap();
    let recent_status = id_at_seconds(included.and_utc().timestamp()) + 1;
    let old_status = id_at_seconds(excluded.and_utc().timestamp()) + 1;
    let statuses = [recent_status, old_status];
    cleanup(&pool, &statuses).await;

    for (id, name, protocol) in [
        (SUBJECT, "subject", 1),
        (FOLLOWER, "follower", 1),
        (REPORTER, "reporter", 1),
        (MENTIONED, "mentioned", 1),
        (FOLLOWED, "followed", 1),
        (REQUESTED, "requested", 1),
        (OLD, "old", 1),
        (OSTATUS, "ostatus", 0),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,domain,inbox_url,protocol,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(id)
        .bind(format!("reach-{name}"))
        .bind(format!("{name}.account-reach.example"))
        .bind(format!("https://{name}.account-reach.example/inbox"))
        .bind(protocol)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE accounts SET suspended_at=$2,suspension_origin=0 WHERE id=$1")
        .bind(SUBJECT)
        .bind(suspension)
        .execute(&pool)
        .await
        .unwrap();

    for (id, account, created_at) in [
        (recent_status, MENTIONED, included),
        (old_status, OLD, excluded),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,text,local,visibility,created_at,updated_at) \
             VALUES ($1,$2,'',TRUE,0,$3,$3)",
        )
        .bind(id)
        .bind(SUBJECT)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mentions (account_id,status_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$3)",
        )
        .bind(account)
        .bind(id)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }

    for (account, target, created_at) in [
        (FOLLOWER, SUBJECT, excluded),
        (OSTATUS, SUBJECT, included),
        (SUBJECT, FOLLOWED, included),
        (SUBJECT, OLD, excluded),
    ] {
        sqlx::query(
            "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$3)",
        )
        .bind(account)
        .bind(target)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follow_requests \
         (account_id,target_account_id,created_at,updated_at) VALUES ($1,$2,$3,$3)",
    )
    .bind(SUBJECT)
    .bind(REQUESTED)
    .bind(included)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO reports \
         (id,account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now(),now())",
    )
    .bind(REPORT)
    .bind(REPORTER)
    .bind(SUBJECT)
    .execute(&pool)
    .await
    .unwrap();

    let inboxes = find_inboxes_at(&pool, SUBJECT, now).await.unwrap();
    for expected in ["follower", "reporter", "mentioned", "followed", "requested"] {
        let url = format!("https://{expected}.account-reach.example/inbox");
        assert!(inboxes.contains(&url), "{inboxes:?}");
    }
    for excluded in ["old", "ostatus"] {
        let url = format!("https://{excluded}.account-reach.example/inbox");
        assert!(!inboxes.contains(&url), "{inboxes:?}");
    }

    cleanup(&pool, &statuses).await;
}
