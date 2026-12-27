use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use chrono::{Duration, Utc};
use mastodon::app::jobs;
use mastodon::models::user_role::Privilege;
use mastodon::AppState;
use tower::ServiceExt;

const SECRET: &str = "admin-jobs-endpoint-secret";

use crate::support::admin::{cleanup, seed, Ids};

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
    let state = crate::support::admin::state(pool.clone(), redis, worker_redis.clone(), SECRET);
    let (cookie, token) = crate::support::admin::signed_in(DEVOPS, SECRET);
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
    let state = crate::support::admin::state(pool.clone(), redis, worker_redis, SECRET);
    let (cookie, token) = crate::support::admin::signed_in(DASHBOARD_ONLY, SECRET);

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
