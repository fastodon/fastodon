use crate::error::{AppError, AppResult};
use crate::models::status::StatusRow;
use crate::policies::status_policy::StatusPolicyFacts;
use crate::AppState;

pub async fn set_status(
    state: &AppState,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<StatusRow> {
    let Some(status) = StatusRow::find_kept(state.writing(), status_id).await? else {
        return Err(AppError::NotFound);
    };

    let policy = StatusPolicyFacts::load(state.writing(), status.id, viewer_account_id).await?;
    if !policy.show() {
        return Err(AppError::NotFound);
    }

    Ok(status)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Overrides {
    pub favourited: Option<bool>,
    pub reblogged: Option<bool>,
    pub muted: Option<bool>,
    pub bookmarked: Option<bool>,
    pub pinned: Option<bool>,
    pub favourites_count: Option<i64>,
    pub reblogs_count: Option<i64>,
}

pub fn apply_overrides(payload: &mut serde_json::Value, overrides: &Overrides) {
    let Some(map) = payload.as_object_mut() else {
        return;
    };

    for (key, value) in [
        ("favourited", overrides.favourited),
        ("reblogged", overrides.reblogged),
        ("muted", overrides.muted),
        ("bookmarked", overrides.bookmarked),
        ("pinned", overrides.pinned),
    ] {
        if let Some(value) = value {
            map.insert(key.to_owned(), serde_json::Value::Bool(value));
        }
    }

    for (key, value) in [
        ("favourites_count", overrides.favourites_count),
        ("reblogs_count", overrides.reblogs_count),
    ] {
        if let Some(value) = value {
            map.insert(key.to_owned(), serde_json::Value::from(value));
        }
    }
}

/// `render json: @status, serializer: REST::StatusSerializer` for `viewer_account_id`, or
/// signed out from `anonymous_pool`.
pub async fn render_status_for(
    state: &AppState,
    anonymous_pool: &sqlx::PgPool,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<serde_json::Value> {
    match viewer_account_id {
        Some(account_id) => {
            render_status(state, status_id, account_id, &Overrides::default()).await
        }
        None => {
            crate::app::lib::inline_renderer::render_status(
                anonymous_pool,
                &mut state.redis.clone(),
                &state.runtime.renderer,
                status_id,
            )
            .await
        }
    }
}

pub async fn render_status(
    state: &AppState,
    status_id: i64,
    account_id: i64,
    overrides: &Overrides,
) -> AppResult<serde_json::Value> {
    let mut redis = state.redis.clone();
    let mut payload = crate::app::lib::status_cache_hydrator::render(
        state.writing(),
        &mut redis,
        &state.runtime.renderer,
        status_id,
        account_id,
        chrono::Utc::now(),
    )
    .await?;
    apply_overrides(&mut payload, overrides);
    Ok(payload)
}
