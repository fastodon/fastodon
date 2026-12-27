use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use crate::app::controllers::api::v1::collections_controller::require_owner;
use crate::app::services::{
    add_account_to_collection_service, delete_collection_item_service,
    revoke_collection_item_service,
};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;
use crate::models::collection_item::CollectionItem;
use crate::policies::status_policy::{collection_item_revoke, AccountRelationshipPolicy};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/collections/{collection_id}/items", post(create))
        .route(
            "/api/v1/collections/{collection_id}/items/{id}",
            axum::routing::delete(destroy),
        )
        .route(
            "/api/v1/collections/{collection_id}/items/{id}/revoke",
            post(revoke),
        )
}

async fn find_item(
    state: &AppState,
    collection: &Collection,
    id: i64,
) -> AppResult<CollectionItem> {
    let item = CollectionItem::find(state.writing(), id).await?;
    if item.collection_id == collection.id {
        Ok(item)
    } else {
        Err(AppError::NotFound)
    }
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(collection_id): Path<String>,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;
    let collection_id = crate::auth::parse_id(&collection_id)?;

    let collection = Collection::find(state.writing(), collection_id).await?;

    let params = Parameters::from_request(request).await?;
    let Some(raw_account_id) = params.present_string("account_id") else {
        return Ok(
            crate::app::controllers::concerns::api::error_handling::json_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "`account_id` parameter is missing",
            ),
        );
    };
    let account = crate::models::account::find_available(
        state.writing(),
        crate::vendor::ruby_coerce::to_i(&raw_account_id),
    )
    .await?;

    require_owner(&state, &collection, user.account_id).await?;
    let policy =
        AccountRelationshipPolicy::load(state.reading(), account.id, Some(user.account_id)).await?;
    if !policy.feature() {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    let item = add_account_to_collection_service::call(
        state.writing(),
        &mut redis,
        &collection,
        &account,
        &state.runtime.renderer.ctx,
    )
    .await?;

    Ok(Json(json!({
        "collection_item": crate::app::serializers::ap_serializer::render_rest(
            &crate::app::lib::inline_renderer::collection_item_doc(&item),
        )
    }))
    .into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((collection_id, id)): Path<(String, String)>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;
    let collection_id = crate::auth::parse_id(&collection_id)?;

    let collection = Collection::find(state.writing(), collection_id).await?;
    let id = crate::auth::parse_id(&id)?;
    let mut item = find_item(&state, &collection, id).await?;
    require_owner(&state, &collection, user.account_id).await?;

    let mut redis = state.redis.clone();
    delete_collection_item_service::call(
        state.writing(),
        &mut redis,
        &mut item,
        false,
        &state.runtime.renderer.ctx,
    )
    .await?;

    Ok(StatusCode::OK.into_response())
}

pub async fn revoke(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((collection_id, id)): Path<(String, String)>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;
    let collection_id = crate::auth::parse_id(&collection_id)?;

    let collection = Collection::find(state.writing(), collection_id).await?;
    let id = crate::auth::parse_id(&id)?;
    let mut item = find_item(&state, &collection, id).await?;
    if !collection_item_revoke(item.account_id, Some(user.account_id)) {
        return Err(AppError::NotPermitted);
    }

    let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
        loader: &crate::vendor::json_ld::context::NoRemoteContexts,
        authorized_fetch_mode: state.authorized_fetch_mode().await?,
        created: &crate::app::services::activitypub_context::signature_created(chrono::Utc::now()),
    };

    let mut redis = state.redis.clone();
    revoke_collection_item_service::call(
        state.writing(),
        &mut redis,
        &mut item,
        &state.runtime.renderer,
        &payload_context,
    )
    .await?;

    Ok(StatusCode::OK.into_response())
}
