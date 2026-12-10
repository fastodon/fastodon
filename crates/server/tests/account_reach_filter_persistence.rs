use mastodon::models::account_reach_filter::{self, AccountReachFilter};

const ACCOUNT: i64 = 9_685_000_001;

async fn cleanup(pool: &sqlx::PgPool) {
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

/// `accounts#show` records the fetching server, `UpdateAccountReachWorker` adds it, deliveries of
/// a deletion keep only the inboxes it may know, and without `actors_require_signature?` the
/// filter is dropped.
#[tokio::test]
async fn fetching_servers_are_recorded_and_deletions_only_reach_them() {
    let Some((pool, mut redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
    else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'reach_subject', now(), now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    let mut connection = pool.acquire().await.unwrap();
    account_reach_filter::create_for(&mut connection, ACCOUNT)
        .await
        .unwrap();
    drop(connection);

    let created = AccountReachFilter::for_account(&pool, ACCOUNT)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(created.salt.len(), 4);
    assert!(!created.saturated && created.bloom_filters.is_empty());

    // Nothing has been recorded yet: no server knows the account.
    let mut filter = created.clone();
    let inboxes = vec!["https://remote.example/inbox".to_owned()];
    assert!(filter
        .filter_inboxes(&pool, &mut redis, inboxes.clone())
        .await
        .unwrap()
        .is_empty());

    for inbox in [Some("https://REMOTE.example/inbox"), None, Some("  ")] {
        account_reach_filter::record_reach_for(&pool, &mut redis, true, ACCOUNT, inbox)
            .await
            .unwrap();
    }
    let queued: Vec<String> = redis::cmd("SMEMBERS")
        .arg(format!("account_reach:{}:to_add", created.id))
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(queued, ["remote.example"]);

    account_reach_filter::update_account_reach(&pool, &mut redis, created.id)
        .await
        .unwrap();
    let mut filter = AccountReachFilter::for_account(&pool, ACCOUNT)
        .await
        .unwrap()
        .unwrap();
    assert!(filter.include("remote.example"));
    assert_eq!(
        filter
            .filter_inboxes(
                &pool,
                &mut redis,
                vec![
                    "https://remote.example/inbox".to_owned(),
                    "https://other.example/inbox".to_owned(),
                    "https://exa mple.com/inbox".to_owned(),
                ],
            )
            .await
            .unwrap(),
        ["https://remote.example/inbox", "https://exa mple.com/inbox"]
    );

    account_reach_filter::record_reach_for(&pool, &mut redis, false, ACCOUNT, None)
        .await
        .unwrap();
    assert!(AccountReachFilter::for_account(&pool, ACCOUNT)
        .await
        .unwrap()
        .is_none());
    cleanup(&pool).await;
}
