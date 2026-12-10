use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::app::services::{authorize_follow_service, reject_follow_service};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/follow_requests", get(index))
        .route("/api/v1/follow_requests/{id}/authorize", post(authorize))
        .route("/api/v1/follow_requests/{id}/reject", post(reject))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["follow", "read", "read:follows"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let cursor = params.cursor();
    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        "follow_requests.id",
        limit,
        cursor.max_id,
        cursor.since_id,
        2,
    );

    let sql = format!(
        "SELECT follow_requests.id, follow_requests.account_id FROM follow_requests \
         JOIN accounts ON accounts.id = follow_requests.account_id \
         WHERE follow_requests.target_account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL{}",
        page.sql
    );

    let mut query =
        sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());
    let requester_ids: Vec<i64> = rows.iter().map(|(_, requester_id)| *requester_id).collect();
    for requester in account::find_by_ids(state.reading(), &requester_ids).await? {
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &requester,
            None,
        )
        .await?;
        documents.push(ap_serializer::render_rest(&doc));
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let window = pagination::window(
        &renderer.routes().api_v1_follow_requests_url(),
        &params,
        &ids,
        limit,
        false,
    );

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}

pub async fn authorize(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:follows"])?;
    let id = crate::auth::parse_id(&id)?;

    let source = account::find(state.reading(), id).await?;
    let target = account::find(state.reading(), user.account_id).await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();

    authorize_follow_service::call(
        state.writing(),
        &mut redis,
        &source,
        &target,
        &authorize_follow_service::Options::default(),
        &renderer.ctx,
    )
    .await?;

    if let Some(follow) =
        crate::models::follow::Follow::find_by_pair(state.reading(), source.id, target.id).await?
    {
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::local_notification(),
            vec![
                Value::from(target.id),
                Value::from(follow.id),
                Value::from("Follow"),
                Value::from("follow"),
            ],
        )
        .await?;
    }

    render_relationship(&state, &user, id).await
}

pub async fn reject(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:follows"])?;
    let id = crate::auth::parse_id(&id)?;

    let source = account::find(state.reading(), id).await?;
    let target = account::find(state.reading(), user.account_id).await?;
    let mut redis = state.redis.clone();
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();

    reject_follow_service::call(state.writing(), &mut redis, &source, &target, |request| {
        crate::app::serializers::ap_serializer::render(
            &crate::app::serializers::ap_serializer::reject_follow(
                &renderer.ctx,
                &crate::app::serializers::ap_serializer::Relation {
                    uri: request.uri.clone(),
                    id: request.id,
                    account: crate::app::lib::inline_renderer::account_ref(&source),
                    target_account: crate::app::lib::inline_renderer::account_ref(&target),
                },
            ),
        )
        .to_string()
    })
    .await?;

    render_relationship(&state, &user, id).await
}

async fn render_relationship(
    state: &AppState,
    user: &CurrentUser,
    account_id: i64,
) -> AppResult<Json<Value>> {
    let row: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, domain FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_optional(state.reading())
            .await?;
    let accounts: Vec<_> = row
        .into_iter()
        .map(|(id, domain)| {
            crate::app::presenters::account_relationships_presenter::AccountReference { id, domain }
        })
        .collect();

    let mut redis = state.redis.clone();
    let relationships = crate::app::presenters::account_relationships_presenter::AccountRelationships::load(
        state.reading(),
        &mut redis,
        &accounts,
        user.account_id,
        crate::app::presenters::account_relationships_presenter::AccountRelationshipOverrides::default(),
    )
    .await?;

    Ok(Json(ap_serializer::render_rest(
        &rest_serializer::relationship(&relationships.relationship(account_id)),
    )))
}
