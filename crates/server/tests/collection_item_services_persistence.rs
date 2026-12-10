use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::{delete_collection_item_service, revoke_collection_item_service};
use mastodon::models::collection_item::{CollectionItem, State};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const OWNER: i64 = 9_761_001;
const MEMBER: i64 = 9_761_002;
const MEMBER2: i64 = 9_761_003;
const LOCAL_COLLECTION: i64 = 9_761_100;
const REMOTE_COLLECTION: i64 = 9_761_101;
const LOCAL_ITEM: i64 = 9_761_200;
const REMOTE_ITEM: i64 = 9_761_201;
const REVOKED_ITEM: i64 = 9_761_202;
const TAG_ID: i64 = 9_761_300;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts (id, username, domain, protocol, inbox_url, created_at, updated_at) \
         VALUES ($1, 'coll-owner', 'remote.example', 1, 'https://remote.example/inbox', \
                 now(), now())",
    )
    .bind(OWNER)
    .execute(pool)
    .await
    .unwrap();

    for (id, slug) in [(MEMBER, "coll-member"), (MEMBER2, "coll-member2")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(slug)
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(TAG_ID)
    .bind(format!("colltag{TAG_ID}"))
    .execute(pool)
    .await
    .unwrap();

    for (id, local) in [(LOCAL_COLLECTION, true), (REMOTE_COLLECTION, false)] {
        sqlx::query(
            "INSERT INTO collections (id, account_id, tag_id, local, discoverable, name, sensitive, \
             created_at, updated_at) \
             VALUES ($1, $2, $3, $4, false, 'coll', false, now(), now())",
        )
        .bind(id)
        .bind(OWNER)
        .bind(TAG_ID)
        .bind(local)
        .execute(pool)
        .await
        .unwrap();
    }

    for (id, collection, member) in [
        (LOCAL_ITEM, LOCAL_COLLECTION, MEMBER),
        (REVOKED_ITEM, LOCAL_COLLECTION, MEMBER2),
        (REMOTE_ITEM, REMOTE_COLLECTION, MEMBER),
    ] {
        sqlx::query(
            "INSERT INTO collection_items (id, collection_id, account_id, state, position, \
             created_at, updated_at) \
             VALUES ($1, $2, $3, 1, 0, now(), now())",
        )
        .bind(id)
        .bind(collection)
        .bind(member)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM collection_items WHERE collection_id = ANY($1)")
        .bind(vec![LOCAL_COLLECTION, REMOTE_COLLECTION])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM collections WHERE id = ANY($1)")
        .bind(vec![LOCAL_COLLECTION, REMOTE_COLLECTION])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(TAG_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![OWNER, MEMBER, MEMBER2])
        .execute(pool)
        .await;
}

async fn jobs(redis: &mut ConnectionManager, queue: &str, class: &str) -> Vec<serde_json::Value> {
    let ours = [LOCAL_COLLECTION, REMOTE_COLLECTION, MEMBER, MEMBER2].map(serde_json::Value::from);
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| ours.contains(&job["args"][1]))
        .collect()
}

#[tokio::test]
async fn deleting_and_revoking_route_by_collection_locality() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let (loaded_item, loaded_collection) =
        mastodon::app::controllers::collection_items_controller::load_item(
            &pool, OWNER, LOCAL_ITEM,
        )
        .await
        .unwrap();
    assert_eq!(loaded_item.id, LOCAL_ITEM);
    assert_eq!(loaded_collection.id, LOCAL_COLLECTION);
    assert!(
        mastodon::app::controllers::collection_items_controller::load_item(
            &pool, MEMBER, LOCAL_ITEM,
        )
        .await
        .is_err()
    );

    let before_dist = jobs(
        &mut redis,
        "push",
        "ActivityPub::CollectionRawDistributionWorker",
    )
    .await
    .len();
    let before_push = jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
        .await
        .len();

    let mut local = CollectionItem::find(&pool, LOCAL_ITEM).await.unwrap();
    delete_collection_item_service::call(&pool, &mut redis, &mut local, false, |_| "{}".to_owned())
        .await
        .unwrap();
    assert!(
        CollectionItem::find(&pool, LOCAL_ITEM).await.is_err(),
        "a local item is destroyed outright when not revoking"
    );
    assert_eq!(
        jobs(
            &mut redis,
            "push",
            "ActivityPub::CollectionRawDistributionWorker"
        )
        .await
        .len(),
        before_dist + 1,
        "a local collection distributes the removal"
    );

    let mut revoked = CollectionItem::find(&pool, REVOKED_ITEM).await.unwrap();
    delete_collection_item_service::call(&pool, &mut redis, &mut revoked, true, |_| {
        "{}".to_owned()
    })
    .await
    .unwrap();
    assert_eq!(
        CollectionItem::find(&pool, REVOKED_ITEM)
            .await
            .unwrap()
            .state_enum(),
        Some(State::Revoked),
        "revoking keeps the row and only moves its state"
    );
    assert_eq!(
        jobs(
            &mut redis,
            "push",
            "ActivityPub::CollectionRawDistributionWorker"
        )
        .await
        .len(),
        before_dist + 2,
        "a local collection distributes the removal whether or not it revokes"
    );

    let mut remote = CollectionItem::find(&pool, REMOTE_ITEM).await.unwrap();
    delete_collection_item_service::call(&pool, &mut redis, &mut remote, false, |_| {
        "{}".to_owned()
    })
    .await
    .unwrap();
    assert!(CollectionItem::find(&pool, REMOTE_ITEM).await.is_err());
    assert_eq!(
        jobs(
            &mut redis,
            "push",
            "ActivityPub::CollectionRawDistributionWorker"
        )
        .await
        .len(),
        before_dist + 2,
        "a remote collection distributes nothing",
    );

    cleanup(&pool).await;
    seed(&pool).await;

    let mut on_remote = CollectionItem::find(&pool, REMOTE_ITEM).await.unwrap();
    revoke_collection_item_service::call(&pool, &mut redis, &mut on_remote, |_| {
        r#"{"type":"Delete"}"#.to_owned()
    })
    .await
    .unwrap();
    assert_eq!(on_remote.state_enum(), Some(State::Revoked));
    assert_eq!(
        jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
            .await
            .len(),
        before_push + 1,
        "a remote collection gets the stamp deletion delivered to its owner"
    );
    assert_eq!(
        jobs(
            &mut redis,
            "push",
            "ActivityPub::CollectionRawDistributionWorker"
        )
        .await
        .len(),
        before_dist + 3,
        "the stamp deletion is distributed for a remote collection"
    );

    let mut on_local = CollectionItem::find(&pool, LOCAL_ITEM).await.unwrap();
    revoke_collection_item_service::call(&pool, &mut redis, &mut on_local, |_| {
        r#"{"type":"Delete"}"#.to_owned()
    })
    .await
    .unwrap();
    assert_eq!(on_local.state_enum(), Some(State::Revoked));
    assert_eq!(
        jobs(&mut redis, "push", "ActivityPub::DeliveryWorker")
            .await
            .len(),
        before_push + 1,
        "a local collection delivers nothing to its owner"
    );
    assert_eq!(
        jobs(
            &mut redis,
            "push",
            "ActivityPub::CollectionRawDistributionWorker"
        )
        .await
        .len(),
        before_dist + 4,
        "the stamp deletion is distributed for a local collection"
    );

    cleanup(&pool).await;
}
