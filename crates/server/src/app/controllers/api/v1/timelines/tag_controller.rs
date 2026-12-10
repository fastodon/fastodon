use crate::app::controllers::concerns::api::pagination::param_truthy;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::timelines::{base_controller, topic_controller};
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_STATUSES_LIMIT,
};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::public_feed::{self, Audience, Extra, Options, TagScopes, LIMIT_PER_MODE};
use crate::models::tag::TagRow;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/timelines/tag/{id}", get(show))
}

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| matches!(key.as_str(), "local" | "limit" | "only_media"))
        .collect()
}

fn names(pairs: &[(String, String)], name: &str) -> Vec<String> {
    let bracketed = format!("{name}[]");
    pairs
        .iter()
        .filter(|(key, _)| key == name || *key == bracketed)
        .map(|(_, value)| value.clone())
        .take(LIMIT_PER_MODE)
        .collect()
}

async fn tag_ids(state: &AppState, names: &[String]) -> AppResult<Vec<i64>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    Ok(TagRow::matching_names(state.reading(), names)
        .await?
        .into_iter()
        .map(|tag| tag.id)
        .collect())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;

    let pairs = query_pairs(raw.as_deref());
    let options = Options {
        with_replies: true,
        with_reblogs: true,
        local: param_truthy(&pairs, "local"),
        remote: param_truthy(&pairs, "remote"),
        only_media: param_truthy(&pairs, "only_media"),
    };

    let gate = topic_controller::resolve(
        &state,
        &headers,
        user.into_resource_owner(),
        options,
        "local_topic_feed_access",
        "remote_topic_feed_access",
    )
    .await?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);

    let tag = TagRow::find_normalized(state.reading(), &id).await?;
    let ids = match tag {
        None => Vec::new(),
        Some(tag) => {
            let mut any = vec![id.clone()];
            any.extend(names(&pairs, "any"));
            any.truncate(LIMIT_PER_MODE);
            let mut any_ids = tag_ids(&state, &any).await?;
            if !any_ids.contains(&tag.id) {
                any_ids.push(tag.id);
            }

            let extra = Extra {
                tags: Some(TagScopes {
                    any: any_ids,
                    all: tag_ids(&state, &names(&pairs, "all")).await?,
                    none: tag_ids(&state, &names(&pairs, "none")).await?,
                }),
                ..Extra::default()
            };

            let audience = Audience {
                chosen_languages: &[],
                ..gate.audience()
            };
            match public_feed::build_with(options, audience, &extra, limit, params.cursor()) {
                Some(query) => public_feed::run(state.reading(), query).await?,
                None => Vec::new(),
            }
        }
    };

    let documents = base_controller::render_statuses(&state, &ids, gate.account_id()).await?;

    let mut response = (
        base_controller::pagination_headers(
            &crate::app::lib::inline_renderer::Renderer::shared()
                .routes()
                .api_v1_timelines_tag_url(&id),
            &carried(raw.as_deref()),
            &ids,
        ),
        Json(Value::Array(documents)),
    )
        .into_response();

    if gate.account_id().is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
