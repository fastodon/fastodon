use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use chrono::Utc;
use serde_json::Value;
use std::collections::HashMap;

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::jobs;
use crate::app::views::admin::jobs::{self as view, Tab};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::error::{AppError, AppResult};
use crate::models::user_role::Privilege;
use crate::vendor::action_controller::Parameters;
use crate::vendor::number_helper::number_with_delimiter_for_locale;
use crate::vendor::ruby_datetime::localized_datetime;
use crate::AppState;

const QUEUES: [&str; 7] = [
    "default",
    "push",
    "ingress",
    "mailers",
    "pull",
    "scheduler",
    "fasp",
];

const PAGE_SIZE: usize = 25;

/// Deviation: upstream mounts Sidekiq's web UI at `/sidekiq` and PgHero at `/pghero`. The port
/// shows its native worker's queues and job sets in an admin page at `/admin/jobs`, and has no
/// PgHero page.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(view::PATH, get(index))
        .route(Tab::Scheduled.path(), get(scheduled).post(update_scheduled))
        .route(Tab::Retries.path(), get(retries).post(update_retries))
        .route(Tab::Dead.path(), get(dead).post(update_dead))
}

/// A job set's Redis key; the queues tab has none.
fn set_key(tab: Tab) -> &'static str {
    match tab {
        Tab::Scheduled => jobs::SCHEDULE_KEY,
        Tab::Retries => jobs::RETRY_KEY,
        Tab::Queues | Tab::Dead => jobs::DEAD_KEY,
    }
}

/// Sidekiq web lists dead jobs latest first, the others soonest first.
fn newest_first(tab: Tab) -> bool {
    tab == Tab::Dead
}

/// Whether the set has "all" actions; Sidekiq web offers none for the schedule.
fn bulk(tab: Tab) -> bool {
    matches!(tab, Tab::Retries | Tab::Dead)
}

/// The page is for users who may view the devops tools, as upstream's `/sidekiq` is.
fn authorize_devops(web: &Web) -> AppResult<()> {
    authorize(web, |actor| {
        actor
            .role
            .can(&[Privilege::ViewDevops], actor.everyone_permissions)
    })
    .map(|_| ())
}

fn delimited(number: u64, locale: &str) -> String {
    i64::try_from(number)
        .ok()
        .and_then(|number| number_with_delimiter_for_locale(number, locale))
        .unwrap_or_else(|| number.to_string())
}

async fn render(
    state: &AppState,
    web: &mut Web,
    tab: Tab,
    heading_actions: Option<&str>,
    body: &str,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let heading = view::heading(&state.web.assets, tab, heading_actions);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: tab.page_title(),
            heading: Some(&heading),
            heading_actions: None,
            body,
            current_path: tab.path().to_owned(),
        },
    )
    .await
}

async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize_devops(&web)?;
        let locale = web.locale();
        let mut redis = state.worker_redis.clone();
        let now = Utc::now();
        // Each queue's waiting jobs, as Sidekiq web counts them: not its scheduled or retrying ones.
        let mut queues = Vec::with_capacity(QUEUES.len());
        let mut enqueued = 0;
        for queue in QUEUES {
            let size = jobs::queue_backlog(&mut redis, queue).await?;
            let latency = jobs::queue_latency_seconds(&mut redis, queue, now).await?;
            enqueued += size;
            queues.push((queue, delimited(size, &locale), latency));
        }
        let running = redis::cmd("EXISTS")
            .arg(crate::app::workers::native_worker::HEARTBEAT_KEY)
            .query_async::<bool>(&mut redis)
            .await
            .unwrap_or(false);
        let stats = jobs::sidekiq_stats(&mut redis).await?;
        let mut sizes = Vec::with_capacity(3);
        for tab in [Tab::Scheduled, Tab::Retries, Tab::Dead] {
            let size = jobs::sorted_size(&mut redis, set_key(tab)).await?;
            sizes.push(delimited(size, &locale));
        }
        let rows: Vec<view::QueueRow<'_>> = queues
            .iter()
            .map(|(name, size, latency_seconds)| view::QueueRow {
                name,
                size,
                latency_seconds: *latency_seconds,
            })
            .collect();
        let body = view::overview(&view::Overview {
            worker_running: running,
            processed: &delimited(stats.processed, &locale),
            failed: &delimited(stats.failed, &locale),
            enqueued: &delimited(enqueued, &locale),
            sets: [
                (Tab::Scheduled, &sizes[0]),
                (Tab::Retries, &sizes[1]),
                (Tab::Dead, &sizes[2]),
            ],
            queues: &rows,
        });
        render(&state, &mut web, Tab::Queues, None, &body).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn scheduled(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    list(Tab::Scheduled, state, peer, headers, query).await
}

async fn retries(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    list(Tab::Retries, state, peer, headers, query).await
}

async fn dead(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    list(Tab::Dead, state, peer, headers, query).await
}

fn page_number(value: Option<&String>) -> usize {
    value
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|page| *page >= 1)
        .unwrap_or(1)
}

fn page_path(tab: Tab, page: usize) -> String {
    if page > 1 {
        format!("{}?page={page}", tab.path())
    } else {
        tab.path().to_owned()
    }
}

async fn list(
    tab: Tab,
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    query: HashMap<String, String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize_devops(&web)?;
        let locale = web.locale();
        let mut redis = state.worker_redis.clone();
        let total = jobs::sorted_size(&mut redis, set_key(tab)).await?;
        let pages = (total as usize).div_ceil(PAGE_SIZE).max(1);
        let page = page_number(query.get("page")).min(pages);
        let entries = jobs::sorted_page(
            &mut redis,
            set_key(tab),
            newest_first(tab),
            (page - 1) * PAGE_SIZE,
            PAGE_SIZE,
        )
        .await?;

        let rows: Vec<String> = entries
            .iter()
            .map(|entry| {
                let at = entry.at().map(|at| {
                    (
                        at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        localized_datetime(at.naive_utc(), &locale),
                    )
                });
                let error = match (&entry.error_class, &entry.error_message) {
                    (Some(class), Some(message)) => format!("{class}: {message}"),
                    (Some(text), None) | (None, Some(text)) => text.clone(),
                    (None, None) => String::new(),
                };
                view::job_row(
                    tab,
                    &view::JobRow {
                        key: &entry.key(),
                        class: &entry.class,
                        queue: &entry.queue,
                        at: at
                            .as_ref()
                            .map(|(iso, label)| (iso.as_str(), label.as_str())),
                        retry_count: if tab == Tab::Retries {
                            entry.retry_count
                        } else {
                            None
                        },
                        error: (tab != Tab::Scheduled)
                            .then(|| truncate(&error, 300))
                            .as_deref(),
                        arguments: &truncate(&compact_json(&entry.args), 300),
                    },
                )
            })
            .collect();
        let pagination = page::paginate(&state, &locale, page as i64, pages as i64, &|page| {
            page_path(tab, page as usize)
        });
        let token = web.csrf_token();
        let body = view::job_set(&view::JobSet {
            tab,
            assets: &state.web.assets,
            authenticity_token: &token,
            page,
            rows: &rows,
            pagination: &pagination,
        });
        let actions = (bulk(tab) && total > 0)
            .then(|| view::bulk_actions(tab, &delimited(total, &locale), &token));
        render(&state, &mut web, tab, actions.as_deref(), &body).await
    }
    .await;
    finish_page(&mut web, result)
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn truncate(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

async fn update_scheduled(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    update(Tab::Scheduled, state, peer, headers, request).await
}

async fn update_retries(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    update(Tab::Retries, state, peer, headers, request).await
}

async fn update_dead(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    update(Tab::Dead, state, peer, headers, request).await
}

/// The flash after an action: how many jobs it queued or deleted.
fn done(count: u64, verb: &str) -> String {
    match count {
        1 => format!("1 job {verb}."),
        count => format!("{count} jobs {verb}."),
    }
}

async fn update(
    tab: Tab,
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize_devops(&web)?;
        let params = Parameters::from_request(request).await?;
        let keys: Vec<String> = match params.dig(&["key"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            Some(Value::String(key)) => vec![key.clone()],
            _ => Vec::new(),
        };
        let confirmed = params.string("confirm").as_deref() == Some("1");
        let commit = params.string("commit");
        let path = page_path(tab, page_number(params.string("page").as_ref()));
        if matches!(commit.as_deref(), Some("requeue" | "delete")) && keys.is_empty() {
            web.flash
                .set("alert", Value::String("No jobs were selected.".to_owned()));
            return Ok(finish_redirect(&mut web, &path));
        }
        let mut redis = state.worker_redis.clone();
        let now = Utc::now();
        let key = set_key(tab);
        let notice = match commit.as_deref() {
            Some("requeue") => done(
                jobs::requeue_sorted(&mut redis, key, &keys, now).await? as u64,
                "queued",
            ),
            Some("delete") => done(
                jobs::delete_sorted(&mut redis, key, &keys).await? as u64,
                "deleted",
            ),
            Some("requeue_all") if bulk(tab) && confirmed => done(
                jobs::requeue_all_sorted(&mut redis, key, now).await? as u64,
                "queued",
            ),
            Some("delete_all") if bulk(tab) && confirmed => {
                done(jobs::clear_sorted(&mut redis, key).await?, "deleted")
            }
            _ => {
                return Err(AppError::InvalidParameter(
                    "unknown or unconfirmed action".to_owned(),
                ))
            }
        };
        web.flash.set("notice", Value::String(notice));
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}
