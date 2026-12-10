use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::app::presenters::tag_relationships_presenter::TagRelationships;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::tag::TagRow;
use crate::AppState;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer};

pub const TAGS_LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/followed_tags", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["follow", "read", "read:follows"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let limit = params.limit(TAGS_LIMIT, None);
    let page = crate::models::concerns::paginable::to_a_paginated_by_id_on(
        "tag_follows.id",
        limit,
        params.cursor(),
        2,
    );

    let sql = format!(
        "SELECT tag_follows.id, tag_follows.tag_id FROM tag_follows \
         JOIN tags ON tags.id = tag_follows.tag_id \
         WHERE tag_follows.account_id = $1{}",
        page.sql
    );

    let mut query =
        sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let mut rows = query.fetch_all(state.reading()).await?;
    if page.reverse_after_fetch {
        rows.reverse();
    }

    let tag_ids: Vec<i64> = rows.iter().map(|(_, tag_id)| *tag_id).collect();
    let tags = TagRow::find_many(state.reading(), &tag_ids).await?;
    let relationships = TagRelationships::load(
        state.reading(),
        &tags,
        Some(user.account_id),
        Default::default(),
        Default::default(),
    )
    .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let mut documents = Vec::with_capacity(tags.len());
    for tag in &tags {
        let history = tag.history().as_json(&mut redis, now).await?;
        documents.push(ap_serializer::render_rest(&rest_serializer::full_tag(
            &renderer.ctx,
            &rest_serializer::FullTag {
                id: tag.id,
                display_name: Some(tag.display_name().to_owned()),
                name: tag.name.clone(),
                history,
                viewer: Some(relationships.viewer(tag.id)),
            },
        )));
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let window = pagination::window(
        &renderer.routes().api_v1_followed_tags_url(),
        &params,
        &ids,
        limit,
        false,
    );

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}
