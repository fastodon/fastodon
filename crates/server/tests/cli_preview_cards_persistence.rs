use chrono::{TimeZone, Utc};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::preview_card::{PreviewCard, CARD_COLUMNS};
use mastodon::support::mastodon::cli::preview_cards::{self, Options};
use mastodon::support::paperclip::storage::Backend;
use serde_json::Value;
use sqlx::PgPool;

const URL_PREFIX: &str = "https://cli.preview-cards.example/";

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM preview_cards WHERE url LIKE $1")
        .bind(format!("{URL_PREFIX}%"))
        .execute(pool)
        .await;
}

async fn insert(
    pool: &PgPool,
    name: &str,
    card_type: i32,
    size: Option<i32>,
    updated_at: chrono::DateTime<Utc>,
) -> PreviewCard {
    sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO preview_cards \
         (url,type,image_file_name,image_content_type,image_file_size,blurhash,created_at,updated_at) \
         VALUES ($1,$2,$3,'image/jpeg',$4,'hash',$5,$5) RETURNING {CARD_COLUMNS}"
    )))
    .bind(format!("{URL_PREFIX}{name}"))
    .bind(card_type)
    .bind(format!("{name}.jpg"))
    .bind(size)
    .bind(updated_at.naive_utc())
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn preview_cards_remove_matches_ruby_scope_output_and_attachment_effects() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let now = Utc.with_ymd_and_hms(2026, 8, 8, 12, 0, 0).unwrap();
    let old_link = insert(
        &pool,
        "old-link",
        0,
        Some(61_000),
        now - chrono::Days::new(400),
    )
    .await;
    let old_photo = insert(
        &pool,
        "old-photo",
        1,
        Some(61_000),
        now - chrono::Days::new(200),
    )
    .await;
    let recent = insert(
        &pool,
        "recent",
        1,
        Some(61_000),
        now - chrono::Days::new(10),
    )
    .await;
    let boundary = insert(
        &pool,
        "boundary",
        1,
        Some(61_000),
        now - chrono::Days::new(180),
    )
    .await;

    let directory = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        directory.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let paperclip = mastodon::config::paperclip::resolve(
        &env,
        RailsEnv::Test,
        &directory.path().to_string_lossy(),
    );
    let backend = Backend::new(&mastodon::config::paperclip::resolve_client(&env)).unwrap();
    let link_path = old_link
        .image_attachment()
        .path(&paperclip, None)
        .unwrap()
        .unwrap();
    std::fs::create_dir_all(std::path::Path::new(&link_path).parent().unwrap()).unwrap();
    std::fs::write(&link_path, b"image").unwrap();

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/cli_preview_cards.json")).unwrap();
    let dry_run = Options {
        dry_run: true,
        ..Options::default()
    };
    let summary = preview_cards::remove(&pool, &paperclip, &backend, &dry_run, now)
        .await
        .unwrap();
    assert_eq!(summary.processed, 2);
    assert_eq!(summary.bytes, 122_000);
    assert_eq!(
        format!("{}\n", preview_cards::message(&summary, &dry_run)),
        fixture["dry_run"].as_str().unwrap()
    );
    assert!(PreviewCard::find(&pool, old_link.id)
        .await
        .unwrap()
        .image_file_name
        .is_some());

    let days = Options {
        days: 365.0,
        ..Options::default()
    };
    let summary = preview_cards::remove(&pool, &paperclip, &backend, &days, now)
        .await
        .unwrap();
    assert_eq!(summary.processed, 1);
    assert_eq!(
        format!("{}\n", preview_cards::message(&summary, &days)),
        fixture["days"].as_str().unwrap()
    );
    sqlx::query(
        "UPDATE preview_cards SET image_file_name='old-link.jpg',image_content_type='image/jpeg',\
         image_file_size=61000,blurhash='hash',updated_at=$2 WHERE id=$1",
    )
    .bind(old_link.id)
    .bind((now - chrono::Days::new(400)).naive_utc())
    .execute(&pool)
    .await
    .unwrap();
    std::fs::create_dir_all(std::path::Path::new(&link_path).parent().unwrap()).unwrap();
    std::fs::write(&link_path, b"image").unwrap();

    let link = Options {
        link: true,
        ..Options::default()
    };
    let summary = preview_cards::remove(&pool, &paperclip, &backend, &link, now)
        .await
        .unwrap();
    assert_eq!(
        format!("{}\n", preview_cards::message(&summary, &link)),
        fixture["link"].as_str().unwrap()
    );
    let cleared = PreviewCard::find(&pool, old_link.id).await.unwrap();
    assert!(cleared.image_file_name.is_none());
    assert!(cleared.blurhash.is_none());
    assert!(!std::path::Path::new(&link_path).exists());
    assert!(PreviewCard::find(&pool, old_photo.id)
        .await
        .unwrap()
        .image_file_name
        .is_some());
    assert!(PreviewCard::find(&pool, recent.id)
        .await
        .unwrap()
        .image_file_name
        .is_some());
    assert!(PreviewCard::find(&pool, boundary.id)
        .await
        .unwrap()
        .image_file_name
        .is_some());

    assert!(matches!(
        preview_cards::validate(&Options {
            concurrency: 0,
            ..Options::default()
        }),
        Err(preview_cards::Error::InvalidConcurrency)
    ));
    cleanup(&pool).await;
}
