use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options, Resolved};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::concerns::api::pagination;
use crate::app::controllers::concerns::api::pagination::param_truthy;
use crate::app::lib::account_statuses_filter::{self, Audience, Pagination, Scope};
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const LIMIT: i64 = 20;

pub const PAGE_EXPIRES_IN: i64 = 60;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/users/{account_username}/outbox", get(show_by_username))
        .route("/ap/users/{account_id}/outbox", get(show_by_account_id))
        .route("/actor/outbox", get(show_representative))
}

async fn show_by_username(
    State(state): State<AppState>,
    Path(username): Path<String>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    show(
        &state,
        Some(Param::Username(&username)),
        raw.as_deref(),
        &env,
    )
    .await
}

async fn show_by_account_id(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    show(
        &state,
        Some(Param::IdString(&account_id)),
        raw.as_deref(),
        &env,
    )
    .await
}

async fn show_representative(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, None, raw.as_deref(), &env).await
}

async fn show(
    state: &AppState,
    param: Option<Param<'_>>,
    raw_query: Option<&str>,
    env: &RequestEnv,
) -> AppResult<Response> {
    let options = Options {
        account_required: param.is_some(),
        ..Options::default()
    };
    let mut resolved = match base_controller::resolve(state, env, param, &options).await? {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };
    if resolved.account.is_none() {
        resolved.account = Some(crate::models::account::representative(state.writing()).await?);
    }

    let pairs = pagination::query_pairs(raw_query);
    let page_requested = param_truthy(&pairs, "page");
    let params = pagination::Params::from_query(raw_query);
    let cursor = params.cursor();

    let statuses = if page_requested {
        load_statuses(state, &resolved, cursor).await?
    } else {
        Vec::new()
    };

    let json = presenter(state, &resolved, page_requested, &params, &statuses).await?;
    let mut response = base_controller::render(&json);

    if page_requested {
        let public = resolved.public_fetch_mode() && resolved.signed_request_account().is_none();
        base_controller::expires_in(&mut response, PAGE_EXPIRES_IN, public);
    } else {
        base_controller::expires_in(&mut response, EXPIRES_IN, resolved.public_fetch_mode());
    }

    base_controller::vary_by_signature(
        &mut response,
        resolved.authorized_fetch_mode || page_requested,
    );
    Ok(response)
}

fn outbox_url(state: &AppState, account: &AccountRow, page: &[(&str, Option<String>)]) -> String {
    let base = state
        .runtime
        .renderer
        .ctx
        .uris
        .outbox_uri_for(&base_controller::account_ref(account))
        .unwrap_or_default();
    crate::config::routes::with_query(&base, page)
}

async fn presenter(
    state: &AppState,
    resolved: &Resolved,
    page_requested: bool,
    params: &pagination::Params,
    statuses: &[crate::models::status::StatusRow],
) -> AppResult<serde_json::Value> {
    let account = resolved.account();

    if !page_requested {
        let size: i64 = sqlx::query_scalar(
            "SELECT COALESCE(statuses_count, 0) FROM account_stats WHERE account_id = $1",
        )
        .bind(account.id)
        .fetch_optional(state.reading())
        .await?
        .unwrap_or(0);

        return Ok(ap::render(&ap::collection(&Collection {
            id: Some(outbox_url(state, account, &[])),
            ordered: true,
            size: Some(size),
            first: Some(Node::Text(outbox_url(
                state,
                account,
                &[("page", Some("true".to_owned()))],
            ))),
            last: Some(Node::Text(outbox_url(
                state,
                account,
                &[
                    ("page", Some("true".to_owned())),
                    ("min_id", Some("0".to_owned())),
                ],
            ))),
            ..Default::default()
        })));
    }

    let page_params = [
        ("page", Some("true".to_owned())),
        ("max_id", params.max_id.clone()),
        ("min_id", params.min_id.clone()),
    ];

    let next = ((statuses.len() as i64) == LIMIT).then(|| {
        outbox_url(
            state,
            account,
            &[
                ("page", Some("true".to_owned())),
                (
                    "max_id",
                    statuses.last().map(|status| status.id.to_string()),
                ),
            ],
        )
    });

    let prev = (!statuses.is_empty()).then(|| {
        outbox_url(
            state,
            account,
            &[
                ("page", Some("true".to_owned())),
                (
                    "min_id",
                    statuses.first().map(|status| status.id.to_string()),
                ),
            ],
        )
    });

    let mut items = Vec::with_capacity(statuses.len());
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    for status in statuses {
        let doc = if status.reblog_of_id.is_some() {
            crate::app::serializers::ap_hydrate::announce_note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                status,
                now,
            )
            .await?
        } else {
            crate::app::serializers::ap_hydrate::create_note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                status,
                now,
            )
            .await?
        };
        items.push(Node::Document(doc));
    }

    Ok(ap::render(&ap::collection(&Collection {
        id: Some(outbox_url(state, account, &page_params)),
        ordered: true,
        part_of: Some(outbox_url(state, account, &[])),
        prev,
        next,
        items: Some(items),
        ..Default::default()
    })))
}

async fn load_statuses(
    state: &AppState,
    resolved: &Resolved,
    cursor: crate::models::concerns::paginable::Cursor,
) -> AppResult<Vec<crate::models::status::StatusRow>> {
    let account = resolved.account();
    let viewer = resolved.signed_request_account().map(|account| account.id);

    let ids = account_statuses_filter::results_paginated(
        state.reading(),
        account.id,
        viewer,
        account_statuses_filter::Params::default(),
        Audience::Public,
        Scope::default(),
        Pagination {
            limit: LIMIT,
            max_id: cursor.max_id,
            since_id: cursor.since_id,
            min_id: cursor.min_id,
        },
    )
    .await?;

    let mut statuses = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(status) =
            crate::models::status::StatusRow::find_by_id(state.reading(), id).await?
        {
            statuses.push(status);
        }
    }
    Ok(statuses)
}
