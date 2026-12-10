use std::time::Duration;

use mastodon::app::chewy::Index;
use mastodon::app::workers::scheduler::indexing_scheduler;
use mastodon::config::chewy::Elasticsearch;
use mastodon::support::chewy::strategy::mastodon as mastodon_strategy;
use redis::AsyncCommands;
use sqlx::postgres::PgPoolOptions;

async fn redis() -> Option<redis::aio::ConnectionManager> {
    let url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(url).ok()?;
    match tokio::time::timeout(
        Duration::from_secs(2),
        redis::aio::ConnectionManager::new(client),
    )
    .await
    {
        Ok(Ok(redis)) => Some(redis),
        _ => None,
    }
}

#[tokio::test]
async fn mastodon_strategy_queues_compact_ids_only_when_enabled() {
    let Some(mut redis) = redis().await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    let key = Index::Accounts.queue_key();
    let _: usize = redis.del(&key).await.unwrap();

    assert_eq!(
        mastodon_strategy::update(&mut redis, false, Index::Accounts, &[1, 2])
            .await
            .unwrap(),
        0
    );
    assert!(!redis.exists::<_, bool>(&key).await.unwrap());
    assert_eq!(
        mastodon_strategy::update(&mut redis, true, Index::Accounts, &[1, 2, 2])
            .await
            .unwrap(),
        2
    );
    let mut ids: Vec<i64> = redis.smembers(&key).await.unwrap();
    ids.sort_unstable();
    assert_eq!(ids, [1, 2]);
    assert_eq!(
        mastodon_strategy::update(&mut redis, true, Index::Accounts, &[])
            .await
            .unwrap(),
        0
    );
    let _: usize = redis.del(&key).await.unwrap();
}

#[tokio::test]
async fn indexing_scheduler_retains_failed_members_and_removes_successful_members() {
    let Some(mut redis) = redis().await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    let keys = Index::SCHEDULED
        .iter()
        .map(|index| index.queue_key())
        .collect::<Vec<_>>();
    let _: usize = redis.del(&keys).await.unwrap();
    let account_id = 9_699_599_991_i64;
    let account_key = Index::Accounts.queue_key();
    let _: usize = redis.sadd(&account_key, account_id).await.unwrap();

    let (port, _) = crate::support::elasticsearch::request_server(vec![
        br#"{"errors":true,"items":[{"delete":{"status":400}}]}"#,
    ]);
    let failed = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        ..Elasticsearch::default()
    };
    assert!(indexing_scheduler::perform(&pool, &mut redis, &failed)
        .await
        .is_err());
    assert!(redis
        .sismember::<_, _, bool>(&account_key, account_id)
        .await
        .unwrap());

    let (port, _) =
        crate::support::elasticsearch::request_server(vec![br#"{"errors":false,"items":[]}"#]);
    let successful = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        ..Elasticsearch::default()
    };
    indexing_scheduler::perform(&pool, &mut redis, &successful)
        .await
        .unwrap();
    assert!(!redis
        .sismember::<_, _, bool>(&account_key, account_id)
        .await
        .unwrap());
    let _: usize = redis.del(&keys).await.unwrap();
}
