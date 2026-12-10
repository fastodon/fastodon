use mastodon::app::controllers::admin::accounts_controller::{apply_action, Action};
use mastodon::config::RailsEnv;
use mastodon::models::user::PersistedUser;
use serde_json::Value;
use sqlx::PgPool;

const ENABLE: i64 = 9_684_200_001;
const APPROVE: i64 = 9_684_200_002;
const REJECT: i64 = 9_684_200_003;
const DESTROY: i64 = 9_684_200_004;
const MEDIA: i64 = 9_684_200_005;
const UNBLOCK: i64 = 9_684_200_006;
const MEMORIALIZE: i64 = 9_684_200_007;
const UNSENSITIVE: i64 = 9_684_200_008;
const UNSILENCE: i64 = 9_684_200_009;
const UNSUSPEND: i64 = 9_684_200_010;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn state(pool: &PgPool, redis: &redis::aio::ConnectionManager) -> mastodon::AppState {
    let env: mastodon::config::Env = [
        ("RAILS_ENV".to_owned(), "test".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
    ]
    .into_iter()
    .collect();
    let request = mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Test).unwrap();
    mastodon::AppState::new(mastodon::AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool.clone(), None),
        redis: redis.clone(),
        worker_redis: redis.clone(),
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Test,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: mastodon::vendor::vite_ruby::Config::resolve(
                &env,
                RailsEnv::Test,
                env!("CARGO_MANIFEST_DIR"),
            ),
            manifest: Default::default(),
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

fn ids() -> [i64; 10] {
    [
        ENABLE,
        APPROVE,
        REJECT,
        DESTROY,
        MEDIA,
        UNBLOCK,
        MEMORIALIZE,
        UNSENSITIVE,
        UNSILENCE,
        UNSUSPEND,
    ]
}

async fn cleanup(pool: &PgPool) {
    let ids = ids();
    let _ = sqlx::query("DELETE FROM canonical_email_blocks WHERE reference_account_id = ANY($1)")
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
    for id in ids() {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("admin_action_{id}"))
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "UPDATE accounts SET \
           sensitized_at = CASE WHEN id = $1 THEN now() ELSE sensitized_at END, \
           silenced_at = CASE WHEN id = $2 THEN now() ELSE silenced_at END, \
           suspended_at = CASE WHEN id = $3 THEN now() ELSE suspended_at END, \
           suspension_origin = CASE WHEN id = $3 THEN 0 ELSE suspension_origin END \
         WHERE id = ANY($4)",
    )
    .bind(UNSENSITIVE)
    .bind(UNSILENCE)
    .bind(UNSUSPEND)
    .bind([UNSENSITIVE, UNSILENCE, UNSUSPEND])
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_deletion_requests (account_id, created_at, updated_at) VALUES ($1, now(), now())",
    )
    .bind(UNSUSPEND)
    .execute(pool)
    .await
    .unwrap();
    for (id, approved, disabled) in [
        (ENABLE, true, true),
        (APPROVE, false, false),
        (REJECT, false, false),
        (MEMORIALIZE, true, false),
    ] {
        sqlx::query(
            "INSERT INTO users (id, account_id, email, approved, disabled, confirmed_at, created_at, updated_at) \
             VALUES ($1, $1, $2, $3, $4, now(), now(), now())",
        )
        .bind(id)
        .bind(format!("{id}@actions.test"))
        .bind(approved)
        .bind(disabled)
        .execute(pool)
        .await
        .unwrap();
    }
    mastodon::models::canonical_email_block::create(pool, "blocked@actions.test", Some(UNBLOCK))
        .await
        .unwrap()
        .unwrap();
}

async fn apply(state: &mastodon::AppState, account_id: i64, user_id: Option<i64>, action: Action) {
    let mut account = mastodon::models::account::find(state.reading(), account_id)
        .await
        .unwrap();
    let mut user = match user_id {
        Some(id) => Some(PersistedUser::find(state.reading(), id).await.unwrap()),
        None => None,
    };
    apply_action(state, &mut account, &mut user, action)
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
async fn admin_account_actions_apply_their_persisted_effects_and_workers() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;
    let state = state(&pool, &redis);
    apply(&state, ENABLE, Some(ENABLE), Action::Enable).await;
    apply(&state, APPROVE, Some(APPROVE), Action::Approve).await;
    apply(&state, DESTROY, None, Action::Destroy).await;
    apply(&state, MEDIA, None, Action::RemoveAvatar).await;
    apply(&state, MEDIA, None, Action::RemoveHeader).await;
    apply(&state, UNBLOCK, None, Action::UnblockEmail).await;
    apply(&state, MEMORIALIZE, Some(MEMORIALIZE), Action::Memorialize).await;
    apply(&state, UNSENSITIVE, None, Action::Unsensitive).await;
    apply(&state, UNSILENCE, None, Action::Unsilence).await;
    apply(&state, UNSUSPEND, None, Action::Unsuspend).await;
    apply(&state, REJECT, Some(REJECT), Action::Reject).await;
    let users: (bool, bool) = sqlx::query_as(
        "SELECT \
           (SELECT disabled FROM users WHERE id = $1), \
           (SELECT approved FROM users WHERE id = $2)",
    )
    .bind(ENABLE)
    .bind(APPROVE)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(users, (false, true));
    let account_flags: (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT memorial, sensitized_at IS NULL, silenced_at IS NULL, suspended_at IS NULL \
         FROM accounts WHERE id = $1",
    )
    .bind(MEMORIALIZE)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(account_flags.0);
    let cleared: (bool, bool, bool) = sqlx::query_as(
        "SELECT \
           NOT EXISTS(SELECT 1 FROM canonical_email_blocks WHERE reference_account_id = $1), \
           (SELECT sensitized_at IS NULL FROM accounts WHERE id = $2), \
           (SELECT silenced_at IS NULL FROM accounts WHERE id = $3)",
    )
    .bind(UNBLOCK)
    .bind(UNSENSITIVE)
    .bind(UNSILENCE)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cleared, (true, true, true));
    let unsuspended: bool = sqlx::query_scalar(
        "SELECT suspended_at IS NULL AND suspension_origin IS NULL FROM accounts WHERE id = $1",
    )
    .bind(UNSUSPEND)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(unsuspended);
    let rejected_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE id = $1)")
            .bind(REJECT)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!rejected_exists);
    assert!(jobs(&mut redis, "Admin::AccountDeletionWorker")
        .await
        .iter()
        .any(|payload| payload.get(0) == Some(&Value::from(DESTROY))));
    assert!(jobs(&mut redis, "Admin::UnsuspensionWorker")
        .await
        .iter()
        .any(|payload| payload.get(0) == Some(&Value::from(UNSUSPEND))));
    cleanup(&pool).await;
}
