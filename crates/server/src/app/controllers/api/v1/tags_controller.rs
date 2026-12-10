use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::rate_limit_headers::override_rate_limit_headers;
use crate::app::lib::rate_limiter::Family;
use crate::app::services::activitypub_context;
use crate::auth::{CurrentUser, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::tag::{self, TagRow};
use crate::models::tag_follow::TagFollow;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/tags/{id}", get(show))
        .route("/api/v1/tags/{id}/follow", post(follow))
        .route("/api/v1/tags/{id}/unfollow", post(unfollow))
        .route("/api/v1/tags/{id}/feature", post(feature))
        .route("/api/v1/tags/{id}/unfeature", post(unfeature))
}

pub enum Resolved {
    Persisted(TagRow),
    Unsaved(String),
}

impl Resolved {
    pub fn id(&self) -> i64 {
        match self {
            Resolved::Persisted(row) => row.id,
            Resolved::Unsaved(_) => 0,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Resolved::Persisted(row) => &row.name,
            Resolved::Unsaved(name) => name,
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Resolved::Persisted(row) => row.display_name(),
            Resolved::Unsaved(name) => name,
        }
    }

    pub fn row(&self) -> Option<&TagRow> {
        match self {
            Resolved::Persisted(row) => Some(row),
            Resolved::Unsaved(_) => None,
        }
    }
}

pub async fn set_or_create_tag(state: &AppState, id: &str) -> AppResult<Resolved> {
    if !tag::matches_name_pattern(id) {
        return Err(AppError::NotFound);
    }
    Ok(match TagRow::find_normalized(state.reading(), id).await? {
        Some(row) => Resolved::Persisted(row),
        None => Resolved::Unsaved(id.to_owned()),
    })
}

pub async fn serialize(
    state: &AppState,
    resolved: &Resolved,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let history = crate::models::trends_history::History::new("tags", resolved.id())
        .as_json(&mut redis, chrono::Utc::now())
        .await?;

    let viewer = match viewer_account_id {
        None => None,
        Some(account_id) => Some(rest_serializer::TagViewer {
            following: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM tag_follows WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(resolved.id())
            .bind(account_id)
            .fetch_one(state.reading())
            .await?,
            featuring: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM featured_tags WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(resolved.id())
            .bind(account_id)
            .fetch_one(state.reading())
            .await?,
        }),
    };

    let mut json = ap_serializer::render_rest(&rest_serializer::full_tag(
        &renderer.ctx,
        &rest_serializer::FullTag {
            id: resolved.id(),
            display_name: Some(resolved.display_name().to_owned()),
            name: resolved.name().to_owned(),
            history,
            viewer,
        },
    ));
    // `object.id.to_s` of a `Tag.new` that was never saved: nil, so an empty string.
    if matches!(resolved, Resolved::Unsaved(_)) {
        json["id"] = Value::String(String::new());
    }
    Ok(json)
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let resolved = set_or_create_tag(&state, &id).await?;

    let mut response = Json(serialize(&state, &resolved, viewer_account_id).await?).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

pub async fn follow(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:follows"])?;

    let resolved = set_or_create_tag(&state, &id).await?;
    let mut redis = state.redis.clone();

    let row = match resolved {
        Resolved::Persisted(row) => row,
        Resolved::Unsaved(name) => {
            TagRow::find_or_create_by_names(state.writing(), &[name.as_str()])
                .await?
                .into_iter()
                .next()
                .ok_or(AppError::NotFound)?
        }
    };

    if TagFollow::find_by_pair(state.reading(), user.account_id, row.id)
        .await?
        .is_none()
    {
        TagFollow::create(state.writing(), &mut redis, user.account_id, row.id, true).await?;
    }

    let resolved = Resolved::Persisted(row);
    let document = serialize(&state, &resolved, Some(user.account_id)).await?;
    let mut response = Json(document).into_response();
    override_rate_limit_headers(&mut response, &state, user.account_id, Family::Follows).await?;
    Ok(response)
}

pub async fn unfollow(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:follows"])?;

    let resolved = set_or_create_tag(&state, &id).await?;
    let mut redis = state.redis.clone();

    if let Some(row) = resolved.row() {
        if let Some(follow) =
            TagFollow::find_by_pair(state.reading(), user.account_id, row.id).await?
        {
            follow.destroy(state.writing()).await?;
        }
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::tag_unmerge(),
            vec![Value::from(row.id), Value::from(user.account_id)],
        )
        .await?;
    }

    Ok(Json(
        serialize(&state, &resolved, Some(user.account_id)).await?,
    ))
}

pub async fn feature(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;

    let resolved = set_or_create_tag(&state, &id).await?;
    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let created = activitypub_context::signature_created(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let authorized_fetch_mode = state.authorized_fetch_mode().await?;

    let context = crate::app::services::create_featured_tag_service::PayloadContext {
        serializer: &runtime.renderer.ctx,
        loader: &loader,
        authorized_fetch_mode,
        created: &created,
    };
    let name_or_tag = match resolved.row() {
        Some(row) => crate::app::services::create_featured_tag_service::NameOrTag::Tag(row),
        None => crate::app::services::create_featured_tag_service::NameOrTag::Name(resolved.name()),
    };
    crate::app::services::create_featured_tag_service::call(
        state.writing(),
        &mut redis,
        &account,
        name_or_tag,
        false,
        &context,
    )
    .await?;

    let resolved = set_or_create_tag(&state, &id).await?;
    Ok(Json(
        serialize(&state, &resolved, Some(user.account_id)).await?,
    ))
}

pub async fn unfeature(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;

    let resolved = set_or_create_tag(&state, &id).await?;
    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let created = activitypub_context::signature_created(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();

    if let Some(row) = resolved.row() {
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
            crate::app::services::remove_featured_tag_service::FeaturedTagOrTag::Tag(row),
            &context,
        )
        .await?;
    }

    Ok(Json(
        serialize(&state, &resolved, Some(user.account_id)).await?,
    ))
}
