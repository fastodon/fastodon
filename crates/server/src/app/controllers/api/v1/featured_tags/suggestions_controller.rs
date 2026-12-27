use std::collections::HashMap;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const RECENT_TAGS_LIMIT: usize = 10;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/featured_tags/suggestions", get(index))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;
    let mut tags =
        crate::models::tag::TagRow::suggestions_for_account(state.reading(), user.account_id)
            .await?;
    tags.truncate(RECENT_TAGS_LIMIT);
    let relationships =
        crate::app::presenters::tag_relationships_presenter::TagRelationships::load(
            state.reading(),
            &tags,
            Some(user.account_id),
            HashMap::new(),
            HashMap::new(),
        )
        .await?;
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut documents = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag_id = tag.id;
        let history = tag.history().as_json(&mut redis, now).await?;
        let display_name = tag.display_name().to_owned();
        let name = tag.name;
        let record = rest_serializer::FullTag {
            id: Some(tag_id),
            display_name: Some(display_name),
            name,
            history,
            viewer: Some(relationships.viewer(tag_id)),
        };
        documents.push(ap_serializer::render_rest(&rest_serializer::full_tag(
            &renderer.ctx,
            &record,
        )));
    }
    Ok(Json(Value::Array(documents)))
}
