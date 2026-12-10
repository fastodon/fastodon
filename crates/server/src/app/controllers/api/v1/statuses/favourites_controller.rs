use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::favourite::Favourite;
use crate::models::status::StatusRow;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/favourite", post(create))
        .route("/api/v1/statuses/{status_id}/unfavourite", post(destroy))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["write", "write:favourites"])?;

    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();

    crate::app::services::favourite_service::call(
        state.writing(),
        &mut redis,
        &account,
        &status,
        chrono::Utc::now(),
        |favourite| {
            crate::app::serializers::ap_serializer::render(
                &crate::app::serializers::ap_serializer::like(
                    &renderer.ctx,
                    &crate::app::serializers::ap_serializer::Like {
                        id: favourite.id,
                        account: crate::app::lib::inline_renderer::account_ref(&account),
                        status: crate::app::lib::inline_renderer::status_ref(
                            &status, &author, None,
                        ),
                    },
                ),
            )
            .to_string()
        },
    )
    .await?;

    Ok(Json(
        base_controller::render_status(&state, status.id, user.account_id, &Overrides::default())
            .await?,
    ))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:favourites"])?;
    let status_id = crate::auth::parse_id(&status_id)?;

    let mut redis = state.redis.clone();
    let favourite = Favourite::find_by_pair(state.reading(), user.account_id, status_id).await?;

    let (status, count) = match favourite {
        Some(favourite) => {
            let status = StatusRow::find(state.reading(), favourite.status_id).await?;
            let count = (favourites_count(&state, status.id).await? - 1).max(0);
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::unfavourite(),
                vec![Value::from(user.account_id), Value::from(status.id)],
            )
            .await?;
            (status, count)
        }
        None => {
            let status =
                base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
            let count = favourites_count(&state, status.id).await?;
            (status, count)
        }
    };

    Ok(Json(
        base_controller::render_status(
            &state,
            status.id,
            user.account_id,
            &Overrides {
                favourited: Some(false),
                favourites_count: Some(count),
                ..Overrides::default()
            },
        )
        .await?,
    ))
}

async fn favourites_count(state: &AppState, status_id: i64) -> AppResult<i64> {
    Ok(
        crate::models::status_stat::StatusStat::find_by_status(state.reading(), status_id)
            .await?
            .map(|stat| stat.counters().favourites_count)
            .unwrap_or(0),
    )
}
