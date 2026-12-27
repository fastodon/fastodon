use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, VARY};
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::cache_concern;
use crate::auth;
use crate::error::AppResult;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::AppState;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer};

pub const CACHE_KEY: &str = "api/v1/custom_emojis/index";
pub const EXPIRES_IN: i64 = cache_concern::DEFAULT_EXPIRES_IN;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/custom_emojis", get(index))
}

pub async fn index(State(state): State<AppState>) -> AppResult<Response> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let pool = state.reading().clone();
    let mut redis = state.redis.clone();
    let body = cache_concern::render_with_cache(&mut redis, CACHE_KEY, EXPIRES_IN, || async move {
        let rows = CustomEmojiRow::listed(&pool).await?;
        let mut documents = Vec::with_capacity(rows.len());
        for row in &rows {
            let attachment = row.image_attachment();
            documents.push(ap_serializer::render_rest(&rest_serializer::custom_emoji(
                &renderer.ctx,
                &rest_serializer::CustomEmoji {
                    shortcode: Some(row.shortcode.clone()),
                    url: attachment
                        .url(&renderer.paperclip, None, Default::default())
                        .unwrap_or_default(),
                    static_url: attachment
                        .url(&renderer.paperclip, Some("static"), Default::default())
                        .unwrap_or_default(),
                    visible_in_picker: Some(row.visible_in_picker),
                    category: category(&pool, row.category_id, row.id).await?,
                },
            )));
        }
        Ok(crate::vendor::active_support_json::encode(&Value::Array(
            documents,
        )))
    })
    .await?;

    let mut response = (
        [(
            CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        body,
    )
        .into_response();
    if !auth::disallow_unauthenticated_api_access(
        &state.env,
        state.runtime.config.limited_federation_mode,
    ) {
        response
            .headers_mut()
            .insert(VARY, HeaderValue::from_static(""));
        caching_concern::cache_even_if_authenticated(&mut response);
    }
    Ok(response)
}

async fn category(
    pool: &sqlx::PgPool,
    category_id: Option<i64>,
    emoji_id: i64,
) -> AppResult<Option<rest_serializer::CustomEmojiCategory>> {
    let Some(category_id) = category_id else {
        return Ok(None);
    };
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT name, featured_emoji_id FROM custom_emoji_categories WHERE id = $1")
            .bind(category_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(
        |(name, featured_emoji_id)| rest_serializer::CustomEmojiCategory {
            name: Some(name),
            featured: featured_emoji_id == Some(emoji_id),
        },
    ))
}
