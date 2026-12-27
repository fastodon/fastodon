use std::collections::HashMap;

use mastodon::app::presenters::status_relationships_presenter::{
    authoring_account_ids, load, MapOverrides, Status,
};
use sqlx::PgPool;

const CURRENT: i64 = 9_674_000_001;
const OTHER: i64 = 9_674_000_002;
const OWN_STATUS: i64 = 9_674_000_101;
const OTHER_STATUS: i64 = 9_674_000_102;
const REBLOG: i64 = 9_674_000_103;
const CONVERSATION: i64 = 9_674_000_201;

async fn cleanup(pool: &PgPool) {
    for table in [
        "custom_filters",
        "status_pins",
        "conversation_mutes",
        "bookmarks",
        "favourites",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = $1"
        )))
        .bind(CURRENT)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind([OWN_STATUS, OTHER_STATUS, REBLOG])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([CURRENT, OTHER])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn all_maps_filters_overrides_and_authors_are_loaded() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    cleanup(&pool).await;
    // The filters are inserted directly, so the cached ones of an earlier run are dropped here.
    mastodon::config::cache::delete(&mut redis, &format!("filters:v3:{CURRENT}"))
        .await
        .unwrap();

    for (id, username) in [
        (CURRENT, "relationships-current"),
        (OTHER, "relationships-other"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1, now(), now())")
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    for (id, account_id, reblog_of_id, text) in [
        (OWN_STATUS, CURRENT, None, "blocked phrase"),
        (OTHER_STATUS, OTHER, None, "other"),
        (REBLOG, CURRENT, Some(OTHER_STATUS), ""),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
                (id, account_id, conversation_id, reblog_of_id, text, visibility, \
                 created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 0, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(CONVERSATION)
        .bind(reblog_of_id)
        .bind(text)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO favourites (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(CURRENT)
    .bind(OTHER_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bookmarks (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(CURRENT)
    .bind(OWN_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversation_mutes (account_id, conversation_id) VALUES ($1, $2)")
        .bind(CURRENT)
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO status_pins (account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(CURRENT)
    .bind(OWN_STATUS)
    .execute(&pool)
    .await
    .unwrap();

    let filter_id: i64 = sqlx::query_scalar(
        "INSERT INTO custom_filters \
            (account_id, phrase, context, action, created_at, updated_at) \
         VALUES ($1, 'test', ARRAY['home'], 0, now(), now()) RETURNING id",
    )
    .bind(CURRENT)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filter_keywords \
            (custom_filter_id, keyword, whole_word, created_at, updated_at) \
         VALUES ($1, 'blocked', true, now(), now())",
    )
    .bind(filter_id)
    .execute(&pool)
    .await
    .unwrap();

    let arena = vec![
        Status {
            id: OWN_STATUS,
            reblog_of_id: None,
            account_id: CURRENT,
            visibility: "public".to_owned(),
            conversation_id: Some(CONVERSATION),
            proper_idx: 0,
            quote: None,
            searchable_text: "blocked phrase".to_owned(),
        },
        Status {
            id: OTHER_STATUS,
            reblog_of_id: None,
            account_id: OTHER,
            visibility: "public".to_owned(),
            conversation_id: Some(CONVERSATION),
            proper_idx: 1,
            quote: None,
            searchable_text: "other".to_owned(),
        },
        Status {
            id: REBLOG,
            reblog_of_id: Some(OTHER_STATUS),
            account_id: CURRENT,
            visibility: "public".to_owned(),
            conversation_id: Some(CONVERSATION),
            proper_idx: 1,
            quote: None,
            searchable_text: "other".to_owned(),
        },
    ];
    let input = [Some(0), Some(2)];
    let mut overrides = MapOverrides::default();
    overrides.favourites_map.insert(OTHER_STATUS, false);
    overrides
        .attributes_map
        .insert(OWN_STATUS, serde_json::json!({ "forced": true }));

    let loaded = load(
        &pool,
        &mut redis,
        &arena,
        &input,
        Some(CURRENT),
        overrides,
        chrono::Utc::now().timestamp(),
    )
    .await
    .unwrap();
    assert_eq!(loaded.reblogs_map.get(&OTHER_STATUS), Some(&true));
    assert_eq!(loaded.favourites_map.get(&OTHER_STATUS), Some(&false));
    assert_eq!(loaded.bookmarks_map.get(&OWN_STATUS), Some(&true));
    assert_eq!(loaded.mutes_map.get(&CONVERSATION), Some(&true));
    assert_eq!(loaded.pins_map.get(&OWN_STATUS), Some(&true));
    assert_eq!(loaded.filters_map[&OWN_STATUS][0].filter_id, filter_id);
    assert_eq!(
        loaded.attributes_map[&OWN_STATUS],
        serde_json::json!({ "forced": true })
    );

    assert_eq!(
        authoring_account_ids(&arena, &input, &HashMap::new()),
        [CURRENT, OTHER]
    );
    let signed_out = load(
        &pool,
        &mut redis,
        &arena,
        &input,
        None,
        MapOverrides::default(),
        chrono::Utc::now().timestamp(),
    )
    .await
    .unwrap();
    assert_eq!(signed_out, Default::default());

    cleanup(&pool).await;
}
