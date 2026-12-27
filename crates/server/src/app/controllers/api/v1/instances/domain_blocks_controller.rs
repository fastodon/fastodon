use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const SHOW_ALL: &str = "all";
pub const SHOW_USERS: &str = "users";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance/domain_blocks", get(index))
}

pub async fn index(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    let show_domain_blocks = settings
        .read_string(state.reading(), &mut redis, "show_domain_blocks")
        .await?;
    let show_rationale = settings
        .read_string(state.reading(), &mut redis, "show_domain_blocks_rationale")
        .await?;

    let signed_in = match base_controller::current_user(&headers, &state).await? {
        Some(user) => user.functional_or_moved(),
        None => false,
    };

    let for_all = show_domain_blocks == SHOW_ALL;
    if !(for_all || (show_domain_blocks == SHOW_USERS && signed_in)) {
        // `head 404`: no body.
        return Ok(axum::http::StatusCode::NOT_FOUND.into_response());
    }

    let with_comment = show_rationale == SHOW_ALL || (show_rationale == SHOW_USERS && signed_in);

    let documents: Vec<Value> =
        crate::models::domain_block::user_facing_by_severity(state.reading())
            .await?
            .into_iter()
            .map(|block| {
                ap_serializer::render_rest(&rest_serializer::domain_block(
                    &rest_serializer::DomainBlock {
                        domain: block.rule.public_domain(),
                        digest: block.rule.domain_digest(),
                        severity: block.rule.severity.name().to_owned(),
                        comment: if with_comment {
                            block.public_comment
                        } else {
                            None
                        },
                    },
                ))
            })
            .collect();

    let mut response = Json(Value::Array(documents)).into_response();
    if for_all {
        base_controller::vary_by_nothing(&mut response);
        caching_concern::cache_even_if_authenticated(&mut response);
    } else {
        caching_concern::cache_if_unauthenticated(&mut response, None::<()>);
    }
    Ok(response)
}
