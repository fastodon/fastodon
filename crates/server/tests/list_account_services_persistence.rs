use std::collections::{BTreeMap, HashSet};

use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::{add_accounts_to_list_service, remove_accounts_from_list_service};
use mastodon::models::list::List;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const OWNER: i64 = 9_679_400_001;
const FOLLOWED_ONE: i64 = 9_679_400_002;
const FOLLOWED_TWO: i64 = 9_679_400_003;
const REQUESTED: i64 = 9_679_400_004;
const INVALID: i64 = 9_679_400_005;
const LIST: i64 = 9_679_400_006;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM list_accounts WHERE list_id = $1")
        .bind(LIST)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id = $1")
        .bind(OWNER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follow_requests WHERE account_id = $1")
        .bind(OWNER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([OWNER, FOLLOWED_ONE, FOLLOWED_TWO, REQUESTED, INVALID])
        .execute(pool)
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.into_iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(&item).ok())
        .filter(|item| item["class"] == class && item["args"][1] == LIST)
        .collect()
}

#[tokio::test]
async fn add_and_remove_accounts_preserve_transactions_relationships_and_bulk_jobs() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    for (id, username) in [
        (OWNER, "list-service-owner"),
        (FOLLOWED_ONE, "list-service-followed-one"),
        (FOLLOWED_TWO, "list-service-followed-two"),
        (REQUESTED, "list-service-requested"),
        (INVALID, "list-service-invalid"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO lists \
         (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'service list', 0, FALSE, now(), now())",
    )
    .bind(LIST)
    .bind(OWNER)
    .execute(&pool)
    .await
    .unwrap();
    for target in [FOLLOWED_ONE, FOLLOWED_TWO] {
        sqlx::query(
            "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(OWNER)
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follow_requests (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(OWNER)
    .bind(REQUESTED)
    .execute(&pool)
    .await
    .unwrap();
    let list = List::find(&pool, LIST).await.unwrap().unwrap();

    let merge_before_jobs = jobs(&mut redis, "default", "MergeWorker").await;
    let merge_before_jids: HashSet<String> = merge_before_jobs
        .iter()
        .filter_map(|job| job["jid"].as_str().map(str::to_owned))
        .collect();
    assert!(
        add_accounts_to_list_service::call(&pool, &mut redis, &list, &[FOLLOWED_ONE, INVALID],)
            .await
            .is_err()
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM list_accounts WHERE list_id = $1")
        .bind(LIST)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert_eq!(
        jobs(&mut redis, "default", "MergeWorker").await.len(),
        merge_before_jobs.len()
    );

    let pushed = add_accounts_to_list_service::call(
        &pool,
        &mut redis,
        &list,
        &[FOLLOWED_ONE, FOLLOWED_TWO, REQUESTED, OWNER],
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(pushed.len(), 2);
    assert!(pushed.iter().all(Option::is_some));

    let relationships: Vec<(i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT account_id, follow_id, follow_request_id FROM list_accounts \
         WHERE list_id = $1 ORDER BY account_id",
    )
    .bind(LIST)
    .fetch_all(&pool)
    .await
    .unwrap();
    let relationships: BTreeMap<i64, (Option<i64>, Option<i64>)> = relationships
        .into_iter()
        .map(|(account_id, follow_id, request_id)| (account_id, (follow_id, request_id)))
        .collect();
    assert!(relationships[&FOLLOWED_ONE].0.is_some());
    assert!(relationships[&FOLLOWED_TWO].0.is_some());
    assert!(relationships[&REQUESTED].1.is_some());
    assert_eq!(relationships[&OWNER], (None, None));

    let merges = jobs(&mut redis, "default", "MergeWorker").await;
    assert_eq!(merges.len(), merge_before_jobs.len() + 2);
    let new_merges: Vec<&serde_json::Value> = merges
        .iter()
        .filter(|job| {
            job["jid"]
                .as_str()
                .is_none_or(|jid| !merge_before_jids.contains(jid))
        })
        .collect();
    let mut merged_ids: Vec<i64> = new_merges
        .iter()
        .filter_map(|job| job["args"][0].as_i64())
        .collect();
    merged_ids.sort_unstable();
    assert_eq!(merged_ids, vec![FOLLOWED_ONE, FOLLOWED_TWO]);
    assert!(new_merges.iter().all(|job| job["args"][2] == "list"));

    let unmerge_before_jobs = jobs(&mut redis, "pull", "UnmergeWorker").await;
    let unmerge_before_jids: HashSet<String> = unmerge_before_jobs
        .iter()
        .filter_map(|job| job["jid"].as_str().map(str::to_owned))
        .collect();
    let removed = remove_accounts_from_list_service::call(
        &pool,
        &mut redis,
        &list,
        &[FOLLOWED_ONE, FOLLOWED_TWO, REQUESTED, OWNER],
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(removed.len(), 4);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM list_accounts WHERE list_id = $1")
        .bind(LIST)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let unmerges = jobs(&mut redis, "pull", "UnmergeWorker").await;
    assert_eq!(unmerges.len(), unmerge_before_jobs.len() + 2);
    let new_unmerges: Vec<&serde_json::Value> = unmerges
        .iter()
        .filter(|job| {
            job["jid"]
                .as_str()
                .is_none_or(|jid| !unmerge_before_jids.contains(jid))
        })
        .collect();
    let mut unmerged_ids: Vec<i64> = new_unmerges
        .iter()
        .filter_map(|job| job["args"][0].as_i64())
        .collect();
    unmerged_ids.sort_unstable();
    assert_eq!(unmerged_ids, vec![FOLLOWED_ONE, FOLLOWED_TWO]);
    assert!(new_unmerges.iter().all(|job| job["args"][2] == "list"));

    cleanup(&pool).await;
}
