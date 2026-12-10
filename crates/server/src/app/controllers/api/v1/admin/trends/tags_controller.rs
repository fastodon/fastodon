use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::api::v1::trends::{base_controller, tags_controller};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::tag::TagRow;
use crate::policies;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/trends/tags", get(index))
        .route("/api/v1/admin/trends/tags/{id}/approve", post(approve))
        .route("/api/v1/admin/trends/tags/{id}/reject", post(reject))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    admin_base::authorize_read(&user)?;
    let admin = base_controller::manage_taxonomies(&state, &user).await?;
    tags_controller::show(state, user, raw, false, admin).await
}

pub async fn approve(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, true).await
}

pub async fn reject(
    state: State<AppState>,
    user: OptionalCurrentUser,
    id: Path<String>,
) -> AppResult<Response> {
    review(state, user, id, false).await
}

async fn review(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    trendable: bool,
) -> AppResult<Response> {
    admin_base::authorize_write(&user)?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::tag::review)?;
    let id = crate::auth::parse_id(&id)?;

    let record = TagRow::find(state.reading(), id).await?;
    let record = record
        .update_review(
            state.writing(),
            None,
            None,
            Some(Some(trendable)),
            None,
            chrono::Utc::now().naive_utc(),
        )
        .await?;

    let mut redis = state.redis.clone();
    let history = record
        .history()
        .as_json(&mut redis, chrono::Utc::now())
        .await?;
    let trendable_by_default = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;

    let viewer = match user.resource_owner().map(|user| user.account_id) {
        None => None,
        Some(account_id) => Some(rest_serializer::TagViewer {
            following: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM tag_follows WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(record.id)
            .bind(account_id)
            .fetch_one(state.reading())
            .await?,
            featuring: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM featured_tags WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(record.id)
            .bind(account_id)
            .fetch_one(state.reading())
            .await?,
        }),
    };

    Ok(Json(ap_serializer::render_rest(&rest_serializer::admin_tag(
        &state.runtime.renderer.ctx,
        &rest_serializer::AdminTag {
            tag: rest_serializer::FullTag {
                id: record.id,
                display_name: Some(record.display_name().to_owned()),
                name: record.name.clone(),
                history,
                viewer,
            },
            trendable: record.is_trendable(trendable_by_default),
            usable: record.is_usable(),
            requires_review: record.decision_requires_review(),
            listable: record.is_listable(),
        },
    )))
    .into_response())
}
