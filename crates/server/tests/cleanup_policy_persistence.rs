use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::account_statuses_cleanup_service;
use mastodon::models::account_statuses_cleanup_policy::{
    Action, CleanupPolicy, CleanupPolicyChanges, CleanupPolicyRow, LAST_INSPECTED_TTL_SECS,
};
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_676_000_001;
const OTHER_ID: i64 = 9_676_000_002;
const PLAIN: i64 = 9_676_000_101;
const DIRECT: i64 = 9_676_000_102;
const PINNED: i64 = 9_676_000_103;
const FAVOURITED: i64 = 9_676_000_104;
const BOOKMARKED: i64 = 9_676_000_105;
const POPULAR: i64 = 9_676_000_106;
const REBLOG: i64 = 9_676_000_107;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    for table in [
        "account_statuses_cleanup_policies",
        "status_pins",
        "bookmarks",
        "favourites",
        "status_stats",
    ] {
        let predicate = if table == "status_stats" {
            "status_id = ANY($1)"
        } else {
            "account_id = ANY($1)"
        };
        if table == "status_stats" {
            let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE {predicate}"
            )))
            .bind([
                PLAIN, DIRECT, PINNED, FAVOURITED, BOOKMARKED, POPULAR, REBLOG,
            ])
            .execute(pool)
            .await;
        } else {
            let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE {predicate}"
            )))
            .bind([ACCOUNT_ID, OTHER_ID])
            .execute(pool)
            .await;
        }
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind([
            PLAIN, DIRECT, PINNED, FAVOURITED, BOOKMARKED, POPULAR, REBLOG,
        ])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([ACCOUNT_ID, OTHER_ID])
        .execute(pool)
        .await;
    let _: Result<usize, _> = redis.del(format!("account_cleanup:{ACCOUNT_ID}")).await;
}

#[tokio::test]
async fn stateful_cleanup_policy_is_fully_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;

    for (id, username, domain) in [
        (ACCOUNT_ID, "cleanup-local", None),
        (OTHER_ID, "cleanup-remote", Some("remote.example")),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, created_at, updated_at) \
             VALUES ($1, $2, $3, now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }

    let mut decision = CleanupPolicy {
        account_id: ACCOUNT_ID,
        min_favs: Some(2),
        ..CleanupPolicy::default()
    };
    let policy = CleanupPolicyRow::create(&pool, &mut redis, decision.clone())
        .await
        .unwrap();
    assert_eq!(
        CleanupPolicyRow::for_account(&pool, ACCOUNT_ID)
            .await
            .unwrap()[0]
            .id,
        policy.id
    );

    for (id, visibility) in [
        (PLAIN, 0),
        (DIRECT, 3),
        (PINNED, 0),
        (FAVOURITED, 0),
        (BOOKMARKED, 0),
        (POPULAR, 0),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, '', $3, now(), now())",
        )
        .bind(id)
        .bind(ACCOUNT_ID)
        .bind(visibility)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO status_pins (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind(PINNED)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO favourites (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind(FAVOURITED)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bookmarks (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind(BOOKMARKED)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO status_stats \
            (status_id, favourites_count, reblogs_count, replies_count, quotes_count, \
             created_at, updated_at) \
         VALUES ($1, 2, 0, 0, 0, now(), now())",
    )
    .bind(POPULAR)
    .execute(&pool)
    .await
    .unwrap();

    let now = chrono::Utc::now().timestamp();
    let ids = policy
        .status_ids_to_delete(&pool, now, 50, None, None)
        .await
        .unwrap();
    assert_eq!(ids, [PLAIN]);

    let cutoff = policy
        .compute_cutoff_id(&pool, &mut redis, now)
        .await
        .unwrap();
    assert_eq!(cutoff, Some(POPULAR));

    policy
        .record_last_inspected(&mut redis, POPULAR)
        .await
        .unwrap();
    assert_eq!(
        policy.last_inspected(&mut redis).await.unwrap(),
        Some(POPULAR)
    );
    let ttl: i64 = redis.ttl(policy.redis_key()).await.unwrap();
    assert!((1..=LAST_INSPECTED_TTL_SECS).contains(&ttl));

    policy
        .invalidate_last_inspected_runtime(&mut redis, FAVOURITED, ACCOUNT_ID, Action::Unfav)
        .await
        .unwrap();
    assert_eq!(
        policy.last_inspected(&mut redis).await.unwrap(),
        Some(FAVOURITED)
    );

    policy
        .record_last_inspected(&mut redis, POPULAR)
        .await
        .unwrap();
    let widened = policy
        .update(
            &pool,
            &mut redis,
            CleanupPolicyChanges {
                keep_direct: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(widened.last_inspected(&mut redis).await.unwrap(), None);

    sqlx::query(
        "INSERT INTO statuses \
         (id, account_id, text, visibility, reblog_of_id, created_at, updated_at) \
         VALUES ($1, $2, '', 0, $3, now(), now())",
    )
    .bind(REBLOG)
    .bind(OTHER_ID)
    .bind(PLAIN)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE statuses SET deleted_at = now() - interval '1 day' WHERE id = $1")
        .bind(DIRECT)
        .execute(&pool)
        .await
        .unwrap();
    let queue = "default";
    let before: Vec<String> = stream_job_payloads(&mut redis, queue).await;
    let service_now = chrono::Utc::now();
    assert_eq!(
        account_statuses_cleanup_service::call(&pool, &mut redis, &widened, 50, service_now,)
            .await
            .unwrap(),
        1
    );
    let discarded: Vec<(i64, chrono::NaiveDateTime)> =
        sqlx::query_as("SELECT id, deleted_at FROM statuses WHERE id = ANY($1) ORDER BY id")
            .bind([PLAIN, REBLOG])
            .fetch_all(&pool)
            .await
            .unwrap();
    // `discard_with_reblogs` stamps both with one `Time.current`.
    assert_eq!(
        discarded.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![PLAIN, REBLOG]
    );
    assert_eq!(discarded[0].1, discarded[1].1);
    assert!(discarded[0].1 >= service_now.naive_utc());
    assert_eq!(
        widened.last_inspected(&mut redis).await.unwrap(),
        Some(PLAIN)
    );
    let after: Vec<String> = stream_job_payloads(&mut redis, queue).await;
    let new_jobs = after
        .iter()
        .filter(|raw| !before.contains(raw))
        .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .collect::<Vec<_>>();
    assert_eq!(new_jobs.len(), 2);
    assert_eq!(
        new_jobs
            .iter()
            .filter(|job| {
                job["class"] == "RemovalWorker"
                    && job["args"] == serde_json::json!([PLAIN, {"redraft": false}])
            })
            .count(),
        1
    );
    assert_eq!(
        new_jobs
            .iter()
            .filter(|job| {
                job["class"] == "TriggerWebhookWorker"
                    && job["args"] == serde_json::json!(["status.updated", "Status", PLAIN])
            })
            .count(),
        1
    );
    for raw in after.iter().filter(|raw| !before.contains(raw)) {
        let _: i64 = redis.lrem(queue, 1, raw).await.unwrap_or_default();
    }

    decision.account_id = OTHER_ID;
    assert!(CleanupPolicyRow::create(&pool, &mut redis, decision)
        .await
        .is_err());

    cleanup(&pool, &mut redis).await;
}
