use std::fs::File;
use std::io::Read;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::support::mastodon::cli::emoji::{
    self, ExportOptions, ExportSummary, ImportOptions, ImportSummary, PurgeOptions,
};
use mastodon::support::paperclip::storage::Backend;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;
use tar::{Archive, Builder, Header};

const DOMAINS: [&str; 4] = [
    "blocked.cli-emoji.example",
    "sub.evil.cli-emoji.example",
    "silenced.cli-emoji.example",
    "safe.cli-emoji.example",
];

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query(
        "DELETE FROM custom_emojis WHERE shortcode ILIKE 'cli\\_emoji\\_%' ESCAPE '\\'",
    )
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM custom_emoji_categories WHERE name='CLI emoji category'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE domain LIKE '%.cli-emoji.example'")
        .execute(pool)
        .await;
}

fn append(builder: &mut Builder<GzEncoder<File>>, name: &str, bytes: &[u8]) {
    let mut header = Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, name, bytes).unwrap();
}

#[tokio::test]
async fn emoji_cli_matches_ruby_archive_storage_and_purge_behavior() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    let directory = tempfile::tempdir().unwrap();
    let archive_path = directory.path().join("import.tar.gz");
    let fixtures = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
        .join("crates/server/tests/fixtures/files");
    let png = std::fs::read(fixtures.join("600x400.png")).unwrap();
    let gif = std::fs::read(fixtures.join("attachment.gif")).unwrap();
    let file = File::create(&archive_path).unwrap();
    let mut builder = Builder::new(GzEncoder::new(file, Compression::default()));
    append(&mut builder, "nested/alpha.png", &png);
    append(&mut builder, "beta.gif", &gif);
    append(&mut builder, "bad-name.png", &png);
    append(&mut builder, "._shadow.png", &png);
    append(&mut builder, "ignored.webp", b"RIFF");
    builder.into_inner().unwrap().finish().unwrap();

    sqlx::query(
        "INSERT INTO custom_emojis (shortcode,domain,created_at,updated_at) \
         VALUES ('CLI_Emoji_Alpha',NULL,now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();

    let root = directory.path().join("storage");
    let paperclip = paperclip::resolve(&Env::new(), RailsEnv::Test, root.to_str().unwrap());
    let backend = Backend::Filesystem;
    let options = ImportOptions {
        prefix: Some("cli_emoji_".to_owned()),
        unlisted: true,
        category: Some("CLI emoji category".to_owned()),
        ..ImportOptions::default()
    };
    let first = {
        let storage = Storage {
            options: &paperclip,
            store: &backend,
        };
        emoji::import(&pool, &mut redis, &archive_path, &options, &storage)
            .await
            .unwrap()
    };
    assert_eq!(first.imported, 1);
    assert_eq!(first.skipped, 1);
    assert_eq!(first.failed.len(), 1);

    let overwritten = {
        let storage = Storage {
            options: &paperclip,
            store: &backend,
        };
        emoji::import(
            &pool,
            &mut redis,
            &archive_path,
            &ImportOptions {
                overwrite: true,
                ..options.clone()
            },
            &storage,
        )
        .await
        .unwrap()
    };
    assert_eq!(overwritten.imported, 2);
    assert_eq!(overwritten.skipped, 0);
    assert_eq!(overwritten.failed.len(), 1);
    let rows: Vec<(String, Option<String>, bool, Option<String>)> = sqlx::query_as(
        "SELECT custom_emojis.shortcode,custom_emojis.image_content_type,\
         custom_emojis.visible_in_picker,custom_emoji_categories.name \
         FROM custom_emojis LEFT JOIN custom_emoji_categories \
         ON custom_emoji_categories.id=custom_emojis.category_id \
         WHERE custom_emojis.shortcode ILIKE 'cli\\_emoji\\_%' ESCAPE '\\' \
         AND custom_emojis.domain IS NULL ORDER BY custom_emojis.shortcode",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "CLI_Emoji_Alpha");
    assert_eq!(rows[0].1.as_deref(), Some("image/png"));
    assert!(!rows[0].2);
    assert_eq!(rows[0].3.as_deref(), Some("CLI emoji category"));
    assert_eq!(rows[1].1.as_deref(), Some("image/gif"));

    let export_directory = directory.path().join("export");
    std::fs::create_dir(&export_directory).unwrap();
    let exported = emoji::export(
        &pool,
        &export_directory,
        &ExportOptions {
            category: Some("CLI emoji category".to_owned()),
            overwrite: false,
        },
        &paperclip,
        &backend,
    )
    .await
    .unwrap();
    assert_eq!(exported.exported, 2);
    let mut archive = Archive::new(GzDecoder::new(
        File::open(emoji::export_path(&export_directory)).unwrap(),
    ));
    let mut exported_entries = Vec::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().into_owned();
        let mode = entry.header().mode().unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        exported_entries.push((name, mode, bytes));
    }
    assert_eq!(exported_entries.len(), 2);
    assert_eq!(exported_entries[0].1, 0o644);
    assert!(exported_entries
        .iter()
        .any(|entry| entry.0 == "CLI_Emoji_Alpha.png" && entry.2 == png));
    assert!(exported_entries
        .iter()
        .any(|entry| entry.0 == "cli_emoji_beta.gif" && entry.2 == gif));
    assert!(matches!(
        emoji::export(
            &pool,
            &export_directory,
            &ExportOptions {
                category: Some("CLI emoji category".to_owned()),
                overwrite: false
            },
            &paperclip,
            &backend
        )
        .await,
        Err(emoji::Error::ArchiveExists)
    ));
    drop(archive);
    let replaced = emoji::export(
        &pool,
        &export_directory,
        &ExportOptions {
            category: Some("CLI emoji category".to_owned()),
            overwrite: true,
        },
        &paperclip,
        &backend,
    )
    .await
    .unwrap();
    assert_eq!(replaced.exported, 2);
    let empty_directory = directory.path().join("empty-export");
    std::fs::create_dir(&empty_directory).unwrap();
    assert!(matches!(
        emoji::export(
            &pool,
            &empty_directory,
            &ExportOptions {
                category: Some("Missing CLI emoji category".to_owned()),
                overwrite: false
            },
            &paperclip,
            &backend
        )
        .await,
        Err(emoji::Error::CategoryNotFound(name)) if name == "Missing CLI emoji category"
    ));

    for (shortcode, domain) in DOMAINS.iter().enumerate() {
        sqlx::query(
            "INSERT INTO custom_emojis (shortcode,domain,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(format!("cli_emoji_remote_{shortcode}"))
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (domain, severity) in [
        ("blocked.cli-emoji.example", 1_i32),
        ("evil.cli-emoji.example", 1_i32),
        ("silenced.cli-emoji.example", 0_i32),
    ] {
        sqlx::query(
            "INSERT INTO domain_blocks (domain,severity,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(domain)
        .bind(severity)
        .execute(&pool)
        .await
        .unwrap();
    }
    {
        let storage = Storage {
            options: &paperclip,
            store: &backend,
        };
        emoji::purge(
            &pool,
            &mut redis,
            PurgeOptions {
                suspended_only: true,
                ..PurgeOptions::default()
            },
            &storage,
        )
        .await
        .unwrap();
    }
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT domain FROM custom_emojis WHERE shortcode LIKE 'cli_emoji_remote_%' ORDER BY domain",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        remaining,
        ["safe.cli-emoji.example", "silenced.cli-emoji.example"]
    );
    {
        let storage = Storage {
            options: &paperclip,
            store: &backend,
        };
        emoji::purge(
            &pool,
            &mut redis,
            PurgeOptions {
                remote_only: true,
                ..PurgeOptions::default()
            },
            &storage,
        )
        .await
        .unwrap();
    }
    let local_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM custom_emojis WHERE shortcode ILIKE 'cli\\_emoji\\_%' ESCAPE '\\'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(local_count, 2);

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_emoji.json")).unwrap();
    assert_eq!(
        emoji::import_output(&ImportSummary {
            imported: 0,
            skipped: 1,
            failed: vec![("Beta.gif".to_owned(), "invalid image".to_owned())]
        }),
        fixture["import"]
    );
    assert_eq!(
        emoji::export_output(&ExportSummary {
            exported: 1,
            entries: vec!["party".to_owned()]
        }),
        fixture["export"]
    );
    assert_eq!(
        emoji::Error::ArchiveExists.to_string(),
        fixture["archive_exists"]
    );
    assert_eq!("OK\n", fixture["purge"]);

    {
        let storage = Storage {
            options: &paperclip,
            store: &backend,
        };
        emoji::purge(&pool, &mut redis, PurgeOptions::default(), &storage)
            .await
            .unwrap();
    }
    cleanup(&pool).await;
}
