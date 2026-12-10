use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::models::backup::Backup;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::support::paperclip::storage::Backend;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_729_000_001;
const USER_ID: i64 = 9_729_000_002;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM backups WHERE user_id = $1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn a_backup_runs_the_required_user_and_paperclip_lifecycle() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    assert_eq!(
        Backup::create(&pool, USER_ID)
            .await
            .expect_err("missing user")
            .to_string(),
        "Validation failed: User must exist"
    );

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'backup-persistence', now(), now())",
    )
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .expect("account");
    sqlx::query(
        "INSERT INTO users (id, account_id, email, created_at, updated_at) \
         VALUES ($1, $2, 'backup-persistence@example.com', now(), now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .execute(&pool)
    .await
    .expect("user");

    let created = Backup::create(&pool, USER_ID).await.expect("backup");
    assert_eq!(created.user_id, Some(USER_ID));
    assert!(!created.processed);
    assert_eq!(
        created.user(&pool).await.expect("associated user").id,
        USER_ID
    );
    assert_eq!(
        Backup::for_user(&pool, USER_ID)
            .await
            .expect("user backups")
            .iter()
            .map(|backup| backup.id)
            .collect::<Vec<_>>(),
        [created.id]
    );

    sqlx::query(
        "UPDATE backups SET dump_file_name = 'archive.zip', \
         dump_content_type = 'application/zip', dump_file_size = 7, dump_updated_at = now() \
         WHERE id = $1",
    )
    .bind(created.id)
    .execute(&pool)
    .await
    .expect("attach dump");
    let attached = Backup::find(&pool, created.id)
        .await
        .expect("attached backup");
    let root = tempfile::tempdir().expect("root");
    let options = paperclip::resolve(&Env::new(), RailsEnv::Test, root.path().to_str().unwrap());
    let dump_path = attached
        .dump_attachment()
        .path(&options, Some("original"))
        .expect("dump path")
        .expect("present dump path");
    std::fs::create_dir_all(std::path::Path::new(&dump_path).parent().unwrap())
        .expect("dump directory");
    std::fs::write(&dump_path, b"archive").expect("dump file");

    let backend = Backend::Filesystem;
    let storage = Storage {
        options: &options,
        store: &backend,
    };
    attached.destroy(&pool, &storage).await.expect("destroy");
    assert!(Backup::find(&pool, attached.id).await.is_err());
    assert!(!std::path::Path::new(&dump_path).exists());

    cleanup(&pool).await;
}
