use crate::support::jobs::stream_job_payloads;
use mastodon::app::services::{
    create_collection_service, delete_collection_service, update_collection_service,
};
use mastodon::error::AppError;
use mastodon::models::account;
use mastodon::models::collection::Collection;
use mastodon::models::collection_item::{CollectionItem, State};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const OWNER: i64 = 9_769_001;
const LOCAL_MEMBER: i64 = 9_769_002;
const REMOTE_MEMBER: i64 = 9_769_003;
const COLLECTION: i64 = 9_769_100;
const LOCAL_ITEM: i64 = 9_769_200;
const REMOTE_ITEM: i64 = 9_769_201;
const USER: i64 = 9_769_300;
const ROLE: i64 = 9_769_301;
static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn tag_name() -> String {
    format!("collectionservice{OWNER}")
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM collection_items WHERE collection_id IN \
         (SELECT id FROM collections WHERE account_id = $1)",
    )
    .bind(OWNER)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM collections WHERE account_id = $1")
        .bind(OWNER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![OWNER, LOCAL_MEMBER, REMOTE_MEMBER])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id = $1")
        .bind(ROLE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name = $1")
        .bind(tag_name())
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO accounts \
         (id, username, inbox_url, uri, discoverable, created_at, updated_at) \
         VALUES ($1, 'collection-owner', 'https://local.example/inbox', \
                 'https://local.example/users/collection-owner', true, now(), now()), \
                ($2, 'collection-local', '', \
                 'https://local.example/users/collection-local', true, now(), now())",
    )
    .bind(OWNER)
    .bind(LOCAL_MEMBER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO user_roles \
         (id, collection_limit, created_at, updated_at) VALUES ($1, 10, now(), now())",
    )
    .bind(ROLE)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id, account_id, email, role_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, now(), now())",
    )
    .bind(USER)
    .bind(OWNER)
    .bind(format!("collection-{USER}@example.com"))
    .bind(ROLE)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts \
         (id, username, domain, protocol, inbox_url, feature_approval_policy, created_at, updated_at) \
         VALUES ($1, 'collection-remote', 'remote.example', 1, \
                 'https://remote.example/inbox', 131072, now(), now())",
    )
    .bind(REMOTE_MEMBER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO collections \
         (id, account_id, local, discoverable, name, sensitive, created_at, updated_at) \
         VALUES ($1, $2, true, true, 'Original', false, now(), now())",
    )
    .bind(COLLECTION)
    .bind(OWNER)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO collection_items \
         (id, collection_id, account_id, state, position, created_at, updated_at) \
         VALUES ($1, $3, $4, 1, 1, now(), now()), \
                ($2, $3, $5, 1, 2, now(), now())",
    )
    .bind(LOCAL_ITEM)
    .bind(REMOTE_ITEM)
    .bind(COLLECTION)
    .bind(LOCAL_MEMBER)
    .bind(REMOTE_MEMBER)
    .execute(pool)
    .await
    .unwrap();
}

async fn jobs(redis: &mut ConnectionManager, class: &str) -> Vec<serde_json::Value> {
    let queue = if class == "LocalNotificationWorker" {
        "default"
    } else {
        "push"
    };
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .filter(|job| {
            job["args"].as_array().is_some_and(|args| {
                args.iter().any(|arg| {
                    arg == COLLECTION || arg == OWNER || arg == LOCAL_MEMBER || arg == REMOTE_MEMBER
                })
            }) || job["args"][0]["collection"] == COLLECTION
        })
        .collect()
}

async fn all_jobs(redis: &mut ConnectionManager, class: &str) -> Vec<serde_json::Value> {
    let queue = if class == "LocalNotificationWorker" {
        "default"
    } else {
        "push"
    };
    let raw: Vec<String> = stream_job_payloads(redis, queue).await;
    raw.iter()
        .filter_map(|item| serde_json::from_str::<serde_json::Value>(item).ok())
        .filter(|job| job["class"] == class)
        .collect()
}

fn activity(job: &serde_json::Value) -> serde_json::Value {
    serde_json::from_str(job["args"][0].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn update_and_delete_match_collection_service_side_effects() {
    let _guard = TEST_LOCK.lock().await;
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let before_notifications = jobs(&mut redis, "LocalNotificationWorker").await.len();
    let before_collection_distribution =
        jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .len();
    let mut collection = Collection::find(&pool, COLLECTION).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();

    update_collection_service::call(
        &pool,
        &mut redis,
        &mut collection,
        &update_collection_service::Params {
            name: Some("Updated".to_owned()),
            tag_name: Some(Some(format!("#{}", tag_name()))),
            ..update_collection_service::Params::default()
        },
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(collection.name, "Updated");
    let tag_id: i64 = sqlx::query_scalar("SELECT id FROM tags WHERE name = $1")
        .bind(tag_name())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(collection.tag_id, Some(tag_id));
    assert_eq!(
        jobs(&mut redis, "LocalNotificationWorker").await.len(),
        before_notifications + 1
    );
    assert_eq!(
        jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .len(),
        before_collection_distribution + 1
    );
    assert!(
        jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .iter()
            .map(activity)
            .any(|payload| payload["type"] == "Update"
                && payload["object"]["name"] == "Updated"
                && payload["object"]["topic"]["name"] == format!("#{}", tag_name()))
    );

    update_collection_service::call(
        &pool,
        &mut redis,
        &mut collection,
        &update_collection_service::Params {
            name: Some("Updated".to_owned()),
            ..update_collection_service::Params::default()
        },
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(
        jobs(&mut redis, "LocalNotificationWorker").await.len(),
        before_notifications + 1
    );
    assert_eq!(
        jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .len(),
        before_collection_distribution + 1
    );

    update_collection_service::call(
        &pool,
        &mut redis,
        &mut collection,
        &update_collection_service::Params {
            discoverable: Some(false),
            ..update_collection_service::Params::default()
        },
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(
        jobs(&mut redis, "LocalNotificationWorker").await.len(),
        before_notifications + 1
    );
    assert_eq!(
        jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .len(),
        before_collection_distribution + 2
    );

    let error = update_collection_service::call(
        &pool,
        &mut redis,
        &mut collection,
        &update_collection_service::Params {
            name: Some(String::new()),
            ..update_collection_service::Params::default()
        },
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, AppError::RecordInvalid(_)));
    assert_eq!(
        Collection::find(&pool, COLLECTION).await.unwrap().name,
        "Updated"
    );

    let before_deliveries = jobs(&mut redis, "ActivityPub::DeliveryWorker").await.len();
    let before_account_distribution = jobs(&mut redis, "ActivityPub::AccountRawDistributionWorker")
        .await
        .len();
    delete_collection_service::call(&pool, &mut redis, &collection, &renderer.ctx)
        .await
        .unwrap();
    assert!(Collection::find(&pool, COLLECTION).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM collection_items WHERE collection_id = $1"
        )
        .bind(COLLECTION)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        jobs(&mut redis, "ActivityPub::DeliveryWorker").await.len(),
        before_deliveries + 2
    );
    assert_eq!(
        jobs(&mut redis, "ActivityPub::AccountRawDistributionWorker")
            .await
            .len(),
        before_account_distribution + 1
    );
    assert!(
        jobs(&mut redis, "ActivityPub::AccountRawDistributionWorker")
            .await
            .iter()
            .map(activity)
            .any(|payload| payload["type"] == "Remove")
    );

    cleanup(&pool).await;
}

#[tokio::test]
async fn creation_builds_items_and_routes_each_side_effect() {
    let _guard = TEST_LOCK.lock().await;
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(COLLECTION)
        .execute(&pool)
        .await
        .unwrap();

    let before_notifications = all_jobs(&mut redis, "LocalNotificationWorker").await.len();
    let before_distribution = all_jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
        .await
        .len();
    let before_requests = all_jobs(&mut redis, "ActivityPub::FeatureRequestWorker")
        .await
        .len();
    let owner = account::find(&pool, OWNER).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    let collection = create_collection_service::call(
        &pool,
        &mut redis,
        &create_collection_service::Params {
            name: Some("People to follow".to_owned()),
            description: Some("All my favourites".to_owned()),
            sensitive: Some(false),
            discoverable: Some(true),
            tag_name: Some(format!("#{}", tag_name())),
            account_ids: vec![LOCAL_MEMBER, REMOTE_MEMBER],
            ..create_collection_service::Params::default()
        },
        &owner,
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert!(collection.local);
    assert_eq!(collection.item_count, 2);
    let items = CollectionItem::ordered(&pool, collection.id).await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].account_id, Some(LOCAL_MEMBER));
    assert_eq!(items[0].state_enum(), Some(State::Accepted));
    assert_eq!(items[1].account_id, Some(REMOTE_MEMBER));
    assert_eq!(items[1].state_enum(), Some(State::Pending));
    assert!(items[1].activity_uri.as_deref().is_some_and(
        |uri| uri.starts_with("https://local.example/users/collection-owner/feature_requests/")
    ));
    assert_eq!(
        all_jobs(&mut redis, "LocalNotificationWorker").await.len(),
        before_notifications + 1
    );
    assert_eq!(
        all_jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .len(),
        before_distribution + 1
    );
    assert!(
        all_jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
            .await
            .iter()
            .map(activity)
            .any(|payload| payload["type"] == "Add"
                && payload["object"]["totalItems"] == 1
                && payload["object"]["orderedItems"]
                    .as_array()
                    .is_some_and(|items| items.len() == 1))
    );
    assert_eq!(
        all_jobs(&mut redis, "ActivityPub::FeatureRequestWorker")
            .await
            .len(),
        before_requests + 1
    );

    sqlx::query("UPDATE accounts SET discoverable = false WHERE id = $1")
        .bind(LOCAL_MEMBER)
        .execute(&pool)
        .await
        .unwrap();
    let count_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM collections WHERE account_id = $1")
            .bind(OWNER)
            .fetch_one(&pool)
            .await
            .unwrap();
    let error = create_collection_service::call(
        &pool,
        &mut redis,
        &create_collection_service::Params {
            name: Some("Denied".to_owned()),
            sensitive: Some(false),
            discoverable: Some(true),
            account_ids: vec![LOCAL_MEMBER],
            ..create_collection_service::Params::default()
        },
        &owner,
        &["en"],
        &renderer.ctx,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, AppError::NotPermitted));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM collections WHERE account_id = $1")
            .bind(OWNER)
            .fetch_one(&pool)
            .await
            .unwrap(),
        count_before
    );

    cleanup(&pool).await;
}

#[tokio::test]
async fn adding_one_account_enforces_policy_counter_and_limit() {
    let _guard = TEST_LOCK.lock().await;
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    sqlx::query("DELETE FROM collection_items WHERE collection_id = $1")
        .bind(COLLECTION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE collections SET item_count = 0 WHERE id = $1")
        .bind(COLLECTION)
        .execute(&pool)
        .await
        .unwrap();
    let collection = Collection::find(&pool, COLLECTION).await.unwrap();
    let local = account::find(&pool, LOCAL_MEMBER).await.unwrap();
    let remote = account::find(&pool, REMOTE_MEMBER).await.unwrap();
    let owner = account::find(&pool, OWNER).await.unwrap();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::shared();
    let before_notifications = all_jobs(&mut redis, "LocalNotificationWorker").await.len();
    let before_distribution = all_jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker")
        .await
        .len();
    let before_requests = all_jobs(&mut redis, "ActivityPub::FeatureRequestWorker")
        .await
        .len();

    let local_item = mastodon::app::services::add_account_to_collection_service::call(
        &pool,
        &mut redis,
        &collection,
        &local,
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(local_item.state_enum(), Some(State::Accepted));
    assert_eq!(
        Collection::find(&pool, COLLECTION)
            .await
            .unwrap()
            .item_count,
        1
    );
    assert_eq!(
        all_jobs(&mut redis, "LocalNotificationWorker").await.len(),
        before_notifications + 1
    );
    let distributions = all_jobs(&mut redis, "ActivityPub::CollectionRawDistributionWorker").await;
    assert_eq!(distributions.len(), before_distribution + 1);
    assert!(distributions.iter().map(activity).any(|payload| {
        payload["type"] == "Add" && payload["object"]["type"] == "FeaturedItem"
    }));

    let remote_item = mastodon::app::services::add_account_to_collection_service::call(
        &pool,
        &mut redis,
        &collection,
        &remote,
        &renderer.ctx,
    )
    .await
    .unwrap();
    assert_eq!(remote_item.state_enum(), Some(State::Pending));
    assert_eq!(
        Collection::find(&pool, COLLECTION)
            .await
            .unwrap()
            .item_count,
        2
    );
    assert_eq!(
        all_jobs(&mut redis, "ActivityPub::FeatureRequestWorker")
            .await
            .len(),
        before_requests + 1
    );

    sqlx::query("UPDATE accounts SET discoverable = false WHERE id = $1")
        .bind(LOCAL_MEMBER)
        .execute(&pool)
        .await
        .unwrap();
    let denied = account::find(&pool, LOCAL_MEMBER).await.unwrap();
    let error = mastodon::app::services::add_account_to_collection_service::call(
        &pool,
        &mut redis,
        &collection,
        &denied,
        &renderer.ctx,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, AppError::NotPermitted));

    sqlx::query(
        "INSERT INTO collection_items \
         (collection_id, state, \"position\", created_at, updated_at) \
         SELECT $1, 0, value, now(), now() FROM generate_series(3, 25) AS value",
    )
    .bind(COLLECTION)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE collections SET item_count = 25 WHERE id = $1")
        .bind(COLLECTION)
        .execute(&pool)
        .await
        .unwrap();
    let error = mastodon::app::services::add_account_to_collection_service::call(
        &pool,
        &mut redis,
        &collection,
        &owner,
        &renderer.ctx,
    )
    .await
    .unwrap_err();
    assert!(matches!(error, AppError::Validation(_)));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM collection_items WHERE collection_id = $1"
        )
        .bind(COLLECTION)
        .fetch_one(&pool)
        .await
        .unwrap(),
        25
    );

    local_item.destroy(&pool).await.unwrap();
    assert_eq!(
        Collection::find(&pool, COLLECTION)
            .await
            .unwrap()
            .item_count,
        24
    );
    cleanup(&pool).await;
}
