use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::bulk_import::{self, BulkImport, ImportType, State};
use sqlx::PgPool;

const ACCOUNT: i64 = 9_691_000_001;
const IMPORT: i64 = 9_691_100_001;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM bulk_imports WHERE account_id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn progress_counts_atomically_and_finishes_the_import_on_the_last_row() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'bulk-import',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bulk_imports (id,account_id,type,state,total_items,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,2,now(),now())",
    )
    .bind(IMPORT)
    .bind(ACCOUNT)
    .bind(ImportType::Following.as_i32())
    .bind(State::Scheduled.as_i32())
    .execute(&pool)
    .await
    .unwrap();

    let after_first = BulkImport::progress(&pool, IMPORT, true).await.unwrap();
    assert_eq!(after_first.processed_items, 1);
    assert_eq!(after_first.imported_items, 1);
    assert_eq!(after_first.failure_count(), 0);
    assert_eq!(after_first.state_enum(), Some(State::Scheduled));
    assert!(after_first.finished_at.is_none());
    assert!(!after_first.is_processing_complete());

    let after_second = BulkImport::progress(&pool, IMPORT, false).await.unwrap();
    assert_eq!(after_second.processed_items, 2);
    assert_eq!(after_second.imported_items, 1);
    assert_eq!(after_second.failure_count(), 1);
    assert_eq!(after_second.state_enum(), Some(State::Finished));
    assert!(after_second.finished_at.is_some());
    assert_eq!(after_second.import_type(), Some(ImportType::Following));

    assert!(bulk_import::validate(Some(0)).is_empty());
    assert_eq!(
        bulk_import::validate(None)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>(),
        ["Type can't be blank"]
    );

    cleanup(&pool).await;
}
