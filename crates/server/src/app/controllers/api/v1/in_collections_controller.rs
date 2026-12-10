use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use sqlx::PgPool;

use crate::app::controllers::api::v1::collections_controller::{
    collection_doc, offset_headers, offset_param, DEFAULT_COLLECTIONS_LIMIT,
};
use crate::app::controllers::concerns::api::pagination::Params;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;
use crate::policies::status_policy::AccountRelationshipPolicy;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/in_collections", get(index))
}

async fn featured_in_collections(
    pool: &PgPool,
    account_id: i64,
    offset: i64,
    limit: i64,
) -> AppResult<Vec<Collection>> {
    Ok(sqlx::query_as::<_, Collection>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM collections \
         INNER JOIN collection_items ON collection_items.collection_id = collections.id \
         WHERE collection_items.account_id = $1 \
         ORDER BY collection_items.id ASC OFFSET $2 LIMIT $3",
        crate::models::collection::COLUMNS
            .split(", ")
            .map(|column| format!("collections.{column}"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
    .bind(account_id)
    .bind(offset)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

async fn featured_in_collections_count(pool: &PgPool, account_id: i64) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM collections \
         INNER JOIN collection_items ON collection_items.collection_id = collections.id \
         WHERE collection_items.account_id = $1",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await?)
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:collections"])?;
    let account_id = crate::auth::parse_id(&account_id)?;

    let account = crate::models::account::find_available(state.reading(), account_id).await?;

    let params = Params::from_query(raw.as_deref());
    let offset = offset_param(raw.as_deref());
    let limit = params.limit(DEFAULT_COLLECTIONS_LIMIT, None);

    let collections = featured_in_collections(state.reading(), account.id, offset, limit).await?;
    let total = featured_in_collections_count(state.reading(), account.id).await?;

    let policy =
        AccountRelationshipPolicy::load(state.reading(), account.id, Some(user.account_id)).await?;
    if !policy.index_featured_in_collections() {
        return Err(AppError::NotPermitted);
    }

    let mut documents = Vec::with_capacity(collections.len());
    for collection in &collections {
        documents.push(crate::app::serializers::ap_serializer::render_rest(
            &collection_doc(&state, collection, Some(user.account_id)).await?,
        ));
    }

    let headers = offset_headers(
        &state
            .runtime
            .renderer
            .ctx
            .routes
            .api_v1_account_in_collections_url(account.id),
        &params,
        offset,
        limit,
        collections.len(),
        total,
    );

    Ok((headers, Json(json!({ "collections": documents }))).into_response())
}
