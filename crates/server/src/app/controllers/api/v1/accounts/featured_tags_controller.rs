use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::serializers::ap_serializer;
use crate::app::serializers::rest_serializer as rest;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/featured_tags", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
) -> AppResult<Response> {
    let account_id = crate::auth::parse_id(&account_id)?;
    let Some(account) =
        crate::models::account::find_available_by_id(state.reading(), account_id).await?
    else {
        return Err(AppError::NotFound);
    };

    let documents = if account.decision(false).is_unavailable() {
        Vec::new()
    } else {
        render(&state, &account).await?
    };

    Ok(Json(Value::Array(documents)).into_response())
}

pub async fn render(state: &AppState, account: &AccountRow) -> AppResult<Vec<Value>> {
    let featured =
        crate::models::featured_tag::FeaturedTag::for_account(state.reading(), account.id).await?;
    let tag_ids: Vec<i64> = featured.iter().map(|record| record.tag_id).collect();
    let tags = crate::models::tag::TagRow::find_many(state.reading(), &tag_ids).await?;
    let mut documents = Vec::with_capacity(featured.len());

    for (record, tag) in featured.into_iter().zip(tags) {
        documents.push(ap_serializer::render_rest(&rest::featured_tag(
            &state.runtime.renderer.ctx,
            &rest::FeaturedTag {
                id: record.id,
                name: Some(record.display_name(&tag)),
                account_username: account.username.clone(),
                tag_name: tag.name.clone(),
                statuses_count: record.statuses_count,
                last_status_at: record.last_status_at.map(|at| at.date()),
            },
        )));
    }

    Ok(documents)
}
