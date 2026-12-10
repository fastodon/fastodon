use std::path::Path;

use chrono::{TimeZone, Utc};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::models::media_attachment::MediaAttachmentRow;
use mastodon::support::mastodon::cli::statuses::{self, Options};
use mastodon::support::paperclip::storage::Backend;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

const BASE: i64 = 130_000_000_000_000_000;
const LOCAL_ACCOUNT: i64 = BASE + 1;
const REMOTE_ACCOUNT: i64 = BASE + 2;
const FOLLOWED_ACCOUNT: i64 = BASE + 3;
const ORPHAN_CONVERSATION: i64 = BASE + 4;
const KEPT_CONVERSATION: i64 = BASE + 5;
const REMOVABLE_STATUS: i64 = BASE + 6;
const FOLLOWED_STATUS: i64 = BASE + 7;
const ORPHAN_MEDIA: i64 = BASE + 8;
const ATTACHED_MEDIA: i64 = BASE + 9;
const CONTINUED_STATUS: i64 = BASE + 10;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DROP TABLE IF EXISTS statuses_to_be_deleted")
        .execute(pool)
        .await;
    let _ = sqlx::query("DROP TABLE IF EXISTS conversations_to_be_deleted")
        .execute(pool)
        .await;
    let _ = sqlx::query("DROP INDEX IF EXISTS index_statuses_conversation_id")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id>$1")
        .bind(BASE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id>$1")
        .bind(BASE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id>$1")
        .bind(BASE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id=$1 AND target_account_id=$2")
        .bind(LOCAL_ACCOUNT)
        .bind(FOLLOWED_ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id>$1")
        .bind(BASE)
        .execute(pool)
        .await;
}

fn seed_files(
    row: &MediaAttachmentRow,
    paperclip: &mastodon::support::paperclip::attachment::Options,
) -> Vec<String> {
    let attachment = row.file_attachment();
    let mut styles = attachment.styles.keys().cloned().collect::<Vec<_>>();
    if !styles.iter().any(|style| style == "original") {
        styles.push("original".to_owned());
    }
    styles
        .into_iter()
        .filter_map(|style| attachment.path(paperclip, Some(&style)).unwrap())
        .inspect(|path| {
            std::fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
            std::fs::write(path, b"status cleanup media").unwrap();
        })
        .collect()
}

#[tokio::test]
async fn statuses_cli_removes_only_candidates_media_and_orphan_conversations() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    for (id, username, domain) in [
        (LOCAL_ACCOUNT, "cli-status-local", None),
        (
            REMOTE_ACCOUNT,
            "cli-status-remote",
            Some("remote.cli-status.example"),
        ),
        (
            FOLLOWED_ACCOUNT,
            "cli-status-followed",
            Some("followed.cli-status.example"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,created_at,updated_at) \
             VALUES ($1,$2,$3,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(LOCAL_ACCOUNT)
    .bind(FOLLOWED_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO conversations (id,created_at,updated_at) VALUES ($1,now(),now()),($2,now(),now())")
        .bind(ORPHAN_CONVERSATION)
        .bind(KEPT_CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();
    for (id, account_id, conversation_id, uri) in [
        (
            REMOVABLE_STATUS,
            REMOTE_ACCOUNT,
            None,
            "https://remote.cli-status.example/removable",
        ),
        (
            FOLLOWED_STATUS,
            FOLLOWED_ACCOUNT,
            Some(KEPT_CONVERSATION),
            "https://followed.cli-status.example/kept",
        ),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,conversation_id,local,uri,text,created_at,updated_at) \
             VALUES ($1,$2,$3,false,$4,'',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
        )
        .bind(id)
        .bind(account_id)
        .bind(conversation_id)
        .bind(uri)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, status_id, filename) in [
        (ORPHAN_MEDIA, None, "orphan.png"),
        (ATTACHED_MEDIA, Some(FOLLOWED_STATUS), "attached.png"),
    ] {
        sqlx::query(
            "INSERT INTO media_attachments \
             (id,status_id,account_id,remote_url,file_file_name,file_content_type,file_file_size,
              file_updated_at,created_at,updated_at) \
             VALUES ($1,$2,$3,'',$4,'image/png',20,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
        )
        .bind(id)
        .bind(status_id)
        .bind(REMOTE_ACCOUNT)
        .bind(filename)
        .execute(&pool)
        .await
        .unwrap();
    }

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
        directory.path().to_str().unwrap(),
    );
    let orphan = MediaAttachmentRow::find_by_id(&pool, ORPHAN_MEDIA)
        .await
        .unwrap()
        .unwrap();
    let attached = MediaAttachmentRow::find_by_id(&pool, ATTACHED_MEDIA)
        .await
        .unwrap()
        .unwrap();
    let orphan_files = seed_files(&orphan, &paperclip);
    let attached_files = seed_files(&attached, &paperclip);
    let backend = Backend::Filesystem;
    let storage = Storage {
        options: &paperclip,
        store: &backend,
    };
    let now = Utc.with_ymd_and_hms(2035, 1, 1, 0, 0, 0).unwrap();
    let options = Options::default();
    let first = statuses::remove_after(&pool, &mut redis, &storage, false, &options, now, BASE)
        .await
        .unwrap();
    assert_eq!((first.statuses_processed, first.statuses_removed), (1, 1));
    assert_eq!((first.media_processed, first.media_removed), (1, 1));
    assert_eq!(
        (first.conversations_processed, first.conversations_removed),
        (1, 1)
    );
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM statuses WHERE id=$1)")
            .bind(REMOVABLE_STATUS)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM statuses WHERE id=$1)")
            .bind(FOLLOWED_STATUS)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    assert!(orphan_files.iter().all(|path| !Path::new(path).exists()));
    assert!(attached_files.iter().all(|path| Path::new(path).exists()));

    let second = statuses::remove_after(
        &pool,
        &mut redis,
        &storage,
        false,
        &Options {
            clean_followed: true,
            ..options
        },
        now,
        BASE,
    )
    .await
    .unwrap();
    assert_eq!((second.statuses_processed, second.statuses_removed), (1, 1));
    assert_eq!((second.media_processed, second.media_removed), (1, 1));
    assert_eq!(
        (second.conversations_processed, second.conversations_removed),
        (1, 1)
    );
    assert!(attached_files.iter().all(|path| !Path::new(path).exists()));
    assert!(!sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM conversations WHERE id>$1)"
    )
    .bind(BASE)
    .fetch_one(&pool)
    .await
    .unwrap());

    sqlx::query(
        "INSERT INTO statuses (id,account_id,local,uri,text,created_at,updated_at) \
         VALUES ($1,$2,false,'https://remote.cli-status.example/continued','',now(),now())",
    )
    .bind(CONTINUED_STATUS)
    .bind(REMOTE_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("CREATE TABLE statuses_to_be_deleted (id bigint PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO statuses_to_be_deleted (id) VALUES ($1)")
        .bind(CONTINUED_STATUS)
        .execute(&pool)
        .await
        .unwrap();
    let continued = statuses::remove_after(
        &pool,
        &mut redis,
        &storage,
        false,
        &Options {
            continue_previous: true,
            skip_media_remove: true,
            ..options
        },
        now,
        BASE,
    )
    .await
    .unwrap();
    assert_eq!(
        (continued.statuses_processed, continued.statuses_removed),
        (1, 1)
    );
    assert!(!continued
        .messages
        .iter()
        .any(|message| message.starts_with("Extract the deletion target from statuses")));

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_statuses.json")).unwrap();
    assert_eq!(
        statuses::Error::InvalidBatchSize.to_string(),
        fixture["invalid_batch_size"]
    );
    cleanup(&pool).await;
}
