use mastodon::config::RailsEnv;
use mastodon::models::form::account_batch::{self, AccountBatch, Authorizer, Services};
use serde_json::Value;
use sqlx::PgPool;

const ACTOR: i64 = 9_684_100_001;
const PENDING_APPROVE: i64 = 9_684_100_002;
const PENDING_REJECT: i64 = 9_684_100_003;
const ACTIVE_SUSPEND: i64 = 9_684_100_004;
const APPROVE_USER: i64 = 9_684_101_002;
const REJECT_USER: i64 = 9_684_101_003;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let ids = [ACTOR, PENDING_APPROVE, PENDING_REJECT, ACTIVE_SUSPEND];
    let _ = sqlx::query(
        "DELETE FROM admin_action_logs WHERE account_id = ANY($1) OR target_id = ANY($1)",
    )
    .bind(ids)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM account_warnings WHERE target_account_id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_deletion_requests WHERE account_id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    for (id, username) in [
        (ACTOR, "account-batch-actor"),
        (PENDING_APPROVE, "account-batch-approve"),
        (PENDING_REJECT, "account-batch-reject"),
        (ACTIVE_SUSPEND, "account-batch-suspend"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO users (id, account_id, email, approved, confirmed_at, created_at, updated_at) \
         VALUES ($1, $2, 'approve@batch.test', false, now(), now(), now()), \
                ($3, $4, 'reject@batch.test', false, now(), now(), now())",
    )
    .bind(APPROVE_USER)
    .bind(PENDING_APPROVE)
    .bind(REJECT_USER)
    .bind(PENDING_REJECT)
    .execute(pool)
    .await
    .unwrap();
}

async fn jobs(redis: &mut redis::aio::ConnectionManager, class: &str) -> Vec<Value> {
    mastodon::app::jobs::pending(redis, "pull")
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, job)| job.kind == class)
        .map(|(_, job)| job.payload)
        .collect()
}

#[tokio::test]
async fn account_batch_approve_reject_and_suspend_match_admin_workflows() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let env: mastodon::config::Env = [
        ("RAILS_ENV".to_owned(), "test".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
    ]
    .into_iter()
    .collect();
    let request = mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap();
    let runtime = mastodon::app::services::activitypub_context::Runtime::resolve(
        &env,
        RailsEnv::Test,
        request,
    );
    let allow_account = |_: &mastodon::models::account::AccountRow| Ok(());
    let allow_report = |_: i64| Ok(());
    let allow = || Ok(());
    let authorizer = Authorizer {
        suppress_follow_recommendation: &allow,
        unsuppress_follow_recommendation: &allow,
        approve_user: &allow_account,
        reject_user: &allow_account,
        suspend_account: &allow_account,
        update_report: &allow_report,
    };
    let mut services = Services {
        pool: &pool,
        redis: &mut redis,
        config: &runtime.config,
        renderer: &runtime.renderer,
    };
    for (action, account_id) in [
        ("approve", PENDING_APPROVE),
        ("reject", PENDING_REJECT),
        ("suspend", ACTIVE_SUSPEND),
    ] {
        account_batch::save(
            &mut services,
            &AccountBatch {
                action: Some(action.to_owned()),
                current_account_id: Some(ACTOR),
                account_ids: vec![account_id],
                select_all_matching: None,
                query_ids: Vec::new(),
            },
            &authorizer,
        )
        .await
        .unwrap();
    }
    let approved: bool = sqlx::query_scalar("SELECT approved FROM users WHERE id = $1")
        .bind(APPROVE_USER)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(approved);
    let approve_logged: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_action_logs WHERE account_id = $1 AND action = 'approve' \
         AND target_type = 'User' AND target_id = $2 AND route_param = $3)",
    )
    .bind(ACTOR)
    .bind(APPROVE_USER)
    .bind(PENDING_APPROVE.to_string())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(approve_logged);
    let suspended: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM accounts WHERE id = ANY($1) AND suspended_at IS NOT NULL ORDER BY id",
    )
    .bind([PENDING_REJECT, ACTIVE_SUSPEND])
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(suspended, vec![PENDING_REJECT, ACTIVE_SUSPEND]);
    let strike: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_warnings WHERE account_id = $1 AND target_account_id = $2)",
    )
    .bind(ACTOR)
    .bind(ACTIVE_SUSPEND)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(strike);
    let suspend_logged: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_action_logs WHERE account_id = $1 AND action = 'suspend' \
         AND target_type = 'Account' AND target_id = $2 AND route_param IS NULL)",
    )
    .bind(ACTOR)
    .bind(ACTIVE_SUSPEND)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(suspend_logged);
    assert!(jobs(&mut redis, "AccountDeletionWorker")
        .await
        .iter()
        .any(|payload| {
            payload.get(0) == Some(&Value::from(PENDING_REJECT))
                && payload[1]["reserve_username"] == false
        }));
    assert!(jobs(&mut redis, "Admin::SuspensionWorker")
        .await
        .iter()
        .any(|payload| payload.get(0) == Some(&Value::from(ACTIVE_SUSPEND))));
    cleanup(&pool).await;
}
