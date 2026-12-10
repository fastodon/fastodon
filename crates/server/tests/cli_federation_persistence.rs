use chrono::Utc;
use mastodon::app::jobs;
use mastodon::support::mastodon::cli::federation::{self, QueueState, Status};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

const LOCAL_ACTIVE: i64 = 9_846_300_001;
const LOCAL_PENDING: i64 = 9_846_300_002;
const LOCAL_SUSPENDED: i64 = 9_846_300_003;
const REMOTE_ACTIVE: i64 = 9_846_300_004;
const ACCOUNTS: [i64; 4] = [LOCAL_ACTIVE, LOCAL_PENDING, LOCAL_SUSPENDED, REMOTE_ACTIVE];
const LEGACY_QUEUES: &str = "cli-federation:queues";
const LEGACY_RETRY: &str = "cli-federation:retry";
const LEGACY_QUEUE: &str = "cli-federation-legacy";
const NATIVE_QUEUE: &str = "cli-federation-native";

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
    let _: Result<(), _> = redis
        .del((
            LEGACY_QUEUES,
            LEGACY_RETRY,
            format!("queue:{LEGACY_QUEUE}"),
            jobs::queue_key(NATIVE_QUEUE),
            jobs::SCHEDULE_KEY,
        ))
        .await;
}

#[tokio::test]
async fn federation_cli_matches_ruby_status_signing_and_mixed_queue_state() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    let baseline = federation::pending_accounts(&pool).await.unwrap();
    for (id, username, domain, suspended) in [
        (LOCAL_ACTIVE, "cli-fed-active", None, false),
        (LOCAL_PENDING, "cli-fed-pending", None, true),
        (LOCAL_SUSPENDED, "cli-fed-suspended", None, true),
        (
            REMOTE_ACTIVE,
            "cli-fed-remote",
            Some("remote.cli-federation.example"),
            false,
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,suspended_at,created_at,updated_at) \
             VALUES ($1,$2,$3,CASE WHEN $4 THEN now() ELSE NULL END,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(suspended)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO account_deletion_requests (account_id,created_at,updated_at) \
         VALUES ($1,now(),now())",
    )
    .bind(LOCAL_PENDING)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        federation::pending_accounts(&pool).await.unwrap(),
        baseline + 2
    );

    redis
        .sadd::<_, _, ()>(LEGACY_QUEUES, LEGACY_QUEUE)
        .await
        .unwrap();
    redis
        .lpush::<_, _, ()>(format!("queue:{LEGACY_QUEUE}"), "job")
        .await
        .unwrap();
    redis
        .sadd::<_, _, ()>(LEGACY_QUEUES, NATIVE_QUEUE)
        .await
        .unwrap();
    redis
        .lpush::<_, _, ()>(
            jobs::queue_key(NATIVE_QUEUE),
            serde_json::json!({
                "class": "Delivery",
                "args": [],
                "jid": "native-job",
                "queue": NATIVE_QUEUE
            })
            .to_string(),
        )
        .await
        .unwrap();
    let state = federation::queue_state(&mut redis, LEGACY_QUEUES, LEGACY_RETRY)
        .await
        .unwrap();
    assert_eq!(state.enqueued, 2);
    assert_eq!(federation::classify(0, state), Status::Enqueued);
    assert_eq!(federation::classify(4, state), Status::PendingAccounts(4));

    redis
        .del::<_, ()>((
            format!("queue:{LEGACY_QUEUE}"),
            jobs::queue_key(NATIVE_QUEUE),
        ))
        .await
        .unwrap();
    redis
        .zadd::<_, _, _, ()>(
            LEGACY_RETRY,
            serde_json::json!({
                "class": "Delivery",
                "args": [],
                "jid": "retry-job",
                "queue": NATIVE_QUEUE,
                "retry_count": 1
            })
            .to_string(),
            Utc::now().timestamp_millis(),
        )
        .await
        .unwrap();
    let state = federation::queue_state(&mut redis, LEGACY_QUEUES, LEGACY_RETRY)
        .await
        .unwrap();
    assert_eq!(
        state,
        QueueState {
            enqueued: 0,
            retrying: true
        }
    );
    assert_eq!(federation::classify(0, state), Status::Retrying);
    redis.del::<_, ()>(LEGACY_RETRY).await.unwrap();
    assert_eq!(
        federation::classify(
            0,
            federation::queue_state(&mut redis, LEGACY_QUEUES, LEGACY_RETRY)
                .await
                .unwrap()
        ),
        Status::Complete
    );

    let secret = "0123456789abcdef".repeat(8);
    let token = federation::self_destruct_value("social.example", &secret);
    assert!(federation::enabled(Some(&token), "social.example", &secret).unwrap());
    assert!(!federation::enabled(Some(&token), "other.example", &secret).unwrap());

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/cli_federation.json")).unwrap();
    assert_eq!(
        federation::status_output(Status::PendingAccounts(3)),
        fixture["enabled_pending"]
    );
    assert_eq!(
        federation::status_output(Status::Enqueued),
        fixture["enabled_enqueued"]
    );
    assert_eq!(
        federation::status_output(Status::Retrying),
        fixture["enabled_retry"]
    );
    assert_eq!(
        federation::status_output(Status::Complete),
        fixture["enabled_complete"]
    );
    assert_eq!(
        federation::Error::DomainMismatch.to_string(),
        fixture["mismatch"]["error"]
    );
    assert_eq!(
        federation::Error::Cancelled.to_string(),
        fixture["cancelled"]["error"]
    );
    assert_eq!(federation::WARNING, fixture["cancelled"]["output"]);
    assert_eq!(
        format!(
            "{}{}",
            federation::WARNING,
            federation::instructions("signed-value")
        ),
        fixture["initiated"]["output"]
    );
    cleanup(&pool, &mut redis).await;
}
