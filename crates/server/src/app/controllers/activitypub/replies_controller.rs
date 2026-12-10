use crate::app::controllers::concerns::api::pagination::param_truthy;
use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::activitypub::likes_controller::set_status;
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const DESCENDANTS_LIMIT: i64 = 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/statuses/{status_id}/replies",
            get(index_by_username),
        )
        .route(
            "/ap/users/{account_id}/statuses/{status_id}/replies",
            get(index_by_account_id),
        )
}

async fn index_by_username(
    State(state): State<AppState>,
    Path((username, status_id)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::Username(&username),
        &status_id,
        raw.as_deref(),
        &env,
    )
    .await
}

async fn index_by_account_id(
    State(state): State<AppState>,
    Path((account_id, status_id)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    index(
        &state,
        Param::IdString(&account_id),
        &status_id,
        raw.as_deref(),
        &env,
    )
    .await
}

async fn index(
    state: &AppState,
    param: Param<'_>,
    status_id: &str,
    raw_query: Option<&str>,
    env: &RequestEnv,
) -> AppResult<Response> {
    let resolved =
        match base_controller::resolve(state, env, Some(param), &Options::default()).await? {
            Ok(resolved) => resolved,
            Err(response) => return Ok(response),
        };

    let Some(status) = set_status(state, &resolved, status_id).await? else {
        return Err(AppError::Status(404));
    };

    let pairs = pagination::query_pairs(raw_query);
    let page_requested = param_truthy(&pairs, "page");
    let only_other_accounts = param_truthy(&pairs, "only_other_accounts");
    let min_id = Params::from_query(raw_query)
        .min_id
        .as_deref()
        .map(crate::vendor::ruby_coerce::to_i);

    let account = resolved.account();
    let replies = load_replies(state, account.id, status.id, only_other_accounts, min_id).await?;

    let uris = &state.runtime.renderer.ctx.uris;
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let reference = crate::app::lib::inline_renderer::status_ref(&status, &author, None);

    let base_uri = uris
        .replies_uri_for(
            &reference,
            crate::app::lib::activitypub_tag_manager::RepliesPage::None,
        )
        .ok();
    let page_uri = base_uri.as_ref().map(|uri| {
        crate::config::routes::with_query(
            uri,
            &[
                (
                    "only_other_accounts",
                    only_other_accounts.then(|| "true".to_owned()),
                ),
                ("min_id", min_id.map(|id| id.to_string())),
                ("page", Some("true".to_owned())),
            ],
        )
    });

    let next = next_page(
        base_uri.as_deref(),
        &replies,
        account.id,
        only_other_accounts,
    );

    let mut items = Vec::with_capacity(replies.len());
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    for reply in &replies {
        if reply.is_local() {
            let note = crate::app::serializers::ap_hydrate::note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                reply,
                now,
            )
            .await?;
            items.push(Node::Document(ap::note(&state.runtime.renderer.ctx, &note)));
        } else {
            match &reply.uri {
                Some(uri) => items.push(Node::Text(uri.clone())),
                None => items.push(Node::Null),
            }
        }
    }

    let part_of = if account.is_numeric_ap_id() {
        state
            .runtime
            .renderer
            .ctx
            .routes
            .ap_account_status_replies_url(account.id, status.id)
    } else {
        state
            .runtime
            .renderer
            .ctx
            .routes
            .account_status_replies_url(&account.username, status.id)
    };

    let page = Collection {
        id: page_uri,
        ordered: false,
        part_of: Some(part_of),
        next,
        items: Some(items),
        ..Default::default()
    };

    let json = if page_requested {
        ap::render(&ap::collection(&page))
    } else {
        ap::render(&ap::collection(&Collection {
            id: base_uri,
            ordered: false,
            first: Some(Node::Document(ap::collection(&page))),
            ..Default::default()
        }))
    };

    let mut response = base_controller::render(&json);
    let public = status.decision().is_distributable() && resolved.public_fetch_mode();
    base_controller::expires_in(&mut response, 0, public);
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}

fn next_page(
    base_uri: Option<&str>,
    replies: &[StatusRow],
    account_id: i64,
    only_other_accounts: bool,
) -> Option<String> {
    let base_uri = base_uri?;
    let last = replies.last();

    if only_other_accounts {
        if (replies.len() as i64) < DESCENDANTS_LIMIT {
            return None;
        }
        return Some(crate::config::routes::with_query(
            base_uri,
            &[
                ("page", Some("true".to_owned())),
                ("min_id", last.map(|reply| reply.id.to_string())),
                ("only_other_accounts", Some("true".to_owned())),
            ],
        ));
    }

    let next_only_other_accounts = last.is_none_or(|reply| reply.account_id != account_id)
        || (replies.len() as i64) < DESCENDANTS_LIMIT;

    Some(crate::config::routes::with_query(
        base_uri,
        &[
            ("page", Some("true".to_owned())),
            (
                "min_id",
                if next_only_other_accounts {
                    None
                } else {
                    last.map(|reply| reply.id.to_string())
                },
            ),
            (
                "only_other_accounts",
                next_only_other_accounts.then(|| "true".to_owned()),
            ),
        ],
    ))
}

async fn load_replies(
    state: &AppState,
    account_id: i64,
    status_id: i64,
    only_other_accounts: bool,
    min_id: Option<i64>,
) -> AppResult<Vec<StatusRow>> {
    let columns = crate::models::status::COLUMNS;
    let page = crate::models::concerns::paginable::paginate_by_min_id_on(
        "statuses.id",
        DESCENDANTS_LIMIT,
        min_id,
        None,
        3,
    );

    let scope = if only_other_accounts {
        "JOIN accounts ON accounts.id = statuses.account_id \
         WHERE statuses.account_id <> $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL"
    } else {
        "WHERE statuses.account_id = $1"
    };

    let sql = format!(
        "SELECT {columns} FROM statuses {scope} \
         AND statuses.visibility IN (0, 1) AND statuses.in_reply_to_id = $2{}",
        page.sql
    );

    let mut query = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(&*sql))
        .bind(account_id)
        .bind(status_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    Ok(query.fetch_all(state.reading()).await?)
}
