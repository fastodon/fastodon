//! The public status page, profile page and profile feed, read from the rows their controllers
//! load.

use axum::body::Body;
use axum::http::{Method, Request};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

const ALICE: i64 = 9_701_000_001;
const BOB: i64 = 9_701_000_002;
const PARENT: i64 = 9_701_000_011;
const QUOTED: i64 = 9_701_000_012;
const STATUS: i64 = 9_701_000_013;
const ORPHAN: i64 = 9_701_000_014;
const CARD: i64 = 9_701_000_021;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn state(pool: PgPool, redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "seo-schema-endpoint-secret".to_owned(),
        ),
    ]);
    let request =
        mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Production,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(
        &vite_config,
        &[r#"{
            "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
            "entrypoints/common.ts":{"file":"assets/common.js"},
            "entrypoints/application.ts":{"file":"assets/application.js"},
            "entrypoints/public.tsx":{"file":"assets/public.js"},
            "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
            "locales/en.json":{"file":"assets/en.json"}
        }"#],
    );
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis: redis.clone(),
        redis,
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: vite_config,
            manifest: vite_manifest,
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

async fn get(state: AppState, uri: &str) -> (u16, String) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .header("host", "example.test")
        .header("x-forwarded-proto", "https")
        .header("accept", "text/html")
        .body(Body::empty())
        .unwrap();
    let response = mastodon::router(state).oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// The page's `application/ld+json` document.
fn schema(body: &str) -> Value {
    let start = body
        .find(r#"<script type="application/ld+json">"#)
        .unwrap_or_else(|| panic!("no schema in {body}"))
        + r#"<script type="application/ld+json">"#.len();
    let end = start + body[start..].find("</script>").expect("closed script");
    serde_json::from_str(&body[start..end]).expect("valid JSON")
}

async fn execute(pool: &PgPool, sql: &'static str) {
    sqlx::query(sql).execute(pool).await.unwrap();
}

async fn cleanup(pool: &PgPool) {
    for statement in [
        "DELETE FROM media_attachments WHERE id IN (9701000031, 9701000032)",
        "DELETE FROM preview_cards_statuses WHERE status_id BETWEEN 9701000011 AND 9701000015",
        "DELETE FROM preview_cards WHERE id = 9701000021",
        "DELETE FROM quotes WHERE status_id BETWEEN 9701000011 AND 9701000015",
        "DELETE FROM statuses WHERE id BETWEEN 9701000011 AND 9701000015",
        "DELETE FROM account_stats WHERE account_id IN (9701000001, 9701000002)",
        "DELETE FROM users WHERE id = 9701000001",
        "DELETE FROM accounts WHERE id IN (9701000001, 9701000002)",
    ] {
        let _ = sqlx::query(statement).execute(pool).await;
    }
}

async fn seed(pool: &PgPool) {
    execute(
        pool,
        "INSERT INTO accounts (id, username, display_name, note, created_at, updated_at) \
         VALUES (9701000001, 'seoalice', '', 'Bio <b>&</b>', \
                 '2024-04-30 01:02:03.456789', '2024-05-01 01:03:03.5')",
    )
    .await;
    // `check_account_confirmation` needs the local account's user to be confirmed.
    execute(
        pool,
        "INSERT INTO users (id, account_id, email, approved, confirmed_at, created_at, updated_at) \
         VALUES (9701000001, 9701000001, 'seo-schema@example.test', true, now(), now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO account_stats (account_id, statuses_count, following_count, followers_count, \
                                    created_at, updated_at) \
         VALUES (9701000001, 7, -2, 12, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO accounts (id, username, domain, uri, url, inbox_url, created_at, updated_at) \
         VALUES (9701000002, 'bob', 'remote.example', 'https://remote.example/users/bob', \
                 'https://remote.example/@bob', 'https://remote.example/inbox', now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO statuses (id, account_id, text, local, visibility, created_at, updated_at) \
         VALUES (9701000011, 9701000001, 'parent', true, 0, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO statuses (id, account_id, text, uri, url, visibility, created_at, updated_at) \
         VALUES (9701000012, 9701000002, 'quoted', 'https://remote.example/statuses/12', \
                 'https://remote.example/@bob/12', 0, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO statuses (id, account_id, text, local, visibility, in_reply_to_id, \
                               in_reply_to_account_id, reply, created_at, edited_at, updated_at) \
         VALUES (9701000013, 9701000001, 'hello', true, 0, 9701000011, 9701000001, true, \
                 '2024-05-01 01:02:03.987654', '2024-05-01 02:02:03.1', now())",
    )
    .await;
    // A reply whose parent is deleted: `Status`'s default scope does not find it.
    execute(
        pool,
        "UPDATE statuses SET deleted_at = now() WHERE id = 9701000011",
    )
    .await;
    execute(
        pool,
        "INSERT INTO statuses (id, account_id, text, local, visibility, in_reply_to_id, reply, \
                               created_at, updated_at) \
         VALUES (9701000014, 9701000001, 'orphan', true, 0, 9701000011, true, now(), now())",
    )
    .await;
    // A top-level post: the feed leaves replies out.
    execute(
        pool,
        "INSERT INTO statuses (id, account_id, text, local, visibility, created_at, updated_at) \
         VALUES (9701000015, 9701000001, 'top', true, 0, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO media_attachments (id, status_id, account_id, type, file_file_name, \
                                        file_content_type, file_file_size, created_at, updated_at) \
         VALUES (9701000032, 9701000015, 9701000001, 0, 'feed.png', 'image/png', 5, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO quotes (account_id, status_id, quoted_status_id, quoted_account_id, state, \
                             created_at, updated_at) \
         VALUES (9701000001, 9701000013, 9701000012, 9701000002, 1, now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO preview_cards (id, url, title, created_at, updated_at) \
         VALUES (9701000021, 'https://news.example/story', 'Story', now(), now())",
    )
    .await;
    execute(
        pool,
        "INSERT INTO preview_cards_statuses (preview_card_id, status_id, url) \
         VALUES (9701000021, 9701000013, 'https://news.example/original'), \
                (9701000021, 9701000014, 'https://news.example/original')",
    )
    .await;
    execute(
        pool,
        "INSERT INTO media_attachments (id, status_id, account_id, type, file_file_name, \
                                        file_content_type, file_meta, description, created_at, \
                                        updated_at) \
         VALUES (9701000031, 9701000013, 9701000001, 0, 'photo.png', 'image/png', \
                 '{\"original\":{\"width\":640,\"height\":480}}', 'a photo', \
                 '2024-05-01 01:02:04.5', now())",
    )
    .await;
}

#[tokio::test]
async fn the_public_pages_carry_the_mastodon_5_schema_and_feed_thumbnails() {
    let Some((pool, redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(pool.clone(), redis);

    let (code, body) = get(state.clone(), &format!("/@seoalice/{STATUS}")).await;
    assert_eq!(code, 200, "{body}");
    let posting = schema(&body);
    assert_eq!(posting["@type"], "SocialMediaPosting");
    // `Time#iso8601`: whole seconds, UTC as `Z`.
    assert_eq!(posting["datePublished"], "2024-05-01T01:02:03Z");
    assert_eq!(posting["dateModified"], "2024-05-01T02:02:03Z");
    let images = posting["image"].as_array().expect("images");
    assert_eq!(images.len(), 1);
    let image = &images[0];
    assert_eq!(image["@type"], "ImageObject");
    assert_eq!(image["description"], "a photo");
    assert_eq!(
        (image["width"].as_i64(), image["height"].as_i64()),
        (Some(640), Some(480))
    );
    for (key, style) in [("contentURL", "original"), ("thumbnailURL", "small")] {
        let url = image[key].as_str().expect(key);
        assert!(
            url.starts_with("https://example.test/system/media_attachments/files/")
                && url.ends_with(&format!("/{style}/photo.png")),
            "{key} {url}"
        );
    }
    // A present quoted status wins over the preview card.
    assert_eq!(
        posting["sharedContent"],
        serde_json::json!({ "@type": "SocialMediaPosting", "url": "https://remote.example/@bob/12" })
    );
    // The parent is deleted.
    assert_eq!(
        posting["parentItem"],
        serde_json::json!({ "@type": "SocialMediaPosting", "url": null })
    );
    let author = &posting["author"];
    assert_eq!(author["name"], "seoalice");
    assert_eq!(author["identifier"], "seoalice@example.test");
    assert_eq!(author["description"], "Bio <b>&</b>");
    assert_eq!(author["url"], "https://example.test/@seoalice");
    assert_eq!(
        author["agentInteractionStatistic"][1]["userInteractionCount"], 0,
        "a negative following count reads as zero"
    );
    assert_eq!(
        author["interactionStatistic"][0]["userInteractionCount"],
        12
    );

    // Without a quote the card's own URL is shared, not the URL the status linked.
    let (code, body) = get(state.clone(), &format!("/@seoalice/{ORPHAN}")).await;
    assert_eq!(code, 200, "{body}");
    let orphan = schema(&body);
    assert_eq!(
        orphan["sharedContent"],
        serde_json::json!({ "@type": "WebPage", "url": "https://news.example/story" })
    );
    assert_eq!(orphan["parentItem"]["url"], Value::Null);
    assert!(orphan.get("image").is_none());

    let (code, body) = get(state.clone(), "/@seoalice").await;
    assert_eq!(code, 200, "{body}");
    let profile = schema(&body);
    assert_eq!(profile["@type"], "ProfilePage");
    assert_eq!(profile["datePublished"], "2024-04-30T01:02:03Z");
    assert_eq!(profile["dateModified"], "2024-05-01T01:03:03Z");
    assert_eq!(profile["mainEntity"], posting["author"]);

    // `remote_accounts#index`: the web app, as a 404 when the path names nothing remote, and
    // the permalink redirect for a signed-out visitor when it does.
    let (code, body) = get(state.clone(), "/@nobody@remote.example").await;
    assert_eq!(code, 404, "{body}");
    assert!(body.contains("id=\"mastodon\""), "{body}");
    let (code, _) = get(state.clone(), "/@seoalice/unknown/page").await;
    assert_eq!(code, 404);
    let (code, body) = get(state.clone(), "/@bob@remote.example").await;
    assert_eq!(code, 302, "{body}");

    // Without a thumbnail, the feed's thumbnail is the file's small style.
    let (code, feed) = get(state, "/@seoalice.rss").await;
    assert_eq!(code, 200, "{feed}");
    let thumbnails: Vec<&str> = feed
        .match_indices("<media:thumbnail url=\"")
        .map(|(index, prefix)| {
            let rest = &feed[index + prefix.len()..];
            &rest[..rest.find('"').expect("closed attribute")]
        })
        .collect();
    // The top-level post, then the self-reply (`without_replies` keeps those).
    assert_eq!(thumbnails.len(), 2, "{feed}");
    for (thumbnail, name) in thumbnails.iter().zip(["feed.png", "photo.png"]) {
        assert!(
            thumbnail.starts_with("https://example.test/system/media_attachments/files/")
                && thumbnail.ends_with(&format!("/small/{name}")),
            "{thumbnail}"
        );
    }

    cleanup(&pool).await;
}
