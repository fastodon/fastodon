use mastodon::error::AppError;
use mastodon::models::form::email_domain_block_batch::EmailDomainBlockBatch;
use mastodon::models::form::ip_block_batch::IpBlockBatch;
use mastodon::models::form::username_block_batch::UsernameBlockBatch;
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_673_023_001;
const EMAIL_ID: i64 = 9_673_023_011;
const EMAIL_CHILD_ID: i64 = 9_673_023_012;
const IP_ID: i64 = 9_673_023_021;
const USERNAME_ID: i64 = 9_673_023_031;

async fn cleanup(pool: &PgPool) {
    let ids = [EMAIL_ID, EMAIL_CHILD_ID, IP_ID, USERNAME_ID];
    let _ = sqlx::query("DELETE FROM admin_action_logs WHERE target_id=ANY($1)")
        .bind(&ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM email_domain_blocks WHERE id=ANY($1)")
        .bind(&[EMAIL_ID, EMAIL_CHILD_ID][..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM ip_blocks WHERE id=$1")
        .bind(IP_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM username_blocks WHERE id=$1")
        .bind(USERNAME_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn block_batches_authorize_delete_and_log_each_selected_record() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'block-batch-admin',now(),now())")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO email_domain_blocks (id,domain,parent_id,created_at,updated_at) VALUES ($1,'batch-parent.example',NULL,now(),now()),($2,'batch-child.example',$1,now(),now())")
        .bind(EMAIL_ID)
        .bind(EMAIL_CHILD_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO ip_blocks (id,ip,severity,comment,created_at,updated_at) VALUES ($1,'192.0.2.64/26',9999,'batch',now(),now())")
        .bind(IP_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO username_blocks (id,username,normalized_username,exact,allow_with_approval,created_at,updated_at) VALUES ($1,'BatchName','batchname',TRUE,FALSE,now(),now())")
        .bind(USERNAME_ID)
        .execute(&pool)
        .await
        .unwrap();

    let ip_batch = IpBlockBatch {
        action: Some("delete".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        ip_block_ids: vec![IP_ID],
    };
    assert!(matches!(
        ip_batch
            .save(&pool, &mut redis, |_| Err(AppError::Forbidden(
                "denied".to_owned()
            )))
            .await,
        Err(AppError::Forbidden(_))
    ));
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM ip_blocks WHERE id=$1)")
            .bind(IP_ID)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    ip_batch.save(&pool, &mut redis, |_| Ok(())).await.unwrap();
    EmailDomainBlockBatch {
        action: Some("delete".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        email_domain_block_ids: vec![EMAIL_ID],
    }
    .save(&pool, |_| Ok(()))
    .await
    .unwrap();
    UsernameBlockBatch {
        action: Some("delete".to_owned()),
        current_account_id: Some(ACCOUNT_ID),
        username_block_ids: vec![USERNAME_ID],
    }
    .save(&pool, |_| Ok(()))
    .await
    .unwrap();

    for (table, id) in [
        ("email_domain_blocks", EMAIL_ID),
        ("email_domain_blocks", EMAIL_CHILD_ID),
        ("ip_blocks", IP_ID),
        ("username_blocks", USERNAME_ID),
    ] {
        let exists: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS(SELECT 1 FROM {table} WHERE id=$1)"
        )))
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!exists);
    }
    let logs: Vec<(String, i64, String)> = sqlx::query_as("SELECT target_type,target_id,human_identifier FROM admin_action_logs WHERE target_id=ANY($1) ORDER BY target_type")
        .bind(&[EMAIL_ID, IP_ID, USERNAME_ID][..])
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(logs.len(), 3);
    assert!(logs.contains(&(
        "EmailDomainBlock".to_owned(),
        EMAIL_ID,
        "batch-parent.example".to_owned()
    )));
    assert!(logs.contains(&("IpBlock".to_owned(), IP_ID, "192.0.2.64/26".to_owned())));
    assert!(logs.contains(&(
        "UsernameBlock".to_owned(),
        USERNAME_ID,
        "BatchName".to_owned()
    )));
    cleanup(&pool).await;
}
