use mastodon::app::helpers::accounts_helper::{
    account_bio_html, account_custom_emojis, custom_emojified_display_name,
};
use mastodon::config::RailsEnv;
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_684_300_001;
const PLAIN_ACCOUNT_ID: i64 = 9_684_300_002;
const EMOJI_ID: i64 = 9_684_300_003;
const SHORTCODE: &str = "rs_display_name_emoji";

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn state(pool: &PgPool, redis: &redis::aio::ConnectionManager) -> mastodon::AppState {
    let env: mastodon::config::Env = [
        ("RAILS_ENV".to_owned(), "test".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
    ]
    .into_iter()
    .collect();
    let request = mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap();
    mastodon::AppState::new(mastodon::AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool.clone(), None),
        redis: redis.clone(),
        worker_redis: redis.clone(),
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Test,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: mastodon::vendor::vite_ruby::Config::resolve(
                &env,
                RailsEnv::Test,
                env!("CARGO_MANIFEST_DIR"),
            ),
            manifest: Default::default(),
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([ACCOUNT_ID, PLAIN_ACCOUNT_ID])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id = $1")
        .bind(EMOJI_ID)
        .execute(pool)
        .await;
    let _: redis::RedisResult<()> = redis.del(format!("cache:emoji:{SHORTCODE}")).await;
}

#[tokio::test]
async fn account_display_names_and_bios_render_their_custom_emojis() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    sqlx::query(
        "INSERT INTO custom_emojis (id, shortcode, domain, image_file_name, image_content_type, \
         image_file_size, image_updated_at, created_at, updated_at) \
         VALUES ($1, $2, NULL, 'emoji.png', 'image/png', 1, now(), now(), now())",
    )
    .bind(EMOJI_ID)
    .bind(SHORTCODE)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, display_name, note, created_at, updated_at) \
         VALUES ($1, 'emoji_name', $2, $3, now(), now()), \
                ($4, 'plain_name', 'Plain & <simple>', '', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .bind(format!("Alice & :{SHORTCODE}: co"))
    .bind(format!("Hi :{SHORTCODE}:"))
    .bind(PLAIN_ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();

    let state = state(&pool, &redis);
    let account = mastodon::models::account::find(&pool, ACCOUNT_ID)
        .await
        .unwrap();
    let emojis = account_custom_emojis(&state, &account).await.unwrap();
    assert_eq!(emojis.len(), 1);
    let emoji = &emojis[0];
    assert_eq!(emoji.shortcode, SHORTCODE);

    let still = format!(
        "<img rel=\"emoji\" draggable=\"false\" width=\"16\" height=\"16\" \
         class=\"emojione custom-emoji\" alt=\":{SHORTCODE}:\" title=\":{SHORTCODE}:\" \
         data-original=\"{}\" data-static=\"{}\" src=\"{}\">",
        emoji.original_url, emoji.static_url, emoji.static_url
    );
    let animated = format!(
        "<img rel=\"emoji\" draggable=\"false\" width=\"16\" height=\"16\" \
         class=\"emojione\" alt=\":{SHORTCODE}:\" title=\":{SHORTCODE}:\" src=\"{}\">",
        emoji.original_url
    );
    assert_eq!(
        custom_emojified_display_name(&account, &emojis, false),
        format!("Alice &amp; {still} co")
    );
    assert_eq!(
        custom_emojified_display_name(&account, &emojis, true),
        format!("Alice &amp; {animated} co")
    );
    assert_eq!(
        account_bio_html(&state, &account, &emojis, false)
            .await
            .unwrap(),
        format!("<p>Hi {still}</p>")
    );

    let plain = mastodon::models::account::find(&pool, PLAIN_ACCOUNT_ID)
        .await
        .unwrap();
    let plain_emojis = account_custom_emojis(&state, &plain).await.unwrap();
    assert!(plain_emojis.is_empty());
    assert_eq!(
        custom_emojified_display_name(&plain, &plain_emojis, true),
        "Plain &amp; &lt;simple&gt;"
    );

    cleanup(&pool, &mut redis).await;
}
