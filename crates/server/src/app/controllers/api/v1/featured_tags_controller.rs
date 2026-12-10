use axum::extract::{Path, Request, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::serializers::ap_serializer;
use crate::app::serializers::rest_serializer as rest;
use crate::app::services::activitypub_context;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::featured_tag::FeaturedTag;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/featured_tags", get(index).post(create))
        .route("/api/v1/featured_tags/{id}", axum::routing::delete(destroy))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;

    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let records =
        FeaturedTag::for_account_by_statuses_count(state.reading(), user.account_id).await?;

    let mut documents = Vec::with_capacity(records.len());
    for record in &records {
        documents.push(serialize(&state, &account, record).await?);
    }
    Ok(Json(Value::Array(documents)))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;

    let account = crate::models::account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;
    let name = params.require_string("name")?;
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let created = activitypub_context::signature_created(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();

    let context = crate::app::services::create_featured_tag_service::PayloadContext {
        serializer: &runtime.renderer.ctx,
        loader: &loader,
        authorized_fetch_mode: state.authorized_fetch_mode().await?,
        created: &created,
    };
    let outcome = crate::app::services::create_featured_tag_service::call(
        state.writing(),
        &mut redis,
        &account,
        crate::app::services::create_featured_tag_service::NameOrTag::Name(&name),
        true,
        &context,
    )
    .await?;

    let featured_tag = match outcome {
        crate::app::services::create_featured_tag_service::Outcome::Persisted {
            featured_tag,
            ..
        } => featured_tag,
        crate::app::services::create_featured_tag_service::Outcome::Invalid { error, .. } => {
            return Err(crate::error::AppError::Validation(error));
        }
    };

    Ok(Json(serialize(&state, &account, &featured_tag).await?))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;
    let id = crate::auth::parse_id(&id)?;

    let featured_tag = FeaturedTag::find_for_account(state.writing(), user.account_id, id).await?;
    let account = crate::models::account::find(state.writing(), user.account_id).await?;
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let created = activitypub_context::signature_created(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();

    let context = crate::app::services::remove_featured_tag_service::PayloadContext {
        serializer: &runtime.renderer.ctx,
        loader: &loader,
        authorized_fetch_mode: state.authorized_fetch_mode().await?,
        created: &created,
    };
    crate::app::services::remove_featured_tag_service::call(
        state.writing(),
        &mut redis,
        &account,
        crate::app::services::remove_featured_tag_service::FeaturedTagOrTag::FeaturedTag(
            &featured_tag,
        ),
        &context,
    )
    .await?;

    Ok(Json(json!({})))
}

pub async fn serialize(
    state: &AppState,
    account: &AccountRow,
    record: &FeaturedTag,
) -> AppResult<Value> {
    let tag = crate::models::tag::TagRow::find(state.reading(), record.tag_id).await?;
    Ok(ap_serializer::render_rest(&rest::featured_tag(
        &state.runtime.renderer.ctx,
        &rest::FeaturedTag {
            id: record.id,
            name: Some(record.display_name(&tag)),
            account_username: account.username.clone(),
            tag_name: tag.name.clone(),
            statuses_count: record.statuses_count,
            last_status_at: record.last_status_at.map(|at| at.date()),
        },
    )))
}
