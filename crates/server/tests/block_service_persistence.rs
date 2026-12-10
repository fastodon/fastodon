use crate::support::jobs::stream_job_payloads;
use mastodon::app::serializers::ap_hydrate::PayloadContext;
use mastodon::app::services::block_service;
use mastodon::models::account;
use mastodon::models::block::Block;
use mastodon::models::collection_item::{CollectionItem, State};
use mastodon::models::follow::Follow;
use mastodon::models::follow_request::FollowRequest;
use mastodon::vendor::json_ld::context::NoRemoteContexts;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const BLOCKER: i64 = 9_771_001;
const TARGET: i64 = 9_771_002;
const COLLECTION: i64 = 9_771_100;
const ITEM: i64 = 9_771_200;
const COLLECTION2: i64 = 9_771_101;
const ITEM2: i64 = 9_771_201;
const TAG2_ID: i64 = 9_771_301;
const TAG_ID: i64 = 9_771_300;
/// A relay whose actor is the target.
const RELAY: i64 = 9_771_400;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    let (private_key, public_key) = mastodon::models::account::generate_keys().unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'block-blocker', now(), now())",
    )
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();
    // Mastodon 5 keeps a local account's keys in keypairs.
    mastodon::models::keypair::insert_local(
        &mut *pool.acquire().await.unwrap(),
        BLOCKER,
        &mastodon::models::keypair::generated_local_fragment(),
        &public_key,
        &private_key,
    )
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'block-target', 'remote.example', 1, 'https://remote.example/inbox', \
                 now(), now())",
    )
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO relays (id, uri, account_id, inbox_url, state, created_at, updated_at) \
         VALUES ($1, 'https://remote.example/actor', $2, 'https://remote.example/inbox', 2, \
                 now(), now())",
    )
    .bind(RELAY)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(BLOCKER)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO follow_requests (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(TARGET)
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO notification_permissions (account_id, from_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(BLOCKER)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(TAG_ID)
    .bind(format!("blocktag{TAG_ID}"))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO collections (id, account_id, tag_id, local, discoverable, name, sensitive, \
         created_at, updated_at) \
         VALUES ($1, $2, $3, true, false, 'coll', false, now(), now())",
    )
    .bind(COLLECTION)
    .bind(BLOCKER)
    .bind(TAG_ID)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO collection_items (id, collection_id, account_id, state, position, \
         created_at, updated_at) \
         VALUES ($1, $2, $3, 1, 0, now(), now())",
    )
    .bind(ITEM)
    .bind(COLLECTION)
    .bind(TARGET)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(TAG2_ID)
    .bind(format!("blocktag{TAG2_ID}"))
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO collections (id, account_id, tag_id, local, discoverable, name, sensitive, \
         created_at, updated_at) \
         VALUES ($1, $2, $3, false, false, 'coll2', false, now(), now())",
    )
    .bind(COLLECTION2)
    .bind(TARGET)
    .bind(TAG2_ID)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO collection_items (id, collection_id, account_id, state, position, \
         created_at, updated_at) \
         VALUES ($1, $2, $3, 1, 0, now(), now())",
    )
    .bind(ITEM2)
    .bind(COLLECTION2)
    .bind(BLOCKER)
    .execute(pool)
    .await
    .unwrap();
}
async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM collection_items WHERE collection_id = ANY($1)")
        .bind(vec![COLLECTION, COLLECTION2])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM collections WHERE id = ANY($1)")
        .bind(vec![COLLECTION, COLLECTION2])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = ANY($1)")
        .bind(vec![TAG_ID, TAG2_ID])
        .execute(pool)
        .await;
    for table in [
        "relay_preferences",
        "notification_permissions",
        "blocks",
        "follows",
        "follow_requests",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(vec![BLOCKER, TARGET])
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM relays WHERE id = $1")
        .bind(RELAY)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![BLOCKER, TARGET])
        .execute(pool)
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let ours = [BLOCKER, TARGET, COLLECTION, COLLECTION2].map(serde_json::Value::from);
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| ours.contains(&job["args"][0]) || ours.contains(&job["args"][1]))
        .collect()
}

#[tokio::test]
async fn blocking_tears_down_every_relationship_then_blocks_and_federates() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let blocker = account::find(&pool, BLOCKER).await.unwrap();
    let target = account::find(&pool, TARGET).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    let payload_context = PayloadContext {
        loader: &NoRemoteContexts,
        authorized_fetch_mode: false,
        created: "2026-08-04T00:00:00Z",
    };

    assert!(
        block_service::call(
            &pool,
            &mut redis,
            &blocker,
            &blocker,
            renderer,
            &payload_context,
            None,
        )
        .await
        .unwrap()
        .is_none(),
        "an account cannot block itself"
    );

    let before_block_worker = jobs(&mut redis, "default", "BlockWorker").await.len();
    let before_push = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
        .await
        .len();

    let block = block_service::call(
        &pool,
        &mut redis,
        &blocker,
        &target,
        renderer,
        &payload_context,
        None,
    )
    .await
    .unwrap()
    .expect("a block");

    assert!(
        Follow::find_by_pair(&pool, BLOCKER, TARGET)
            .await
            .unwrap()
            .is_none(),
        "the blocker's follow of the target is undone"
    );
    assert!(
        FollowRequest::find_by_pair(&pool, TARGET, BLOCKER)
            .await
            .unwrap()
            .is_none(),
        "the target's pending follow request is rejected"
    );
    assert!(
        CollectionItem::find(&pool, ITEM).await.is_err(),
        "the target is removed from the blocker's own collection with a Delete"
    );
    assert_eq!(
        CollectionItem::find(&pool, ITEM2)
            .await
            .unwrap()
            .state_enum(),
        Some(State::Revoked),
        "the blocker is revoked from the target's collection, not deleted"
    );

    let permissions: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_permissions \
         WHERE account_id = $1 AND from_account_id = $2",
    )
    .bind(BLOCKER)
    .bind(TARGET)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(permissions, 0);

    let relay_preference: Option<bool> = sqlx::query_scalar(
        "SELECT enabled FROM relay_preferences WHERE account_id = $1 AND relay_id = $2",
    )
    .bind(BLOCKER)
    .bind(RELAY)
    .fetch_optional(&pool)
    .await
    .unwrap();
    assert_eq!(
        relay_preference,
        Some(false),
        "blocking a relay's actor opts the blocker out of the relay"
    );

    assert!(Block::find_by_pair(&pool, BLOCKER, TARGET)
        .await
        .unwrap()
        .is_some());
    assert_eq!(block.account_id, BLOCKER);

    assert_eq!(
        jobs(&mut redis, "default", "BlockWorker").await.len(),
        before_block_worker + 1
    );

    let pushes = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker").await;
    assert!(
        pushes.len() > before_push,
        "a remote target is delivered a Block"
    );
    let delivered: serde_json::Value = serde_json::from_str(
        pushes.last().expect("a delivery")["args"][0]
            .as_str()
            .unwrap(),
    )
    .expect("a serialized activity");
    assert_eq!(delivered["type"], "Block");

    cleanup(&pool).await;
}
