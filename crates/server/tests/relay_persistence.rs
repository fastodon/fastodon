use crate::support::jobs::stream_job_payloads;
use mastodon::config::Routes;
use mastodon::models::relay::{Direction, NewRelay, Relay, State};
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

const INBOX: &str = "https://relay.persistence.example/inbox";
const URI: &str = "https://relay.persistence.example/actor";
const HOST: &str = "relay.persistence.example";

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    let _ = sqlx::query("DELETE FROM relays WHERE uri=$1")
        .bind(URI)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE uri=$1")
        .bind(URI)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM unavailable_domains WHERE domain=$1")
        .bind(HOST)
        .execute(pool)
        .await;
    let _: Result<usize, _> = redis.del(format!("exhausted_deliveries:{HOST}")).await;
}

async fn delivery_payloads(redis: &mut redis::aio::ConnectionManager) -> Vec<Value> {
    let jobs: Vec<String> = stream_job_payloads(redis, "push").await;
    jobs.into_iter()
        .filter_map(|job| serde_json::from_str::<Value>(&job).ok())
        .filter(|job| job["class"] == "ActivityPub::DeliveryWorker" && job["args"][2] == INBOX)
        .filter_map(|job| {
            job["args"][0]
                .as_str()
                .and_then(|payload| serde_json::from_str(payload).ok())
        })
        .collect()
}

#[tokio::test]
async fn relay_validation_state_payload_delivery_reset_and_destroy_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;

    // Mastodon 5 relays are subscribed to through the relay's actor account.
    let account_id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (username,domain,uri,inbox_url,actor_type,display_name,created_at,updated_at) \
         VALUES ('relay',$1,$2,$3,'Application','Relay',now(),now()) RETURNING id",
    )
    .bind(HOST)
    .bind(URI)
    .bind(INBOX)
    .fetch_one(&pool)
    .await
    .unwrap();
    let new_relay = |uri: &'static str, inbox_url: &'static str| NewRelay {
        account_id,
        uri,
        inbox_url,
        direction: Direction::Broadcast,
        requires_opt_in: true,
    };

    assert_eq!(
        Relay::create(&pool, &new_relay(" ", INBOX))
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Uri can't be blank"
    );
    assert_eq!(
        Relay::create(&pool, &new_relay(URI, ""))
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Inbox URL can't be blank"
    );
    let relay = Relay::create(&pool, &new_relay(URI, INBOX)).await.unwrap();
    assert_eq!(relay.state(), Some(State::Idle));
    assert_eq!(relay.direction(), Some(Direction::Broadcast));
    assert!(relay.requires_opt_in);
    assert_eq!(relay.account_id, account_id);
    assert_eq!(relay.to_log_human_identifier(), URI);
    assert_eq!(relay.display_name(&pool).await.unwrap(), "Relay");
    assert_eq!(
        Relay::create(&pool, &new_relay(URI, INBOX))
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Uri has already been taken"
    );
    assert_eq!(
        mastodon::models::relay::normalize_acct("  @relay@relay.example "),
        "relay@relay.example"
    );

    let _: usize = redis
        .sadd(format!("exhausted_deliveries:{HOST}"), "20260801")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO unavailable_domains (domain,created_at,updated_at) VALUES ($1,now(),now())",
    )
    .bind(HOST)
    .execute(&pool)
    .await
    .unwrap();
    let routes = Routes::new("relay-local.example", true);
    let pending = relay.enable(&pool, &mut redis, &routes).await.unwrap();
    assert_eq!(pending.state(), Some(State::Pending));
    assert!(pending.follow_activity_id.is_some());
    let failures: usize = redis
        .scard(format!("exhausted_deliveries:{HOST}"))
        .await
        .unwrap();
    assert_eq!(failures, 0);
    let unavailable: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM unavailable_domains WHERE domain=$1)")
            .bind(HOST)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!unavailable);
    let payloads = delivery_payloads(&mut redis).await;
    assert!(payloads.iter().any(|payload| {
        payload["type"] == "Follow"
            && payload["actor"] == routes.instance_actor_url()
            && payload["object"] == "https://www.w3.org/ns/activitystreams#Public"
    }));

    let accepted = pending.update_state(&pool, State::Accepted).await.unwrap();
    assert!(accepted.is_enabled());
    assert!(Relay::opt_in_enabled(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == accepted.id));
    assert!(Relay::accepted(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == accepted.id));
    let idle = accepted.disable(&pool, &mut redis, &routes).await.unwrap();
    assert_eq!(idle.state(), Some(State::Idle));
    assert!(idle.follow_activity_id.is_none());
    assert!(delivery_payloads(&mut redis)
        .await
        .iter()
        .any(|payload| payload["type"] == "Undo"));

    let pending = idle.enable(&pool, &mut redis, &routes).await.unwrap();
    let accepted = pending.update_state(&pool, State::Accepted).await.unwrap();
    accepted.destroy(&pool, &mut redis, &routes).await.unwrap();
    assert!(matches!(
        Relay::find(&pool, accepted.id).await,
        Err(mastodon::error::AppError::NotFound)
    ));
    cleanup(&pool, &mut redis).await;
}
