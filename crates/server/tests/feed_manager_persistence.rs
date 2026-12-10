use mastodon::app::lib::feed_manager::{
    add_to_feed, clean_feeds, key, merge_into_home, remove_from_feed, timeline_size, trim,
    unmerge_from_feed, MAX_ITEMS,
};
use redis::AsyncCommands;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

#[tokio::test]
async fn redis_feed_and_reblog_tracking_match_upstream_transitions() {
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        return;
    };
    let timeline_type = "feed-manager-test";
    let feed_id = 9_684_000_001;
    clean_feeds(&mut redis, timeline_type, &[feed_id])
        .await
        .unwrap();

    assert!(
        add_to_feed(&mut redis, timeline_type, feed_id, 100, None, Some(true))
            .await
            .unwrap()
    );
    assert!(
        !add_to_feed(
            &mut redis,
            timeline_type,
            feed_id,
            200,
            Some(100),
            Some(true)
        )
        .await
        .unwrap(),
        "a recent original suppresses its reblog"
    );
    assert!(
        remove_from_feed(&mut redis, timeline_type, feed_id, 100, None, Some(true))
            .await
            .unwrap()
    );
    assert!(add_to_feed(
        &mut redis,
        timeline_type,
        feed_id,
        200,
        Some(100),
        Some(true)
    )
    .await
    .unwrap());
    assert!(
        !add_to_feed(
            &mut redis,
            timeline_type,
            feed_id,
            201,
            Some(100),
            Some(true)
        )
        .await
        .unwrap(),
        "an extra reblog is tracked but not inserted"
    );
    assert!(remove_from_feed(
        &mut redis,
        timeline_type,
        feed_id,
        200,
        Some(100),
        Some(true)
    )
    .await
    .unwrap());
    let members: Vec<i64> = redis
        .zrange(key(timeline_type, feed_id, None), 0, -1)
        .await
        .unwrap();
    assert_eq!(
        members,
        [201],
        "oldest extra reblog replaces the removed one"
    );

    clean_feeds(&mut redis, timeline_type, &[feed_id])
        .await
        .unwrap();
    for id in 1..=(MAX_ITEMS as i64 + 5) {
        add_to_feed(&mut redis, timeline_type, feed_id, id, None, Some(false))
            .await
            .unwrap();
    }
    trim(&mut redis, timeline_type, feed_id).await.unwrap();
    assert_eq!(
        timeline_size(&mut redis, timeline_type, feed_id, None)
            .await
            .unwrap(),
        MAX_ITEMS as usize
    );
    clean_feeds(&mut redis, timeline_type, &[feed_id])
        .await
        .unwrap();
}

#[tokio::test]
async fn database_backed_merge_and_unmerge_are_wired() {
    const FROM: i64 = 9_684_100_001;
    const INTO: i64 = 9_684_100_002;
    const USER: i64 = 9_684_100_003;
    const STATUS: i64 = 9_684_100_004;
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        return;
    };
    clean_feeds(&mut redis, "home", &[INTO]).await.unwrap();
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([FROM, INTO])
        .execute(&pool)
        .await;
    for (id, name) in [(FROM, "from"), (INTO, "into")] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(format!("feed-merge-{name}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,current_sign_in_at,created_at,updated_at) \
         VALUES ($1,$2,'feed-merge@example.com',now(),now(),now())",
    )
    .bind(USER)
    .bind(INTO)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',0,now(),now())",
    )
    .bind(STATUS)
    .bind(FROM)
    .execute(&pool)
    .await
    .unwrap();
    merge_into_home(&pool, &mut redis, FROM, INTO, Some(true))
        .await
        .unwrap();
    let members: Vec<i64> = redis.zrange(key("home", INTO, None), 0, -1).await.unwrap();
    assert_eq!(members, [STATUS]);
    unmerge_from_feed(&pool, &mut redis, "home", INTO, FROM, Some(true))
        .await
        .unwrap();
    assert_eq!(
        timeline_size(&mut redis, "home", INTO, None).await.unwrap(),
        0
    );

    clean_feeds(&mut redis, "home", &[INTO]).await.unwrap();
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([FROM, INTO])
        .execute(&pool)
        .await;
}
