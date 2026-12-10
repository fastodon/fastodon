use std::path::Path;

use chrono::{TimeZone, Utc};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::models::account::{AccountRow, COLUMNS as ACCOUNT_COLUMNS};
use mastodon::models::media_attachment::MediaAttachmentRow;
use mastodon::support::mastodon::cli::media::{
    self, OrphanOptions, RefreshOptions, RefreshSummary, RemoveOptions, RemoveSummary, UsageRow,
};
use mastodon::support::paperclip::attachment::Attachment;
use mastodon::support::paperclip::storage::Backend;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

const BASE: i64 = 130_100_000_000_000_000;
const LOCAL_ACCOUNT: i64 = BASE + 1;
const REMOTE_ACCOUNT: i64 = BASE + 2;
const FOLLOWED_ACCOUNT: i64 = BASE + 3;
const REMOTE_STATUS: i64 = BASE + 11;
const INTERACTED_STATUS: i64 = BASE + 12;
const REMOVABLE_MEDIA: i64 = BASE + 21;
const INTERACTED_MEDIA: i64 = BASE + 22;
const PROVIDER: i64 = BASE + 31;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM preview_card_providers WHERE id=$1")
        .bind(PROVIDER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM favourites WHERE status_id>$1 AND status_id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id>$1 AND id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id>$1 AND id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id>$1 AND account_id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id>$1 AND id<$2")
        .bind(BASE)
        .bind(BASE + 100)
        .execute(pool)
        .await;
}

fn write_attachment(
    attachment: &Attachment,
    paperclip: &mastodon::support::paperclip::attachment::Options,
    bytes: &[u8],
) -> String {
    let path = attachment
        .path(paperclip, Some("original"))
        .unwrap()
        .unwrap();
    std::fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn media_text_matches_the_ruby_oracle() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_media.json");
    let oracle: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let conflict = media::validate_remove(&RemoveOptions {
        prune_profiles: true,
        remove_headers: true,
        ..RemoveOptions::default()
    })
    .unwrap_err();
    let include_follows = media::validate_remove(&RemoveOptions {
        include_follows: true,
        ..RemoveOptions::default()
    })
    .unwrap_err();
    assert_eq!(conflict.to_string(), oracle["conflict"]);
    assert_eq!(include_follows.to_string(), oracle["include_follows"]);
    assert_eq!(
        media::remove_output(
            &RemoveSummary {
                removed: 3,
                bytes: 1536,
                ..RemoveSummary::default()
            },
            true
        ),
        oracle["remove_attachments"]
    );
    assert_eq!(
        media::remove_output(
            &RemoveSummary {
                visited: 4,
                bytes: 2048,
                profile_mode: true,
                ..RemoveSummary::default()
            },
            true
        ),
        oracle["remove_profiles"]
    );
    assert_eq!(
        media::refresh_output(
            &RefreshSummary {
                downloaded: 5,
                bytes: 3072,
                ..RefreshSummary::default()
            },
            true
        ),
        oracle["refresh"]
    );
    assert_eq!(
        media::usage_output(&[
            UsageRow {
                label: "Attachments",
                total: 1536,
                local: Some(1024),
            },
            UsageRow {
                label: "Custom Emoji",
                total: 2048,
                local: None,
            },
        ]),
        oracle["usage"]
    );
}

#[tokio::test]
async fn media_commands_select_mutate_scan_measure_refresh_and_lookup() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    let baseline = media::usage(&pool).await.unwrap();
    for (id, username, domain, uri, url, avatar, header) in [
        (LOCAL_ACCOUNT, "cli-media-local", None, "", "", None, None),
        (
            REMOTE_ACCOUNT,
            "cli-media-remote",
            Some("remote.cli-media.example"),
            "https://remote.cli-media.example/users/remote",
            "https://remote.cli-media.example/@remote",
            Some("avatar.png"),
            Some("header.png"),
        ),
        (
            FOLLOWED_ACCOUNT,
            "cli-media-followed",
            Some("followed.cli-media.example"),
            "https://followed.cli-media.example/users/followed",
            "https://followed.cli-media.example/@followed",
            Some("followed-avatar.png"),
            Some("followed-header.png"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts
             (id,username,domain,uri,url,avatar_file_name,avatar_content_type,avatar_file_size,
              avatar_updated_at,header_file_name,header_content_type,header_file_size,
              header_updated_at,last_webfingered_at,created_at,updated_at)
             VALUES ($1,$2,$3,NULLIF($4, ''),$5,$6,'image/png',CASE WHEN $6::text IS NULL THEN NULL ELSE 20 END,
              TIMESTAMP '2020-01-01',$7,'image/png',CASE WHEN $7::text IS NULL THEN NULL ELSE 30 END,
              TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(uri)
        .bind(url)
        .bind(avatar)
        .bind(header)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at)
         VALUES ($1,$2,now(),now())",
    )
    .bind(LOCAL_ACCOUNT)
    .bind(FOLLOWED_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    for (id, uri, url) in [
        (
            REMOTE_STATUS,
            "https://remote.cli-media.example/statuses/remove",
            "https://remote.cli-media.example/@remote/remove",
        ),
        (
            INTERACTED_STATUS,
            "https://remote.cli-media.example/statuses/keep",
            "https://remote.cli-media.example/@remote/keep",
        ),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id,account_id,local,uri,url,text,created_at,updated_at)
             VALUES ($1,$2,false,$3,$4,'',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
        )
        .bind(id)
        .bind(REMOTE_ACCOUNT)
        .bind(uri)
        .bind(url)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, status, name, file_size, thumb_size) in [
        (REMOVABLE_MEDIA, REMOTE_STATUS, "remove.png", 11, 5),
        (INTERACTED_MEDIA, INTERACTED_STATUS, "keep.png", 17, 7),
    ] {
        sqlx::query(
            "INSERT INTO media_attachments
             (id,status_id,account_id,remote_url,file_file_name,file_content_type,file_file_size,
              file_updated_at,thumbnail_file_name,thumbnail_content_type,thumbnail_file_size,
              thumbnail_updated_at,created_at,updated_at)
             VALUES ($1,$2,$3,$4,$5,'image/png',$6,TIMESTAMP '2020-01-01',$5,'image/png',$7,
              TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
        )
        .bind(id)
        .bind(status)
        .bind(REMOTE_ACCOUNT)
        .bind(format!("https://remote.cli-media.example/media/{name}"))
        .bind(name)
        .bind(file_size)
        .bind(thumb_size)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) VALUES ($1,$2,now(),now())",
    )
    .bind(LOCAL_ACCOUNT)
    .bind(INTERACTED_STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_card_providers
         (id,domain,icon_file_name,icon_content_type,icon_file_size,icon_updated_at,created_at,updated_at)
         VALUES ($1,'provider.cli-media.example','provider.png','image/png',13,
          TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
    )
    .bind(PROVIDER)
    .execute(&pool)
    .await
    .unwrap();

    let directory = tempfile::tempdir().unwrap();
    let env: Env = [
        (
            "PAPERCLIP_ROOT_PATH".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ),
        ("LOCAL_DOMAIN".to_owned(), "cli-media.local".to_owned()),
    ]
    .into_iter()
    .collect();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(&env, RailsEnv::Test);
    let paperclip = renderer.paperclip.clone();
    let backend = Backend::Filesystem;
    let removable = MediaAttachmentRow::find_by_id(&pool, REMOVABLE_MEDIA)
        .await
        .unwrap()
        .unwrap();
    let interacted = MediaAttachmentRow::find_by_id(&pool, INTERACTED_MEDIA)
        .await
        .unwrap()
        .unwrap();
    let removable_file = write_attachment(&removable.file_attachment(), &paperclip, b"remove file");
    let removable_thumbnail = write_attachment(
        &removable.thumbnail_attachment(),
        &paperclip,
        b"remove thumb",
    );
    let interacted_file = write_attachment(&interacted.file_attachment(), &paperclip, b"keep file");
    write_attachment(
        &interacted.thumbnail_attachment(),
        &paperclip,
        b"keep thumb",
    );
    let account = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id=$1"
    )))
    .bind(REMOTE_ACCOUNT)
    .fetch_one(&pool)
    .await
    .unwrap();
    let avatar_file = write_attachment(&account.avatar_attachment(), &paperclip, b"avatar");
    let header_file = write_attachment(&account.header_attachment(), &paperclip, b"header");
    let provider =
        sqlx::query_as::<_, mastodon::models::preview_card_provider::PreviewCardProvider>(
            sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM preview_card_providers WHERE id=$1",
                mastodon::models::preview_card_provider::COLUMNS
            )),
        )
        .bind(PROVIDER)
        .fetch_one(&pool)
        .await
        .unwrap();
    let provider_file = write_attachment(&provider.icon_attachment(), &paperclip, b"provider icon");

    let measured = media::usage(&pool).await.unwrap();
    assert_eq!(measured[0].total - baseline[0].total, 40);
    assert_eq!(measured[2].total - baseline[2].total, 40);
    assert_eq!(measured[3].total - baseline[3].total, 60);

    let now = Utc.with_ymd_and_hms(2035, 1, 1, 0, 0, 0).unwrap();
    let refreshed = media::refresh(
        &pool,
        &paperclip,
        &backend,
        None,
        &media::Downloader {
            environment: &mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test)
                .unwrap(),
            binaries: &mastodon::models::media_attachment::Binaries::resolve(&env),
        },
        &RefreshOptions {
            status: Some(REMOTE_STATUS),
            force: true,
            dry_run: true,
            ..RefreshOptions::default()
        },
        now,
    )
    .await
    .unwrap();
    assert_eq!(
        (refreshed.visited, refreshed.downloaded, refreshed.bytes),
        (1, 1, 16)
    );

    let remove_options = RemoveOptions {
        days: 7.0,
        keep_interacted: true,
        dry_run: true,
        concurrency: 2,
        ..RemoveOptions::default()
    };
    let dry = media::remove(&pool, &paperclip, &backend, None, &remove_options, now)
        .await
        .unwrap();
    assert_eq!((dry.visited, dry.removed, dry.bytes), (1, 1, 16));
    assert!(Path::new(&removable_file).exists());
    mastodon::config::cache::write(
        &mut redis,
        &format!("v3:statuses/{REMOTE_STATUS}"),
        &serde_json::json!({"cached": true}),
    )
    .await
    .unwrap();
    let actual = media::remove(
        &pool,
        &paperclip,
        &backend,
        Some(&redis),
        &RemoveOptions {
            dry_run: false,
            ..remove_options
        },
        now,
    )
    .await
    .unwrap();
    assert!(actual.errors.is_empty());
    assert!(
        mastodon::config::cache::read(&mut redis, &format!("v3:statuses/{REMOTE_STATUS}"))
            .await
            .unwrap()
            .is_none()
    );
    assert!(!Path::new(&removable_file).exists());
    assert!(!Path::new(&removable_thumbnail).exists());
    assert!(Path::new(&interacted_file).exists());
    let cleared: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT file_file_name,thumbnail_file_name FROM media_attachments WHERE id=$1",
    )
    .bind(REMOVABLE_MEDIA)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cleared, (None, None));

    let profile_options = RemoveOptions {
        days: 7.0,
        prune_profiles: true,
        dry_run: true,
        concurrency: 2,
        ..RemoveOptions::default()
    };
    let profiles = media::remove(&pool, &paperclip, &backend, None, &profile_options, now)
        .await
        .unwrap();
    assert_eq!(
        (profiles.visited, profiles.removed, profiles.bytes),
        (2, 1, 50)
    );
    media::remove(
        &pool,
        &paperclip,
        &backend,
        Some(&redis),
        &RemoveOptions {
            dry_run: false,
            ..profile_options
        },
        now,
    )
    .await
    .unwrap();
    assert!(!Path::new(&avatar_file).exists());
    assert!(!Path::new(&header_file).exists());
    let followed_media: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT avatar_file_name,header_file_name FROM accounts WHERE id=$1")
            .bind(FOLLOWED_ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        followed_media,
        (
            Some("followed-avatar.png".to_owned()),
            Some("followed-header.png".to_owned())
        )
    );

    let orphan = Path::new(&interacted_file).with_file_name("orphan.png");
    std::fs::write(&orphan, b"orphan bytes").unwrap();
    let unknown = directory.path().join("unknown.bin");
    std::fs::write(&unknown, b"unknown").unwrap();
    let scan = media::remove_orphans(
        &pool,
        &paperclip,
        &backend,
        &OrphanOptions {
            dry_run: true,
            ..OrphanOptions::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((scan.removed, scan.bytes), (1, 12));
    assert_eq!(scan.messages.len(), 2);
    assert!(orphan.exists());
    let removed = media::remove_orphans(&pool, &paperclip, &backend, &OrphanOptions::default())
        .await
        .unwrap();
    assert_eq!(removed.removed, 1);
    assert!(!orphan.exists());

    let key = Path::new(&interacted_file)
        .strip_prefix(directory.path())
        .unwrap()
        .to_string_lossy();
    assert_eq!(
        media::lookup(&pool, &renderer, &format!("https://media.example/{key}"))
            .await
            .unwrap(),
        "https://remote.cli-media.example/@remote/keep"
    );
    let account_key = account
        .avatar_attachment()
        .path(&paperclip, Some("original"))
        .unwrap()
        .unwrap();
    let account_key = Path::new(&account_key)
        .strip_prefix(directory.path())
        .unwrap()
        .to_string_lossy();
    assert_eq!(
        media::lookup(
            &pool,
            &renderer,
            &format!("https://media.example/{account_key}")
        )
        .await
        .unwrap(),
        "https://remote.cli-media.example/@remote"
    );
    assert_eq!(
        media::lookup(&pool, &renderer, "https://media.example/not-media")
            .await
            .unwrap_err()
            .to_string(),
        "Not a media URL"
    );
    assert_eq!(
        media::lookup(&pool, &renderer, "http://[")
            .await
            .unwrap_err()
            .to_string(),
        oracle_string("invalid_url")
    );
    let provider_key = Path::new(&provider_file)
        .strip_prefix(directory.path())
        .unwrap()
        .to_string_lossy();
    assert_eq!(
        media::lookup(
            &pool,
            &renderer,
            &format!("https://media.example/{provider_key}")
        )
        .await
        .unwrap_err()
        .to_string(),
        "No public URL for this type of record"
    );
    let no_source = media::refresh(
        &pool,
        &paperclip,
        &backend,
        None,
        &media::Downloader {
            environment: &mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test)
                .unwrap(),
            binaries: &mastodon::models::media_attachment::Binaries::resolve(&env),
        },
        &RefreshOptions {
            dry_run: true,
            ..RefreshOptions::default()
        },
        now,
    )
    .await
    .unwrap_err();
    assert_eq!(no_source.to_string(), oracle_string("no_refresh_source"));
    cleanup(&pool).await;
}

fn oracle_string(key: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_media.json");
    let oracle: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    oracle[key].as_str().unwrap().to_owned()
}
