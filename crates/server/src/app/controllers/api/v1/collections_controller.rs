use axum::extract::{Path, RawQuery, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::app::lib::validation_error_formatter::ValidationError;
use crate::app::services::{
    create_collection_service, delete_collection_service, update_collection_service,
};
use crate::auth::{CurrentUser, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::collection::Collection;
use crate::policies::status_policy::{AccountRelationshipPolicy, CollectionPolicy};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const DEFAULT_COLLECTIONS_LIMIT: i64 = 40;
pub const MAX_COLLECTIONS_LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/accounts/{account_id}/collections", get(index))
        .route("/api/v1/collections", post(create))
        .route(
            "/api/v1/collections/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

pub fn offset_param(raw: Option<&str>) -> i64 {
    pagination::offset_param(raw).max(0)
}

pub fn offset_headers(
    base_url: &str,
    params: &Params,
    offset: i64,
    limit: i64,
    returned: usize,
    total: i64,
) -> axum::http::HeaderMap {
    let carried = params.carried();

    let next = (offset + (returned as i64) < total).then(|| {
        let mut next = carried.clone();
        next.push(("offset".to_owned(), (offset + limit).to_string()));
        pagination::url_with(base_url, &next)
    });

    let prev = (offset > 0).then(|| {
        let mut prev = carried.clone();
        prev.push(("offset".to_owned(), (offset - limit).max(0).to_string()));
        pagination::url_with(base_url, &prev)
    });

    pagination::headers(next.as_deref(), prev.as_deref())
}

pub fn validation_body(error: &ValidationError) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "error": error.as_json(&crate::app::controllers::concerns::localized::current_locale_from_process()) })),
    )
        .into_response()
}

async fn account_collections(
    pool: &PgPool,
    account_id: i64,
    discoverable_only: bool,
    offset: i64,
    limit: i64,
) -> AppResult<Vec<Collection>> {
    let filter = if discoverable_only {
        " AND discoverable = TRUE"
    } else {
        ""
    };
    Ok(sqlx::query_as::<_, Collection>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM collections WHERE account_id = $1{filter} \
         ORDER BY created_at DESC, id DESC OFFSET $2 LIMIT $3",
        crate::models::collection::COLUMNS
    )))
    .bind(account_id)
    .bind(offset)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

async fn account_collections_count(
    pool: &PgPool,
    account_id: i64,
    discoverable_only: bool,
) -> AppResult<i64> {
    let filter = if discoverable_only {
        " AND discoverable = TRUE"
    } else {
        ""
    };
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM collections WHERE account_id = $1{filter}"
    )))
    .bind(account_id)
    .fetch_one(pool)
    .await?)
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:collections"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let account_id = crate::auth::parse_id(&account_id)?;

    let account = crate::models::account::find_available(state.reading(), account_id).await?;
    if account.suspended_at.is_some() {
        return Err(AppError::NotFound);
    }

    let params = Params::from_query(raw.as_deref());
    let offset = offset_param(raw.as_deref());
    let limit = params.limit(DEFAULT_COLLECTIONS_LIMIT, Some(MAX_COLLECTIONS_LIMIT));
    let discoverable_only = viewer_account_id != Some(account.id);

    let collections = account_collections(
        state.reading(),
        account.id,
        discoverable_only,
        offset,
        limit,
    )
    .await?;
    let total = account_collections_count(state.reading(), account.id, discoverable_only).await?;

    let policy =
        AccountRelationshipPolicy::load(state.reading(), account.id, viewer_account_id).await?;

    let mut documents = Vec::new();
    if policy.index_collections() {
        for collection in &collections {
            documents.push(serialize(&state, collection, viewer_account_id).await?);
        }
    }

    let headers = offset_headers(
        &state
            .runtime
            .renderer
            .ctx
            .routes
            .api_v1_account_collections_url(account.id),
        &params,
        offset,
        limit,
        collections.len(),
        total,
    );

    let mut response = (headers, Json(json!({ "collections": documents }))).into_response();
    if user.resource_owner().is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:collections"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let id = crate::auth::parse_id(&id)?;

    let collection = Collection::find(state.reading(), id).await?;
    let policy = CollectionPolicy::load(
        state.reading(),
        collection.id,
        viewer_account_id,
        viewer_account_id.is_some(),
    )
    .await?;
    if !policy.show() {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let owner = crate::models::account::find(state.reading(), collection.account_id).await?;
    let mut accounts = vec![
        crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &owner,
            viewer_account_id,
        )
        .await?,
    ];
    for item in collection
        .items_for(state.reading(), viewer_account_id)
        .await?
    {
        let Some(item_account_id) = item.account_id else {
            continue;
        };
        let Some(row) =
            crate::models::account::find_by_id(state.reading(), item_account_id).await?
        else {
            continue;
        };
        accounts.push(
            crate::app::lib::inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                renderer,
                &row,
                viewer_account_id,
            )
            .await?,
        );
    }

    let document = crate::app::serializers::rest_serializer::collection_with_accounts(
        &crate::app::serializers::rest_serializer::CollectionWithAccounts {
            collection: collection_doc(&state, &collection, viewer_account_id).await?,
            accounts,
        },
    );

    let mut response = Json(crate::app::serializers::ap_serializer::render_rest(
        &document,
    ))
    .into_response();
    if user.resource_owner().is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;

    let owner = crate::models::account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;
    let mut redis = state.redis.clone();

    let service_params = create_collection_service::Params {
        name: params.string("name"),
        description: params.string("description"),
        language: params.string("language"),
        sensitive: params.bool("sensitive"),
        discoverable: params.bool("discoverable"),
        tag_name: params.string("tag_name"),
        account_ids: params
            .array("account_ids")
            .iter()
            .map(|value| crate::vendor::ruby_coerce::to_i(value))
            .collect(),
    };

    let collection = match create_collection_service::call(
        state.writing(),
        &mut redis,
        &service_params,
        &owner,
        crate::app::helpers::languages_helper::supported_locale_keys(),
        &state.runtime.renderer.ctx,
    )
    .await
    {
        Ok(collection) => collection,
        Err(AppError::RecordInvalid(error)) => return Ok(validation_body(&error)),
        Err(other) => return Err(other),
    };

    let document = collection_doc(&state, &collection, Some(user.account_id)).await?;
    Ok(Json(
        json!({ "collection": crate::app::serializers::ap_serializer::render_rest(&document) }),
    )
    .into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;
    let id = crate::auth::parse_id(&id)?;

    let mut collection = Collection::find(state.writing(), id).await?;
    require_owner(&state, &collection, user.account_id).await?;
    let params = Parameters::from_request(request).await?;

    let mut redis = state.redis.clone();
    let service_params = update_collection_service::Params {
        name: params.string("name"),
        description: params
            .get("description")
            .map(|_| params.string("description")),
        language: params.get("language").map(|_| params.string("language")),
        sensitive: params.bool("sensitive"),
        discoverable: params.bool("discoverable"),
        tag_name: params.get("tag_name").map(|_| params.string("tag_name")),
    };

    match update_collection_service::call(
        state.writing(),
        &mut redis,
        &mut collection,
        &service_params,
        crate::app::helpers::languages_helper::supported_locale_keys(),
        &state.runtime.renderer.ctx,
    )
    .await
    {
        Ok(()) => {}
        Err(AppError::RecordInvalid(error)) => return Ok(validation_body(&error)),
        Err(other) => return Err(other),
    }

    let document = collection_doc(&state, &collection, Some(user.account_id)).await?;
    Ok(Json(
        json!({ "collection": crate::app::serializers::ap_serializer::render_rest(&document) }),
    )
    .into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:collections"])?;
    let id = crate::auth::parse_id(&id)?;

    let collection = Collection::find(state.writing(), id).await?;
    require_owner(&state, &collection, user.account_id).await?;

    let mut redis = state.redis.clone();
    delete_collection_service::call(
        state.writing(),
        &mut redis,
        &collection,
        &state.runtime.renderer.ctx,
    )
    .await?;

    Ok(StatusCode::OK.into_response())
}

pub async fn require_owner(
    state: &AppState,
    collection: &Collection,
    current_account_id: i64,
) -> AppResult<()> {
    let policy = CollectionPolicy::load(
        state.reading(),
        collection.id,
        Some(current_account_id),
        true,
    )
    .await?;
    if policy.owner() {
        Ok(())
    } else {
        Err(AppError::NotPermitted)
    }
}

pub async fn collection_doc(
    state: &AppState,
    collection: &Collection,
    viewer_account_id: Option<i64>,
) -> AppResult<crate::app::serializers::ap_serializer::Doc> {
    crate::app::lib::inline_renderer::collection_doc(
        state.reading(),
        &state.runtime.renderer,
        collection.id,
        viewer_account_id,
    )
    .await?
    .ok_or(AppError::NotFound)
}

async fn serialize(
    state: &AppState,
    collection: &Collection,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    Ok(crate::app::serializers::ap_serializer::render_rest(
        &collection_doc(state, collection, viewer_account_id).await?,
    ))
}
