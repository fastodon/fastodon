use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::query_pairs;
use crate::app::serializers::oembed_serializer::{self, OEmbed};
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/oembed", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    let pairs = query_pairs(raw.as_deref());
    let value =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let renderer = &state.runtime.renderer;
    let url = value("url").unwrap_or_default();
    let id = crate::app::lib::status_finder::status_id(url, &renderer.tag_manager)
        .map_err(|_| AppError::NotFound)?;

    let status = crate::models::status::StatusRow::find(
        state.reading(),
        crate::vendor::ruby_coerce::to_i(&id),
    )
    .await?;
    if !status.is_distributable() {
        return Err(AppError::NotFound);
    }

    let account = crate::models::account::find(state.reading(), status.account_id).await?;
    let document = oembed_serializer::serialize(
        renderer,
        &OEmbed {
            status_id: status.id,
            username: &account.username,
            display_name: &account.display_name,
            pretty_acct: &account.pretty_acct(),
            width: value("maxwidth"),
            height: value("maxheight"),
        },
    )?;

    Ok(Json(document))
}
