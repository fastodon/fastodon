use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mastodon::error::AppError;
use mastodon::models::trends::{status_batch, status_filter, tag_batch, tag_filter};
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_699_820_001;
const STATUS_ALLOWED: i64 = 9_699_820_002;
const STATUS_BLOCKED: i64 = 9_699_820_003;
const TAG_APPROVED: i64 = 9_699_820_004;
const TAG_REJECTED: i64 = 9_699_820_005;
const TAG_PENDING: i64 = 9_699_820_006;

async fn connect_redis() -> Option<redis::aio::ConnectionManager> {
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(redis_url).ok()?;
    tokio::time::timeout(
        Duration::from_secs(2),
        redis::aio::ConnectionManager::new(client),
    )
    .await
    .ok()?
    .ok()
}

async fn cleanup(pool: &PgPool) {
    let status_ids = [STATUS_ALLOWED, STATUS_BLOCKED];
    let tag_ids = [TAG_APPROVED, TAG_REJECTED, TAG_PENDING];
    let _ = sqlx::query("DELETE FROM status_trends WHERE status_id=ANY($1)")
        .bind(&status_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tag_trends WHERE tag_id=ANY($1)")
        .bind(&tag_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&status_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id=ANY($1)")
        .bind(&tag_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn trends_batches_and_filters_enforce_review_actions_and_query_semantics() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = connect_redis().await else {
        return;
    };
    let accounts_index = mastodon::app::chewy::Index::Accounts.queue_key();
    let _: usize = redis.del(&accounts_index).await.unwrap();
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'trend-review',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,language,created_at,updated_at) \
         VALUES ($1,$3,'','en',now(),now()),($2,$3,'','zh',now(),now())",
    )
    .bind(STATUS_ALLOWED)
    .bind(STATUS_BLOCKED)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO status_trends (status_id,account_id,allowed,language,rank,score) \
         VALUES ($1,$3,TRUE,'en',0,2.0),($2,$3,FALSE,'zh',0,8.0)",
    )
    .bind(STATUS_ALLOWED)
    .bind(STATUS_BLOCKED)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    let mut params = HashMap::from([
        ("trending".to_owned(), "allowed".to_owned()),
        ("page".to_owned(), "4".to_owned()),
        ("locale".to_owned(), " ".to_owned()),
    ]);
    let rows = status_filter::results(&pool, &params).await.unwrap();
    assert!(rows.iter().any(|row| row.id == STATUS_ALLOWED));
    assert!(!rows.iter().any(|row| row.id == STATUS_BLOCKED));
    params = HashMap::from([("locale".to_owned(), "zh".to_owned())]);
    let rows = status_filter::results(&pool, &params).await.unwrap();
    assert!(rows.iter().any(|row| row.id == STATUS_BLOCKED));
    assert!(!rows.iter().any(|row| row.id == STATUS_ALLOWED));
    let rows = status_filter::results(&pool, &HashMap::new())
        .await
        .unwrap();
    assert!(
        rows.iter().position(|row| row.id == STATUS_BLOCKED)
            < rows.iter().position(|row| row.id == STATUS_ALLOWED)
    );
    assert!(matches!(
        status_filter::results(
            &pool,
            &HashMap::from([("missing".to_owned(), "yes".to_owned())])
        )
        .await,
        Err(status_filter::Error::UnknownFilter(key)) if key == "missing"
    ));

    let status_authorizations = AtomicUsize::new(0);
    let status_ids = vec![STATUS_ALLOWED, STATUS_BLOCKED];
    status_batch::StatusBatch {
        status_ids: status_ids.clone(),
        action: Some("approve".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(
        &pool,
        &mut redis,
        |_| {
            status_authorizations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        },
        |_| Ok(()),
    )
    .await
    .unwrap();
    assert_eq!(status_authorizations.load(Ordering::Relaxed), 2);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM statuses WHERE id=ANY($1) AND trendable=TRUE"
        )
        .bind(&status_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );
    let denied = status_batch::StatusBatch {
        status_ids: status_ids.clone(),
        action: Some("reject".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(
        &pool,
        &mut redis,
        |_| Err(AppError::Forbidden("denied".to_owned())),
        |_| Ok(()),
    )
    .await;
    assert!(matches!(denied, Err(AppError::Forbidden(_))));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM statuses WHERE id=ANY($1) AND trendable=TRUE"
        )
        .bind(&status_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );
    let account_authorizations = AtomicUsize::new(0);
    status_batch::StatusBatch {
        status_ids: status_ids.clone(),
        action: Some("approve_accounts".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(
        &pool,
        &mut redis,
        |_| Ok(()),
        |account_id| {
            assert_eq!(account_id, ACCOUNT);
            account_authorizations.fetch_add(1, Ordering::Relaxed);
            Ok(())
        },
    )
    .await
    .unwrap();
    if mastodon::config::chewy::enabled_from_process() {
        assert!(redis
            .sismember::<_, _, bool>(&accounts_index, ACCOUNT)
            .await
            .unwrap());
    }
    assert_eq!(account_authorizations.load(Ordering::Relaxed), 1);
    assert_eq!(
        sqlx::query_as::<_, (Option<bool>, bool)>(
            "SELECT trendable,reviewed_at IS NOT NULL FROM accounts WHERE id=$1"
        )
        .bind(ACCOUNT)
        .fetch_one(&pool)
        .await
        .unwrap(),
        (Some(true), true)
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM statuses WHERE id=ANY($1) AND trendable IS NULL"
        )
        .bind(&status_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        2
    );
    status_batch::StatusBatch {
        status_ids: vec![STATUS_ALLOWED],
        action: Some("reject_accounts".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(&pool, &mut redis, |_| Ok(()), |_| Ok(()))
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Option<bool>>("SELECT trendable FROM accounts WHERE id=$1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap(),
        Some(false)
    );
    let _: usize = redis.del(&accounts_index).await.unwrap();

    sqlx::query(
        "INSERT INTO tags (id,name,trendable,reviewed_at,requested_review_at,created_at,updated_at) \
         VALUES ($1,'trendapproved',TRUE,now(),NULL,now(),now()), \
                ($2,'trendrejected',FALSE,now(),NULL,now(),now()), \
                ($3,'trendpending',NULL,NULL,now(),now(),now())",
    )
    .bind(TAG_APPROVED)
    .bind(TAG_REJECTED)
    .bind(TAG_PENDING)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tag_trends (tag_id,allowed,language,rank,score) \
         VALUES ($1,TRUE,'en',0,3.0),($2,FALSE,'en',0,9.0),($3,TRUE,'en',0,6.0)",
    )
    .bind(TAG_APPROVED)
    .bind(TAG_REJECTED)
    .bind(TAG_PENDING)
    .execute(&pool)
    .await
    .unwrap();

    for (value, expected) in [
        ("approved", TAG_APPROVED),
        ("rejected", TAG_REJECTED),
        ("pending_review", TAG_PENDING),
    ] {
        let rows = tag_filter::results(
            &pool,
            &HashMap::from([("status".to_owned(), value.to_owned())]),
        )
        .await
        .unwrap();
        assert!(rows.iter().any(|row| row.id == expected));
    }
    let rows = tag_filter::results(
        &pool,
        &HashMap::from([("trending".to_owned(), "allowed".to_owned())]),
    )
    .await
    .unwrap();
    assert!(rows.iter().any(|row| row.id == TAG_APPROVED));
    assert!(rows.iter().any(|row| row.id == TAG_PENDING));
    assert!(!rows.iter().any(|row| row.id == TAG_REJECTED));
    let rows = tag_filter::results(&pool, &HashMap::new()).await.unwrap();
    assert!(
        rows.iter().position(|row| row.id == TAG_REJECTED)
            < rows.iter().position(|row| row.id == TAG_PENDING)
    );
    assert!(matches!(
        tag_filter::results(
            &pool,
            &HashMap::from([("status".to_owned(), "other".to_owned())])
        )
        .await,
        Err(tag_filter::Error::UnknownStatus(value)) if value == "other"
    ));
    assert!(matches!(
        tag_filter::results(
            &pool,
            &HashMap::from([("missing".to_owned(), "yes".to_owned())])
        )
        .await,
        Err(tag_filter::Error::UnknownFilter(key)) if key == "missing"
    ));

    let tag_ids = vec![TAG_APPROVED, TAG_REJECTED, TAG_PENDING];
    let tag_authorizations = AtomicUsize::new(0);
    tag_batch::TagBatch {
        tag_ids: tag_ids.clone(),
        action: Some("approve".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(&pool, |_| {
        tag_authorizations.fetch_add(1, Ordering::Relaxed);
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(tag_authorizations.load(Ordering::Relaxed), 3);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM tags WHERE id=ANY($1) AND trendable=TRUE AND reviewed_at IS NOT NULL"
        )
        .bind(&tag_ids)
        .fetch_one(&pool)
        .await
        .unwrap(),
        3
    );
    tag_batch::TagBatch {
        tag_ids: vec![TAG_REJECTED],
        action: Some("reject".to_owned()),
        current_account_id: Some(ACCOUNT),
    }
    .save(&pool, |_| Ok(()))
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Option<bool>>("SELECT trendable FROM tags WHERE id=$1")
            .bind(TAG_REJECTED)
            .fetch_one(&pool)
            .await
            .unwrap(),
        Some(false)
    );
    cleanup(&pool).await;
}
