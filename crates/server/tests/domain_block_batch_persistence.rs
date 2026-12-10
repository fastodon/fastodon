use crate::support::jobs::stream_job_payloads;
use mastodon::models::domain_block::Severity;
use mastodon::models::form::domain_block_batch::{DomainBlockAttributes, DomainBlockBatch};
use serde_json::Value;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_673_024_001;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM domain_blocks WHERE domain IN ('existing.batch.example','new.batch.example','disabled.batch.example')",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let _ = sqlx::query(
        "DELETE FROM admin_action_logs WHERE target_type='DomainBlock' AND target_id=ANY($1)",
    )
    .bind(&ids)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE id=ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

fn attributes(enabled: bool, domain: &str) -> DomainBlockAttributes {
    DomainBlockAttributes {
        enabled,
        domain: domain.to_owned(),
        severity: Severity::Silence,
        reject_media: false,
        reject_reports: false,
        obfuscate: false,
        private_comment: None,
        public_comment: None,
    }
}

#[tokio::test]
async fn domain_block_batch_filters_skips_existing_creates_queues_and_logs() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'domain-batch-admin',now(),now())")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO domain_blocks (domain,severity,created_at,updated_at) VALUES ('existing.batch.example',0,now(),now())")
        .execute(&pool)
        .await
        .unwrap();
    DomainBlockBatch {
        action: Some("save".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        domain_blocks_attributes: vec![
            attributes(false, "disabled.batch.example"),
            attributes(true, "child.existing.batch.example"),
            attributes(true, " New.Batch.Example "),
        ],
    }
    .save(&pool, &mut redis, |_| Ok(()))
    .await
    .unwrap();

    let created_id: i64 =
        sqlx::query_scalar("SELECT id FROM domain_blocks WHERE domain='new.batch.example'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let unwanted: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM domain_blocks WHERE domain IN ('disabled.batch.example','child.existing.batch.example')")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(unwanted, 0);
    let logged: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM admin_action_logs WHERE account_id=$1 AND action='create' AND target_type='DomainBlock' AND target_id=$2 AND human_identifier='new.batch.example')")
        .bind(ACCOUNT_ID)
        .bind(created_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(logged);
    let jobs: Vec<String> = stream_job_payloads(&mut redis, "default").await;
    assert!(jobs
        .into_iter()
        .filter_map(|job| serde_json::from_str::<Value>(&job).ok())
        .any(|job| { job["class"] == "DomainBlockWorker" && job["args"][0] == created_id }));
    cleanup(&pool).await;
}
