use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const LIMIT: i64 = 10;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/peers/search", get(index))
}

pub fn request_body(domain: &str) -> Value {
    json!({
        "query": {
            "function_score": {
                "query": { "prefix": { "domain": domain } },
                "field_value_factor": {
                    "field": "accounts_count",
                    "modifier": "log2p",
                },
            },
        },
        "size": LIMIT,
    })
}

fn response(domains: Value) -> Response {
    let mut response = Json(domains).into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    response
}

pub async fn index(State(state): State<AppState>, RawQuery(raw): RawQuery) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let enabled = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "peers_api_enabled")
        .await?;
    if state.runtime.config.limited_federation_mode || !enabled {
        // `head 404`: no body.
        return Ok(axum::http::StatusCode::NOT_FOUND.into_response());
    }
    let params = crate::vendor::action_controller::Parameters::from_query(raw.as_deref())?;
    let domains = match params.string("q").as_deref() {
        None => Value::Null,
        Some(query) if query.trim().is_empty() => Value::Null,
        Some(query) => {
            let normalized =
                match crate::vendor::addressable_host::normalize_domain(Some(query.trim())) {
                    Ok(Some(domain)) => domain,
                    Ok(None) | Err(_) => {
                        return Ok(response(json!([])));
                    }
                };
            let elasticsearch =
                crate::config::chewy::Elasticsearch::resolve(&state.env, state.rails_env());
            let domains = if elasticsearch.enabled {
                elasticsearch
                    .search_string_ids(
                        &elasticsearch.index_name(crate::app::chewy::Index::Instances.base_name()),
                        &request_body(&normalized),
                    )
                    .await
                    .map_err(|error| AppError::Internal(error.to_string()))?
            } else {
                crate::models::instance::Instance::searchable_domains_starting_with(
                    state.reading(),
                    &normalized,
                    LIMIT,
                )
                .await?
            };
            json!(domains)
        }
    };
    Ok(response(domains))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elasticsearch_request_matches_instances_query() {
        assert_eq!(
            request_body("example"),
            json!({
                "query": {
                    "function_score": {
                        "query": { "prefix": { "domain": "example" } },
                        "field_value_factor": {
                            "field": "accounts_count",
                            "modifier": "log2p",
                        },
                    },
                },
                "size": 10,
            })
        );
        let response = response(Value::Null);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .unwrap(),
            "application/json"
        );
        assert_eq!(response.headers().get("vary").unwrap(), "");
        assert_eq!(
            response.extensions().get::<caching_concern::CachePolicy>(),
            Some(&caching_concern::CachePolicy::EvenIfAuthenticated)
        );
    }
}
