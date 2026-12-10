use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use chrono::{Duration, Utc};
use mastodon::app::jobs;
use mastodon::config::{Env, RailsEnv};
use mastodon::models::user_role::Privilege;
use mastodon::{AppState, AppStateData};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use tower::ServiceExt;

const SECRET: &str = "admin-jobs-endpoint-secret";

/// The rows one test signs in with; each test has its own, so they can run in parallel.
#[derive(Clone, Copy)]
struct Ids {
    account: i64,
    user: i64,
    role: i64,
    session: &'static str,
}

const DEVOPS: Ids = Ids {
    account: 9_698_300_001,
    user: 9_698_300_002,
    role: 9_698_300_003,
    session: "admin-jobs-endpoint-devops",
};

const DASHBOARD_ONLY: Ids = Ids {
    account: 9_698_300_011,
    user: 9_698_300_012,
    role: 9_698_300_013,
    session: "admin-jobs-endpoint-dashboard",
};

async fn cleanup(pool: &PgPool, ids: Ids) {
    for sql in [
        "DELETE FROM session_activations WHERE user_id=$1",
        "DELETE FROM users WHERE id=$1",
    ] {
        let _ = sqlx::query(sql).bind(ids.user).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ids.account)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(ids.role)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, ids: Ids, privileges: i64) {
    sqlx::query(
        "INSERT INTO user_roles (id,name,permissions,position,created_at,updated_at) \
         VALUES ($1,$2,$3,1,now(),now())",
    )
    .bind(ids.role)
    .bind(ids.session)
    .bind(privileges)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
    )
    .bind(ids.account)
    .bind(ids.session.replace('-', "_"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,encrypted_password,confirmed_at,approved,\
         current_sign_in_at,role_id,created_at,updated_at) \
         VALUES ($1,$2,$3,'hash',now(),TRUE,now(),$4,now(),now())",
    )
    .bind(ids.user)
    .bind(ids.account)
    .bind(format!("{}@example.test", ids.session))
    .bind(ids.role)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO session_activations (session_id,user_id,ip,created_at,updated_at) \
         VALUES ($1,$2,'127.0.0.1',now(),now())",
    )
    .bind(ids.session)
    .bind(ids.user)
    .execute(pool)
    .await
    .unwrap();
}

fn state(pool: PgPool, redis: ConnectionManager, worker_redis: ConnectionManager) -> AppState {
    let env = Env::from([
        ("RAILS_ENV".to_owned(), "production".to_owned()),
        ("LOCAL_DOMAIN".to_owned(), "example.test".to_owned()),
        ("SECRET_KEY_BASE".to_owned(), SECRET.to_owned()),
    ]);
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &Env::new(),
        RailsEnv::Production,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(
        &vite_config,
        &[r#"{
            "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
            "entrypoints/common.ts":{"file":"assets/common.js"},
            "entrypoints/public.tsx":{"file":"assets/public.js"},
            "entrypoints/admin.tsx":{"file":"assets/admin.js"},
            "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
            "locales/en.json":{"file":"assets/en.json"}
        }"#],
    );
    let request =
        || mastodon::app::lib::request::Environment::resolve(&env, RailsEnv::Production).unwrap();
    AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool, None),
        worker_redis,
        redis,
        env: env.clone(),
        request: request(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                RailsEnv::Production,
                request(),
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

/// The signed-in session cookie and a Rails session holding a CSRF token, with that token.
fn signed_in(ids: Ids) -> (String, String) {
    use mastodon::support::action_dispatch::session::Session;
    use mastodon::vendor::request_forgery_protection as csrf;

    let signed = mastodon::app::controllers::application_controller::signed_session_cookie(
        ids.session,
        SECRET,
        Utc::now() + Duration::days(1),
        true,
    );
    let real = csrf::generate_csrf_token();
    let mut rails = Session::load(None, SECRET, Utc::now());
    rails.ensure_id();
    rails.set(csrf::SESSION_KEY, serde_json::Value::String(real.clone()));
    let rails = rails
        .to_cookie(SECRET, true, Utc::now())
        .expect("a session cookie");
    let pair = |cookie: &str| cookie.split(';').next().unwrap_or_default().to_owned();
    let token = csrf::form_authenticity_token(&csrf::decode_csrf_token(&real).unwrap());
    (format!("{}; {}", pair(&signed), pair(&rails)), token)
}

struct Sent {
    status: StatusCode,
    location: Option<String>,
    body: String,
    content_security_policy: Option<String>,
    /// The cookie the client holds after the response: the request's, with any set replaced.
    cookie: String,
}

async fn send(
    state: &AppState,
    method: Method,
    uri: &str,
    cookie: &str,
    body: Option<String>,
) -> Sent {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "example.test")
        .header("x-forwarded-proto", "https")
        .header(header::COOKIE, cookie)
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            0,
        ))));
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    }
    let response = mastodon::router(state.clone())
        .oneshot(request.body(Body::from(body.unwrap_or_default())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let content_security_policy = response
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .map(|value| value.to_str().unwrap().to_owned());
    let mut pairs: Vec<String> = cookie.split("; ").map(str::to_owned).collect();
    for set in response.headers().get_all(header::SET_COOKIE) {
        let pair = set.to_str().unwrap().split(';').next().unwrap_or_default();
        let name = pair.split('=').next().unwrap_or_default();
        pairs.retain(|kept| kept.split('=').next() != Some(name));
        pairs.push(pair.to_owned());
    }
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Sent {
        status,
        location,
        body: String::from_utf8_lossy(&bytes).into_owned(),
        content_security_policy,
        cookie: pairs.join("; "),
    }
}

#[tokio::test]
async fn the_jobs_page_lists_and_retries_jobs_and_sidekiq_and_pghero_are_gone() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(mut worker_redis) =
        crate::support::db::redis_from("TEST_ADMIN_JOBS_REDIS_URL", "redis://127.0.0.1:6379/12")
            .await
    else {
        return;
    };
    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut worker_redis)
        .await
        .unwrap();
    cleanup(&pool, DEVOPS).await;
    seed(&pool, DEVOPS, Privilege::ViewDevops.bit()).await;
    let state = state(pool.clone(), redis, worker_redis.clone());
    let (cookie, token) = signed_in(DEVOPS);
    let encode = mastodon::vendor::action_view::url_encode;

    // One failed job waiting in the retry set.
    let now = Utc::now();
    let job = jobs::build("ExampleWorker", serde_json::json!(["<b>"]), now, now);
    jobs::enqueue(&mut worker_redis, "pull", &job, now)
        .await
        .unwrap();
    let claimed = jobs::claim(&mut worker_redis, "pull", 1)
        .await
        .unwrap()
        .unwrap();
    jobs::retry(
        &mut worker_redis,
        "pull",
        &claimed,
        "timed out",
        now + Duration::hours(1),
        now,
    )
    .await
    .unwrap();
    let key = jobs::sorted_page(&mut worker_redis, jobs::RETRY_KEY, false, 0, 1)
        .await
        .unwrap()
        .remove(0)
        .key();

    // The overview is an admin page, with the Jobs menu item selected and a tab per set.
    let sent = send(&state, Method::GET, "/admin/jobs", &cookie, None).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    let body = sent.body;
    assert!(body.contains("class=\"admin-wrapper\""), "{body}");
    assert!(
        body.contains("<li id=\"jobs\" class=\"selected simple-navigation-active-leaf\">"),
        "{body}"
    );
    assert!(
        body.contains("<div class=\"content__heading__tabs\">"),
        "{body}"
    );
    assert!(
        body.contains(
            "<a href=\"/admin/jobs/retries\">\n<div class=\"dashboard__counters__num\">1</div>\n\
             <div class=\"dashboard__counters__label\">Retries</div>"
        ),
        "{body}"
    );
    // The job waiting to be retried is in the retry set, not enqueued in its queue.
    assert!(
        body.contains("<td><samp>pull</samp></td>\n<td>0</td>"),
        "{body}"
    );
    assert!(!body.contains("Sidekiq"), "{body}");

    let sent = send(&state, Method::GET, "/admin/jobs/retries", &cookie, None).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    // The page's forms post to itself: the admin layout keeps the global `form-action 'self'`,
    // not the web app's `'none'`, which browsers enforce by refusing to submit.
    let policy = sent.content_security_policy.unwrap_or_default();
    assert!(policy.contains("form-action 'self'"), "{policy}");
    let body = sent.body;
    assert!(body.contains("<samp>ExampleWorker</samp>"), "{body}");
    assert!(
        body.contains("[&quot;&lt;b&gt;&quot;]"),
        "arguments are escaped: {body}"
    );
    assert!(body.contains("RuntimeError: timed out"), "{body}");
    assert!(body.contains(&format!("value=\"{key}\"")), "{body}");
    assert!(body.contains("value=\"delete_all\""), "{body}");

    // The "all" actions need their confirmation.
    let sent = send(
        &state,
        Method::POST,
        "/admin/jobs/retries",
        &cookie,
        Some(format!(
            "authenticity_token={}&commit=delete_all",
            encode(&token)
        )),
    )
    .await;
    assert_eq!(sent.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        jobs::sorted_size(&mut worker_redis, jobs::RETRY_KEY)
            .await
            .unwrap(),
        1
    );

    // An action with nothing selected says so and changes nothing.
    let sent = send(
        &state,
        Method::POST,
        "/admin/jobs/retries",
        &cookie,
        Some(format!(
            "authenticity_token={}&page=1&commit=delete",
            encode(&token)
        )),
    )
    .await;
    assert_eq!(sent.status, StatusCode::FOUND);
    let shown = send(
        &state,
        Method::GET,
        "/admin/jobs/retries",
        &sent.cookie,
        None,
    )
    .await;
    assert!(
        shown.body.contains("No jobs were selected."),
        "{}",
        shown.body
    );
    assert_eq!(
        jobs::sorted_size(&mut worker_redis, jobs::RETRY_KEY)
            .await
            .unwrap(),
        1
    );

    let sent = send(
        &state,
        Method::POST,
        "/admin/jobs/retries",
        &cookie,
        Some(format!(
            "authenticity_token={}&page=1&key%5B%5D={}&commit=requeue",
            encode(&token),
            encode(&key)
        )),
    )
    .await;
    assert_eq!(sent.status, StatusCode::FOUND);
    let location = sent.location.clone().unwrap_or_default();
    assert!(location.ends_with("/admin/jobs/retries"), "{location}");
    assert_eq!(
        jobs::queue_backlog(&mut worker_redis, "pull")
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        jobs::sorted_size(&mut worker_redis, jobs::RETRY_KEY)
            .await
            .unwrap(),
        0
    );

    let shown = send(
        &state,
        Method::GET,
        "/admin/jobs/retries",
        &sent.cookie,
        None,
    )
    .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert!(shown.body.contains("1 job queued."), "{}", shown.body);
    assert!(
        shown.body.contains("There are no jobs here."),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("value=\"delete_all\""),
        "{}",
        shown.body
    );

    // A post without the token is refused before it reaches the page.
    let sent = send(
        &state,
        Method::POST,
        "/admin/jobs/retries",
        &cookie,
        Some("commit=delete_all&confirm=1".to_owned()),
    )
    .await;
    assert_eq!(sent.status, StatusCode::UNPROCESSABLE_ENTITY);

    for gone in ["/sidekiq", "/sidekiq/retries", "/pghero"] {
        let sent = send(&state, Method::GET, gone, &cookie, None).await;
        assert_eq!(sent.status, StatusCode::NOT_FOUND, "{gone}");
    }

    redis::cmd("FLUSHDB")
        .query_async::<()>(&mut worker_redis)
        .await
        .unwrap();
    cleanup(&pool, DEVOPS).await;
}

#[tokio::test]
async fn the_jobs_page_needs_the_devops_permission() {
    let Some((pool, redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
    else {
        return;
    };
    let Some(worker_redis) =
        crate::support::db::redis_from("TEST_ADMIN_JOBS_REDIS_URL", "redis://127.0.0.1:6379/12")
            .await
    else {
        return;
    };
    cleanup(&pool, DASHBOARD_ONLY).await;
    seed(&pool, DASHBOARD_ONLY, Privilege::ViewDashboard.bit()).await;
    let state = state(pool.clone(), redis, worker_redis);
    let (cookie, token) = signed_in(DASHBOARD_ONLY);

    for path in ["/admin/jobs", "/admin/jobs/dead"] {
        let sent = send(&state, Method::GET, path, &cookie, None).await;
        assert_eq!(sent.status, StatusCode::FORBIDDEN, "{path}");
    }
    let sent = send(
        &state,
        Method::POST,
        "/admin/jobs/dead",
        &cookie,
        Some(format!(
            "authenticity_token={}&commit=delete_all&confirm=1",
            mastodon::vendor::action_view::url_encode(&token)
        )),
    )
    .await;
    assert_eq!(sent.status, StatusCode::FORBIDDEN);
    cleanup(&pool, DASHBOARD_ONLY).await;
}
