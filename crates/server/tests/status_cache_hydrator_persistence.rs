use std::time::Duration;

use futures_util::StreamExt;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::lib::status_cache_hydrator::{hydrate, render, render_many};
use mastodon::app::workers::push_update_worker;
use serde_json::json;
use sqlx::PgPool;

const AUTHOR: i64 = 9_692_000_001;
const READER: i64 = 9_692_000_002;
const STATUS: i64 = 9_692_000_003;
const REBLOG: i64 = 9_692_000_004;
const POLL: i64 = 9_692_000_005;
const CONVERSATION: i64 = 9_692_000_006;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://localhost:6379/9").await
}

fn renderer() -> Renderer {
    let mut env = mastodon::config::Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), "hydrator.test".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    Renderer::resolve(&env, mastodon::config::RailsEnv::Test)
}

async fn drop_cache(redis: &mut redis::aio::ConnectionManager, ids: &[i64]) {
    for id in ids {
        let _: Result<i64, _> =
            redis::AsyncCommands::del(redis, format!("cache:fan-out/{id}")).await;
    }
}

async fn cleanup(pool: &PgPool) {
    let statuses = vec![STATUS, REBLOG];
    let accounts = vec![AUTHOR, READER];
    for sql in [
        "DELETE FROM poll_votes WHERE account_id = ANY($1)",
        "DELETE FROM bookmarks WHERE account_id = ANY($1)",
        "DELETE FROM favourites WHERE account_id = ANY($1)",
        "DELETE FROM status_pins WHERE account_id = ANY($1)",
        "DELETE FROM conversation_mutes WHERE account_id = ANY($1)",
    ] {
        let _ = sqlx::query(sql).bind(&accounts).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1) OR reblog_of_id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id = $1")
        .bind(POLL)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn per_recipient_state_never_leaks_between_accounts() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    drop_cache(&mut redis, &[STATUS, REBLOG]).await;
    let renderer = renderer();
    let now = chrono::Utc::now();

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'hydrator-author', now(), now()), ($2, 'hydrator-reader', now(), now())",
    )
    .bind(AUTHOR)
    .bind(READER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversations (id, created_at, updated_at) VALUES ($1, now(), now())")
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, conversation_id, created_at, updated_at) \
         VALUES ($1, $2, 'hello', $3, now(), now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .bind(CONVERSATION)
    .execute(&pool)
    .await
    .unwrap();

    let payload = hydrate(&pool, &mut redis, &renderer, STATUS, READER, false, now)
        .await
        .unwrap();
    assert_eq!(payload["favourited"], json!(false));
    assert_eq!(payload["reblogged"], json!(false));
    assert_eq!(payload["muted"], json!(false));
    assert_eq!(payload["bookmarked"], json!(false));
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379/9".to_owned());
    let client = redis::Client::open(redis_url).unwrap();
    let mut pubsub = client.get_async_pubsub().await.unwrap();
    let channel = format!("timeline:{READER}:worker-test");
    pubsub.subscribe(&channel).await.unwrap();
    let mut messages = pubsub.on_message();
    push_update_worker::perform(
        &pool,
        &mut redis,
        &renderer,
        READER,
        STATUS,
        Some(&channel),
        true,
    )
    .await
    .unwrap();
    let raw: String = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap()
        .get_payload()
        .unwrap();
    let message: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(message["event"], "status.update");
    assert_eq!(message["payload"]["id"], STATUS.to_string());
    push_update_worker::perform(&pool, &mut redis, &renderer, READER, -1, None, false)
        .await
        .unwrap();
    assert!(
        payload.get("pinned").is_none(),
        "a reader must not be told about the author's pins"
    );
    let cached = mastodon::config::cache::read(&mut redis, &format!("fan-out/{STATUS}"))
        .await
        .unwrap()
        .expect("the render is cached");
    for key in [
        "favourited",
        "reblogged",
        "muted",
        "bookmarked",
        "pinned",
        "filtered",
    ] {
        assert!(
            cached.get(key).is_none(),
            "hydration wrote {key} back into the SHARED cache entry"
        );
    }

    let payload = hydrate(&pool, &mut redis, &renderer, STATUS, AUTHOR, false, now)
        .await
        .unwrap();
    assert_eq!(payload["pinned"], json!(false));

    sqlx::query("INSERT INTO favourites (account_id, status_id, created_at, updated_at) VALUES ($1,$2,now(),now())")
        .bind(READER).bind(STATUS).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO bookmarks (account_id, status_id, created_at, updated_at) VALUES ($1,$2,now(),now())")
        .bind(READER).bind(STATUS).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO conversation_mutes (account_id, conversation_id) VALUES ($1,$2)")
        .bind(READER)
        .bind(CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, reblog_of_id, created_at, updated_at) \
         VALUES ($1, $2, '', $3, now(), now())",
    )
    .bind(REBLOG)
    .bind(READER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();

    let reader_payload = hydrate(&pool, &mut redis, &renderer, STATUS, READER, false, now)
        .await
        .unwrap();
    assert_eq!(reader_payload["favourited"], json!(true));
    assert_eq!(reader_payload["bookmarked"], json!(true));
    assert_eq!(reader_payload["muted"], json!(true));
    assert_eq!(reader_payload["reblogged"], json!(true));

    let author_payload = hydrate(&pool, &mut redis, &renderer, STATUS, AUTHOR, false, now)
        .await
        .unwrap();
    for key in ["favourited", "bookmarked", "muted", "reblogged"] {
        assert_eq!(
            author_payload[key],
            json!(false),
            "{key} leaked from the reader to the author"
        );
    }

    let wrapper = hydrate(&pool, &mut redis, &renderer, REBLOG, READER, false, now)
        .await
        .unwrap();
    assert_eq!(wrapper["muted"], json!(false), "a mute is on the original");
    assert_eq!(wrapper["bookmarked"], json!(false));
    assert_eq!(
        wrapper["pinned"],
        json!(false),
        "the reader wrote the reblog"
    );
    assert_eq!(
        wrapper["favourited"], wrapper["reblog"]["favourited"],
        "the wrapper copies the original's favourited up"
    );
    assert_eq!(wrapper["reblogged"], wrapper["reblog"]["reblogged"]);
    assert_eq!(wrapper["filtered"], wrapper["reblog"]["filtered"]);
    assert_eq!(
        wrapper["quote_approval"],
        wrapper["reblog"]["quote_approval"]
    );

    drop_cache(&mut redis, &[STATUS, REBLOG]).await;
    cleanup(&pool).await;
}

#[tokio::test]
async fn the_author_never_gets_their_own_poll_votes_back() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let (author, reader, status, poll) =
        (AUTHOR + 1_000, READER + 1_000, STATUS + 1_000, POLL + 1_000);
    let renderer = renderer();
    let now = chrono::Utc::now();
    let _ = sqlx::query("DELETE FROM poll_votes WHERE poll_id = $1")
        .bind(poll)
        .execute(&pool)
        .await;
    let _ = sqlx::query("UPDATE statuses SET poll_id = NULL WHERE id = $1")
        .bind(status)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id = $1")
        .bind(poll)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(status)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![author, reader])
        .execute(&pool)
        .await;
    drop_cache(&mut redis, &[status]).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'hydrator-poll-author', now(), now()), \
                ($2, 'hydrator-poll-reader', now(), now())",
    )
    .bind(author)
    .bind(reader)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'poll', now(), now())",
    )
    .bind(status)
    .bind(author)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO polls (id, account_id, status_id, expires_at, options, cached_tallies, \
                            created_at, updated_at) \
         VALUES ($1, $2, $3, now() + interval '1 day', ARRAY['a','b'], ARRAY[0,0], now(), now())",
    )
    .bind(poll)
    .bind(author)
    .bind(status)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE statuses SET poll_id = $2 WHERE id = $1")
        .bind(status)
        .bind(poll)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO poll_votes (poll_id, account_id, choice, created_at, updated_at) \
         VALUES ($1,$2,1,now(),now()), ($1,$3,0,now(),now())",
    )
    .bind(poll)
    .bind(author)
    .bind(reader)
    .execute(&pool)
    .await
    .unwrap();

    let reader_payload = hydrate(&pool, &mut redis, &renderer, status, reader, true, now)
        .await
        .unwrap();
    assert_eq!(reader_payload["poll"]["voted"], json!(true));
    assert_eq!(reader_payload["poll"]["own_votes"], json!([0]));

    let author_payload = hydrate(&pool, &mut redis, &renderer, status, author, true, now)
        .await
        .unwrap();
    assert_eq!(author_payload["poll"]["voted"], json!(true));
    assert_eq!(author_payload["poll"]["own_votes"], json!([]));

    let fresh = hydrate(&pool, &mut redis, &renderer, status, reader, false, now)
        .await
        .unwrap();
    assert_eq!(fresh["poll"]["voted"], json!(false));
    assert_eq!(fresh["poll"]["own_votes"], json!([]));

    drop_cache(&mut redis, &[status]).await;
    let _ = sqlx::query("DELETE FROM poll_votes WHERE poll_id = $1")
        .bind(poll)
        .execute(&pool)
        .await;
    let _ = sqlx::query("UPDATE statuses SET poll_id = NULL WHERE id = $1")
        .bind(status)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id = $1")
        .bind(poll)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(status)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![author, reader])
        .execute(&pool)
        .await;
}

#[tokio::test]
async fn a_destroyed_preview_card_does_not_crash_the_delivery() {
    let fixture: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/fan_out_payload.json"
        ))
        .expect("fan_out_payload.json"),
    )
    .expect("JSON");
    assert_eq!(
        fixture["deviation_65"]["raise"].as_str(),
        Some("NoMethodError"),
        "upstream no longer raises here — recheck CLAUDE.md D65"
    );

    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let (author, reader, status, card) = (
        AUTHOR + 2_000,
        READER + 2_000,
        STATUS + 2_000,
        STATUS + 2_001,
    );
    let renderer = renderer();
    let now = chrono::Utc::now();

    let clear = |pool: PgPool| async move {
        for sql in [
            "DELETE FROM preview_cards_statuses WHERE status_id = $1",
            "DELETE FROM statuses WHERE id = $1",
        ] {
            let _ = sqlx::query(sql).bind(status).execute(&pool).await;
        }
        let _ = sqlx::query("DELETE FROM preview_cards WHERE id = $1")
            .bind(card)
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
            .bind(vec![author, reader])
            .execute(&pool)
            .await;
    };
    clear(pool.clone()).await;
    drop_cache(&mut redis, &[status]).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'hydrator-card-author', now(), now()), \
                ($2, 'hydrator-card-reader', now(), now())",
    )
    .bind(author)
    .bind(reader)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'card', now(), now())",
    )
    .bind(status)
    .bind(author)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards (id, url, title, unverified_author_account_id, \
                                    created_at, updated_at) \
         VALUES ($1, 'https://card.example/vanishing', 'Gone', $2, now(), now())",
    )
    .bind(card)
    .bind(reader)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards_statuses (status_id, preview_card_id, url) \
         VALUES ($1, $2, 'https://card.example/vanishing')",
    )
    .bind(status)
    .bind(card)
    .execute(&pool)
    .await
    .unwrap();

    let with_card = hydrate(&pool, &mut redis, &renderer, status, reader, false, now)
        .await
        .unwrap();
    assert_eq!(
        with_card["card"]["missing_attribution"],
        json!(true),
        "the reader IS the unverified author while the card exists"
    );

    let _ = sqlx::query("DELETE FROM preview_cards_statuses WHERE preview_card_id = $1")
        .bind(card)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id = $1")
        .bind(card)
        .execute(&pool)
        .await;

    let after = hydrate(&pool, &mut redis, &renderer, status, reader, false, now)
        .await
        .expect("the port must not crash where upstream raises NoMethodError");
    assert_eq!(
        after["card"]["missing_attribution"],
        json!(false),
        "nobody is the unverified author of a card that no longer exists"
    );

    drop_cache(&mut redis, &[status]).await;
    clear(pool.clone()).await;
}

#[tokio::test]
async fn rest_rendering_shows_a_card_attached_after_the_fan_out() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let (author, reader, status, card) = (
        AUTHOR + 3_000,
        READER + 3_000,
        STATUS + 3_000,
        STATUS + 3_001,
    );
    let renderer = renderer();
    let now = chrono::Utc::now();

    let clear = |pool: PgPool| async move {
        for sql in [
            "DELETE FROM preview_cards_statuses WHERE status_id = $1",
            "DELETE FROM statuses WHERE id = $1",
        ] {
            let _ = sqlx::query(sql).bind(status).execute(&pool).await;
        }
        let _ = sqlx::query("DELETE FROM preview_cards WHERE id = $1")
            .bind(card)
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
            .bind(vec![author, reader])
            .execute(&pool)
            .await;
    };
    clear(pool.clone()).await;
    drop_cache(&mut redis, &[status]).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'hydrator-late-card-author', now(), now()), \
                ($2, 'hydrator-late-card-reader', now(), now())",
    )
    .bind(author)
    .bind(reader)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'https://card.example/late', now(), now())",
    )
    .bind(status)
    .bind(author)
    .execute(&pool)
    .await
    .unwrap();

    // The fan-out renders the status before LinkCrawlWorker attaches its card.
    let streamed = hydrate(&pool, &mut redis, &renderer, status, reader, false, now)
        .await
        .unwrap();
    assert!(streamed["card"].is_null());

    sqlx::query(
        "INSERT INTO preview_cards (id, url, title, created_at, updated_at) \
         VALUES ($1, 'https://card.example/late', 'Late card', now(), now())",
    )
    .bind(card)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards_statuses (status_id, preview_card_id, url) \
         VALUES ($1, $2, 'https://card.example/late')",
    )
    .bind(status)
    .bind(card)
    .execute(&pool)
    .await
    .unwrap();

    let streamed = hydrate(&pool, &mut redis, &renderer, status, reader, false, now)
        .await
        .unwrap();
    assert!(
        streamed["card"].is_null(),
        "streaming reads the fan-out cache, as upstream's StatusCacheHydrator does"
    );

    let shown = render(&pool, &mut redis, &renderer, status, reader, now)
        .await
        .unwrap();
    assert_eq!(shown["card"]["title"], json!("Late card"));
    let listed = render_many(&pool, &mut redis, &renderer, &[status], reader, now)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["card"]["title"], json!("Late card"));
    assert_eq!(
        listed[0], shown,
        "a timeline entry and the status itself agree"
    );

    drop_cache(&mut redis, &[status]).await;
    render(&pool, &mut redis, &renderer, status, reader, now)
        .await
        .unwrap();
    render_many(&pool, &mut redis, &renderer, &[status], reader, now)
        .await
        .unwrap();
    let cached = mastodon::config::cache::read(&mut redis, &format!("fan-out/{status}"))
        .await
        .unwrap();
    assert!(
        cached.is_none(),
        "REST rendering never fills the fan-out cache"
    );

    clear(pool.clone()).await;
}
