use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mastodon::config::{Env, RailsEnv};
use mastodon::{AppState, AppStateData};
use sqlx::PgPool;
use tower::ServiceExt;

const DELETED: i64 = 9_698_900_001;
const PENDING: i64 = 9_698_900_002;

fn env() -> Env {
    Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        (
            "SECRET_KEY_BASE".to_owned(),
            "deleted-account-endpoint-secret".to_owned(),
        ),
    ])
}

fn state(pool: PgPool, redis: redis::aio::ConnectionManager) -> AppState {
    let env = env();
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Production,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(&vite_config, &["{}"]);
    let request =
        mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis: redis.clone(),
        redis,
        env: env.clone(),
        request: request.clone(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                request,
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: vite_config,
            manifest: vite_manifest,
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    })
}

async fn status_of(state: &AppState, uri: &str, accept: &str) -> StatusCode {
    let request = Request::builder()
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::ACCEPT, accept)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))))
        .body(Body::empty())
        .unwrap();
    mastodon::router(state.clone())
        .oneshot(request)
        .await
        .unwrap()
        .status()
}

async fn cleanup(pool: &PgPool) {
    for sql in [
        "DELETE FROM account_deletion_requests WHERE account_id = ANY($1)",
        "DELETE FROM accounts WHERE id = ANY($1)",
    ] {
        let _ = sqlx::query(sql)
            .bind([DELETED, PENDING])
            .execute(pool)
            .await;
    }
}

/// Mastodon 5.0 deletes an account by `mark_deleted!`, not by suspending it. Once the deletion
/// is done its actor and WebFinger are gone (410); before, they answered 403 for good.
#[tokio::test]
async fn a_deleted_account_is_gone_once_its_deletion_is_done() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,requested_deletion_at,created_at,updated_at) \
         VALUES ($1,'deletedaccount',now(),now(),now()), ($2,'pendingdeletion',now(),now(),now())",
    )
    .bind(DELETED)
    .bind(PENDING)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_deletion_requests (account_id,created_at,updated_at) \
         VALUES ($1,now(),now())",
    )
    .bind(PENDING)
    .execute(&pool)
    .await
    .unwrap();
    let state = state(pool.clone(), redis);
    let json = "application/activity+json";

    let deleted = (
        status_of(&state, "/users/deletedaccount", json).await,
        status_of(
            &state,
            "/.well-known/webfinger?resource=acct:deletedaccount@example.test",
            "application/jrd+json",
        )
        .await,
    );
    let pending = status_of(&state, "/users/pendingdeletion", json).await;
    cleanup(&pool).await;

    assert_eq!(deleted, (StatusCode::GONE, StatusCode::GONE));
    assert_eq!(pending, StatusCode::FORBIDDEN);
}
