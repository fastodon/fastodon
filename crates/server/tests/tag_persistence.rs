use chrono::{TimeZone, Utc};
use mastodon::error::AppError;
use mastodon::models::tag::{SearchOptions, TagRow};
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_672_000_001;
const PREFIX: &str = "tagpersistence";

async fn cleanup(pool: &PgPool) {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM tags WHERE name LIKE $1")
        .bind(format!("{PREFIX}%"))
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let _ = sqlx::query("DELETE FROM statuses_tags WHERE tag_id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM featured_tags WHERE tag_id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn class_methods_scopes_and_associations_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind("tag-persistence-owner")
    .execute(&pool)
    .await
    .unwrap();

    let exact = TagRow::create(
        &pool,
        &format!("#{PREFIX}Match"),
        Some(&format!("{PREFIX}Match")),
    )
    .await
    .unwrap();
    let longer = TagRow::create(
        &pool,
        &format!("{PREFIX}matchlater"),
        Some(&format!("{PREFIX}MatchLater")),
    )
    .await
    .unwrap();
    let hidden = TagRow::create(
        &pool,
        &format!("{PREFIX}matchhidden"),
        Some(&format!("{PREFIX}MatchHidden")),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE tags SET reviewed_at = now() WHERE id = ANY($1)")
        .bind([exact.id, longer.id])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE tags SET listable = false WHERE id = $1")
        .bind(hidden.id)
        .execute(&pool)
        .await
        .unwrap();

    let found = TagRow::find_normalized(&pool, &format!("#{PREFIX}MATCH"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.id, exact.id);

    let default_results = TagRow::search_for(
        &pool,
        Some(&format!("  {PREFIX}match  ")),
        5,
        0,
        SearchOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        default_results.iter().map(|tag| tag.id).collect::<Vec<_>>(),
        [exact.id, longer.id]
    );
    let with_hidden = TagRow::search_for(
        &pool,
        Some(&format!("{PREFIX}match")),
        5,
        0,
        SearchOptions {
            exclude_unlistable: false,
            exclude_unreviewed: false,
        },
    )
    .await
    .unwrap();
    assert!(with_hidden.iter().any(|tag| tag.id == hidden.id));

    let mut yielded = 0;
    let duplicate_inputs = [format!("#{PREFIX}Duplicate"), format!("{PREFIX}duplicate")];
    let deduplicated =
        TagRow::find_or_create_by_names_with(&pool, &duplicate_inputs, |_| yielded += 1)
            .await
            .unwrap();
    assert_eq!(deduplicated.len(), 1);
    assert_eq!(yielded, 1);

    let rename = exact
        .update_names(&pool, Some(&format!("{PREFIX}different")), None)
        .await
        .unwrap_err();
    assert!(matches!(rename, AppError::Validation(message) if message.contains("previous name")));

    let day = 86_400;
    let now = Utc::now().timestamp();
    let status_old = mastodon::support::snowflake::id_at_seconds(now - 2 * day);
    let status_new = mastodon::support::snowflake::id_at_seconds(now - day);
    let status_discarded = mastodon::support::snowflake::id_at_seconds(now);
    for (id, days_ago) in [(status_old, 2), (status_new, 1)] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
             VALUES ($1, $2, '', now() - make_interval(days => $3), now() - make_interval(days => $3))",
        )
        .bind(id)
        .bind(ACCOUNT_ID)
        .bind(days_ago)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, deleted_at, created_at, updated_at) \
         VALUES ($1, $2, '', now(), now(), now())",
    )
    .bind(status_discarded)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    let discarded_only = TagRow::create(&pool, &format!("{PREFIX}discardedonly"), None)
        .await
        .unwrap();
    sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
        .bind(status_discarded)
        .bind(discarded_only.id)
        .execute(&pool)
        .await
        .unwrap();
    for (status_id, tag_id) in [
        (status_old, exact.id),
        (status_old, longer.id),
        (status_new, exact.id),
    ] {
        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
            .bind(status_id)
            .bind(tag_id)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO featured_tags \
         (account_id, tag_id, name, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind(longer.id)
    .bind(&longer.name)
    .execute(&pool)
    .await
    .unwrap();

    let recent = TagRow::recently_used(&pool, ACCOUNT_ID).await.unwrap();
    assert_eq!(recent[0].id, exact.id);
    assert!(
        !recent.iter().any(|tag| tag.id == discarded_only.id),
        "a tag reachable only through a discarded status must not be recently_used"
    );
    let suggestions = TagRow::suggestions_for_account(&pool, ACCOUNT_ID)
        .await
        .unwrap();
    assert_eq!(
        suggestions.iter().map(|tag| tag.id).collect::<Vec<_>>(),
        [exact.id]
    );

    cleanup(&pool).await;
}

#[tokio::test]
async fn trends_history_uses_real_redis_commands() {
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(redis_url).unwrap();
    let mut redis = match redis::aio::ConnectionManager::new(client).await {
        Ok(redis) => redis,
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            return;
        }
    };

    let history = mastodon::models::trends_history::History::new("tag-test", 9_672_999);
    let at = Utc.with_ymd_and_hms(2026, 7, 23, 15, 0, 0).unwrap();
    let day = history.get(at);
    let _: usize = redis.del(day.uses_key()).await.unwrap();
    let _: usize = redis.del(day.accounts_key()).await.unwrap();

    history.add(&mut redis, 10, at).await.unwrap();
    history.add(&mut redis, 10, at).await.unwrap();
    history.add(&mut redis, 11, at).await.unwrap();
    assert_eq!(day.uses(&mut redis).await.unwrap(), 3);
    assert_eq!(day.accounts(&mut redis).await.unwrap(), 2);

    let json = day.as_json(&mut redis).await.unwrap();
    assert_eq!(json["uses"], "3");
    assert_eq!(json["accounts"], "2");
    assert_eq!(json["day"], day.day().timestamp().to_string());

    let aggregate = history.aggregate([at.date_naive()]);
    assert_eq!(aggregate.uses(&mut redis).await.unwrap(), 3);
    assert_eq!(aggregate.accounts(&mut redis).await.unwrap(), 2);

    let uses_ttl: i64 = redis.ttl(day.uses_key()).await.unwrap();
    let accounts_ttl: i64 = redis.ttl(day.accounts_key()).await.unwrap();
    assert!((1..=mastodon::models::trends_history::EXPIRE_AFTER_SECS).contains(&uses_ttl));
    assert!((1..=mastodon::models::trends_history::EXPIRE_AFTER_SECS).contains(&accounts_ttl));

    let _: usize = redis.del(day.uses_key()).await.unwrap();
    let _: usize = redis.del(day.accounts_key()).await.unwrap();
}
