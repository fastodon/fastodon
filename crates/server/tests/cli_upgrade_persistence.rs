use std::path::Path;

use mastodon::config::env::{Env, RailsEnv};
use mastodon::models::account::AccountRow;
use mastodon::models::custom_emoji::CustomEmojiRow;
use mastodon::models::media_attachment::MediaAttachmentRow;
use mastodon::models::preview_card::PreviewCard;
use mastodon::support::mastodon::cli::upgrade::{self, Options};
use mastodon::support::paperclip::attachment::Attachment;
use mastodon::support::paperclip::storage::Backend;
use serde_json::Value;
use sqlx::PgPool;

const BASE: i64 = 9_846_400_000;
const ACCOUNT: i64 = BASE + 1;
const EMOJI_REMOTE: i64 = BASE + 2;
const EMOJI_LOCAL: i64 = BASE + 3;
const EMOJI_FAILURE: i64 = BASE + 4;
const MEDIA: i64 = BASE + 5;
const CARD: i64 = BASE + 6;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id=$1")
        .bind(CARD)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id=$1")
        .bind(MEDIA)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE id>=$1 AND id<=$2")
        .bind(EMOJI_REMOTE)
        .bind(EMOJI_FAILURE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

fn all_styles(attachment: &Attachment) -> Vec<String> {
    let mut styles = attachment.styles.keys().cloned().collect::<Vec<_>>();
    if !styles.iter().any(|style| style == "original") {
        styles.push("original".to_owned());
    }
    styles
}

fn upgraded(attachment: &Attachment) -> Attachment {
    let mut upgraded = attachment.clone();
    upgraded.storage_schema_version = upgrade::CURRENT_STORAGE_SCHEMA_VERSION;
    upgraded
}

fn seed_files(
    attachment: &Attachment,
    paperclip: &mastodon::support::paperclip::attachment::Options,
) -> Vec<(String, String, Vec<u8>)> {
    let upgraded = upgraded(attachment);
    all_styles(attachment)
        .into_iter()
        .map(|style| {
            let previous = attachment.path(paperclip, Some(&style)).unwrap().unwrap();
            let next = upgraded.path(paperclip, Some(&style)).unwrap().unwrap();
            let bytes = format!("{}:{style}", attachment.name).into_bytes();
            std::fs::create_dir_all(Path::new(&previous).parent().unwrap()).unwrap();
            std::fs::write(&previous, &bytes).unwrap();
            (previous, next, bytes)
        })
        .collect()
}

#[tokio::test]
async fn upgrade_cli_moves_every_attachment_atomically_and_matches_ruby_output() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts \
         (id,username,domain,avatar_file_name,avatar_content_type,avatar_storage_schema_version,\
          avatar_updated_at,header_file_name,header_content_type,header_storage_schema_version,\
          header_updated_at,created_at,updated_at) \
         VALUES ($1,'cli-upgrade-account','remote.cli-upgrade.example','avatar.png','image/png',0,\
          now(),'header.png','image/png',0,now(),now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    for (id, shortcode, domain) in [
        (
            EMOJI_REMOTE,
            "cli_upgrade_remote",
            Some("remote.cli-upgrade.example"),
        ),
        (EMOJI_LOCAL, "cli_upgrade_local", None),
        (
            EMOJI_FAILURE,
            "cli_upgrade_failure",
            Some("failure.cli-upgrade.example"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO custom_emojis \
             (id,shortcode,domain,image_file_name,image_content_type,image_file_size,\
              image_storage_schema_version,image_updated_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,'image/png',100,0,now(),now(),now())",
        )
        .bind(id)
        .bind(shortcode)
        .bind(domain)
        .bind(format!("{shortcode}.png"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO media_attachments \
         (id,remote_url,file_file_name,file_content_type,file_file_size,file_storage_schema_version,\
          file_updated_at,thumbnail_file_name,thumbnail_content_type,thumbnail_file_size,\
          thumbnail_storage_schema_version,thumbnail_updated_at,created_at,updated_at) \
         VALUES ($1,'https://remote.cli-upgrade.example/media','media.png','image/png',100,0,now(),\
          'thumb.png','image/png',100,0,now(),now(),now())",
    )
    .bind(MEDIA)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards \
         (id,url,type,image_file_name,image_content_type,image_file_size,\
          image_storage_schema_version,image_updated_at,created_at,updated_at) \
         VALUES ($1,'https://cli-upgrade.example/card',0,'card.png','image/png',100,0,now(),now(),now())",
    )
    .bind(CARD)
    .execute(&pool)
    .await
    .unwrap();

    let directory = tempfile::tempdir().unwrap();
    let env: Env = [(
        "PAPERCLIP_ROOT_PATH".to_owned(),
        directory.path().to_string_lossy().into_owned(),
    )]
    .into_iter()
    .collect();
    let root = env["PAPERCLIP_ROOT_PATH"].clone();
    let paperclip = mastodon::config::paperclip::resolve(&env, RailsEnv::Test, &root);
    let backend = Backend::Filesystem;
    let account = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM accounts WHERE id=$1",
        mastodon::models::account::COLUMNS
    )))
    .bind(ACCOUNT)
    .fetch_one(&pool)
    .await
    .unwrap();
    let remote = CustomEmojiRow::find(&pool, EMOJI_REMOTE).await.unwrap();
    let local = CustomEmojiRow::find(&pool, EMOJI_LOCAL).await.unwrap();
    let failure = CustomEmojiRow::find(&pool, EMOJI_FAILURE).await.unwrap();
    let media = MediaAttachmentRow::find_by_id(&pool, MEDIA)
        .await
        .unwrap()
        .unwrap();
    let card = PreviewCard::find(&pool, CARD).await.unwrap();
    let mut successful = Vec::new();
    for attachment in [
        account.avatar_attachment(),
        account.header_attachment(),
        remote.image_attachment(),
        local.image_attachment(),
        media.file_attachment(),
        media.thumbnail_attachment(),
        card.image_attachment(),
    ] {
        successful.extend(seed_files(&attachment, &paperclip));
    }
    let failed_paths = seed_files(&failure.image_attachment(), &paperclip);
    let failed_original = failed_paths
        .iter()
        .find(|(previous, _, _)| previous.contains("/original/"))
        .unwrap();
    let obstacle = Path::new(&failed_original.1).parent().unwrap();
    std::fs::create_dir_all(obstacle.parent().unwrap()).unwrap();
    std::fs::write(obstacle, b"obstacle").unwrap();

    let dry = upgrade::storage_schema_after(
        &pool,
        &paperclip,
        &backend,
        &Options {
            dry_run: true,
            verbose: false,
        },
        BASE,
    )
    .await
    .unwrap();
    assert_eq!(dry.records, 6);
    assert!(successful.iter().all(|(previous, next, _)| {
        Path::new(previous).exists() && (previous == next || !Path::new(next).exists())
    }));
    let versions_before: Vec<Option<i32>> = sqlx::query_scalar(
        "SELECT image_storage_schema_version FROM custom_emojis \
         WHERE id>=$1 AND id<=$2 ORDER BY id",
    )
    .bind(EMOJI_REMOTE)
    .bind(EMOJI_FAILURE)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(versions_before, [Some(0), Some(0), Some(0)]);

    let summary = upgrade::storage_schema_after(
        &pool,
        &paperclip,
        &backend,
        &Options {
            dry_run: false,
            verbose: true,
        },
        BASE,
    )
    .await
    .unwrap();
    assert_eq!(summary.records, 5);
    assert!(summary
        .messages
        .iter()
        .any(|message| message.starts_with("Error processing ")));
    for (previous, next, bytes) in &successful {
        assert!(!Path::new(previous).exists() || previous == next);
        assert_eq!(std::fs::read(next).unwrap(), *bytes);
    }
    for (previous, next, bytes) in &failed_paths {
        assert_eq!(std::fs::read(previous).unwrap(), *bytes);
        assert!(!Path::new(next).is_file());
    }
    let versions_after: Vec<Option<i32>> = sqlx::query_scalar(
        "SELECT image_storage_schema_version FROM custom_emojis \
         WHERE id>=$1 AND id<=$2 ORDER BY id",
    )
    .bind(EMOJI_REMOTE)
    .bind(EMOJI_FAILURE)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(versions_after, [Some(1), Some(1), Some(0)]);
    let account_versions: (Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT avatar_storage_schema_version,header_storage_schema_version \
         FROM accounts WHERE id=$1",
    )
    .bind(ACCOUNT)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(account_versions, (Some(1), Some(1)));
    let media_versions: (Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT file_storage_schema_version,thumbnail_storage_schema_version \
         FROM media_attachments WHERE id=$1",
    )
    .bind(MEDIA)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(media_versions, (Some(1), Some(1)));
    let card_version: Option<i32> =
        sqlx::query_scalar("SELECT image_storage_schema_version FROM preview_cards WHERE id=$1")
            .bind(CARD)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(card_version, Some(1));
    assert_eq!(
        upgrade::storage_schema_after(&pool, &paperclip, &backend, &Options::default(), BASE)
            .await
            .unwrap()
            .records,
        0
    );

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_upgrade.json")).unwrap();
    assert_eq!(
        format!(
            "{}\n",
            upgrade::message(&upgrade::Summary::default(), false)
        ),
        fixture["default"]
    );
    assert_eq!(
        format!("{}\n", upgrade::message(&upgrade::Summary::default(), true)),
        fixture["dry_run"]
    );
    cleanup(&pool).await;
}
