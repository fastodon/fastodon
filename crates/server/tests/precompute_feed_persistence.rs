use mastodon::app::helpers::database_helper::Database;
use mastodon::app::lib::feed_manager::{clean_feeds, key, timeline_size};
use mastodon::app::services::precompute_feed_service;
use mastodon::app::workers::regeneration_worker;
use mastodon::models::feed;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

const OWNER: i64 = 9_651_001;
const FOLLOWED: i64 = 9_651_002;
const MISSING: i64 = 9_651_999;
const LIST_ID: i64 = 9_651_100;
const OWN_STATUS: i64 = 9_651_201;
const FOLLOWED_STATUS: i64 = 9_651_202;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn seed(pool: &PgPool) {
    for (id, slug) in [(OWNER, "owner"), (FOLLOWED, "followed")] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("precompute-{slug}"))
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(OWNER)
    .bind(FOLLOWED)
    .execute(pool)
    .await
    .unwrap();

    for (id, account) in [(OWN_STATUS, OWNER), (FOLLOWED_STATUS, FOLLOWED)] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, 'hello', 0, now(), now())",
        )
        .bind(id)
        .bind(account)
        .execute(pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO lists (id, account_id, title, replies_policy, exclusive, created_at, updated_at) \
         VALUES ($1, $2, 'friends', 1, false, now(), now())",
    )
    .bind(LIST_ID)
    .bind(OWNER)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO list_accounts (list_id, account_id, follow_id) \
         SELECT $1, $2, id FROM follows WHERE account_id = $3 AND target_account_id = $2",
    )
    .bind(LIST_ID)
    .bind(FOLLOWED)
    .bind(OWNER)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM list_accounts WHERE list_id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = $1")
        .bind(LIST_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = ANY($1)")
        .bind(vec![OWNER, FOLLOWED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id = ANY($1)")
        .bind(vec![OWNER, FOLLOWED])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![OWNER, FOLLOWED])
        .execute(pool)
        .await;
    let _ = clean_feeds(redis, "home", &[OWNER]).await;
    let _ = clean_feeds(redis, "list", &[LIST_ID]).await;
    let _: Result<i64, _> = redis.del(feed::regeneration_key(OWNER)).await;
}

#[tokio::test]
async fn precomputing_fills_the_owned_timelines_skips_filled_ones_and_upgrades_legacy_keys() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    seed(&pool).await;

    let refresh = feed::regeneration_in_progress(&mut redis, OWNER)
        .await
        .unwrap();
    assert!(refresh.is_running());
    assert!(feed::is_regenerating(&mut redis, OWNER).await.unwrap());

    precompute_feed_service::call(&pool, &mut redis, OWNER, false)
        .await
        .unwrap();

    assert_eq!(
        timeline_size(&mut redis, "home", OWNER, None)
            .await
            .unwrap(),
        2,
        "the home feed carries the owner's own status and the followed account's"
    );
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        1
    );
    assert!(
        !feed::is_regenerating(&mut redis, OWNER).await.unwrap(),
        "the ensure block finishes the refresh"
    );

    let filled: Vec<i64> = redis.zrange(key("home", OWNER, None), 0, -1).await.unwrap();
    assert!(filled.contains(&OWN_STATUS) && filled.contains(&FOLLOWED_STATUS));

    let _ = clean_feeds(&mut redis, "home", &[OWNER]).await;
    let _ = clean_feeds(&mut redis, "list", &[LIST_ID]).await;

    let _: () = redis.set(feed::regeneration_key(OWNER), "1").await.unwrap();
    assert!(
        feed::is_regenerating(&mut redis, OWNER).await.unwrap(),
        "a legacy string key is replaced by a running async refresh"
    );

    let _: () = redis
        .zadd_multiple(
            key("home", OWNER, None),
            &(0..401_i64)
                .map(|offset| (offset, 900_000 + offset))
                .collect::<Vec<_>>(),
        )
        .await
        .unwrap();

    precompute_feed_service::call(&pool, &mut redis, OWNER, true)
        .await
        .unwrap();

    assert_eq!(
        timeline_size(&mut redis, "home", OWNER, None)
            .await
            .unwrap(),
        401,
        "a home feed past half of MAX_ITEMS is left untouched"
    );
    assert_eq!(
        timeline_size(&mut redis, "list", LIST_ID, None)
            .await
            .unwrap(),
        1,
        "the empty list is still populated"
    );
    assert!(!feed::is_regenerating(&mut redis, OWNER).await.unwrap());

    cleanup(&pool, &mut redis).await;
}

#[tokio::test]
async fn the_worker_ignores_an_account_that_is_gone() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let database = Database::new(pool.clone(), None);

    regeneration_worker::perform(&database, &mut redis, MISSING)
        .await
        .expect("a missing account is not an error");

    assert!(
        !feed::is_regenerating(&mut redis, MISSING).await.unwrap(),
        "the service never ran, so no refresh was created"
    );

    let _: Result<i64, _> = redis.del(feed::regeneration_key(MISSING)).await;
}
