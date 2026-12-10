use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::trends::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::Params;
use crate::app::controllers::concerns::deprecation_concern;
use crate::app::presenters::tag_relationships_presenter::TagRelationships;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const DEFAULT_TAGS_LIMIT: i64 = 10;

pub fn deprecated_on() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2022, 3, 30).expect("2022-03-30 is a date")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/trends/tags", get(index))
        .route(
            "/api/v1/trends",
            get(
                |state: State<AppState>, user: OptionalCurrentUser, query: RawQuery| {
                    legacy(state, user, query)
                },
            ),
        )
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    show(state, user, raw, false, false).await
}

pub async fn legacy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    show(state, user, raw, true, false).await
}

pub async fn show(
    state: AppState,
    user: OptionalCurrentUser,
    raw: Option<String>,
    deprecated: bool,
    admin: bool,
) -> AppResult<Response> {
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_TAGS_LIMIT, None);
    let offset = crate::app::controllers::concerns::api::pagination::offset_param(raw.as_deref());

    let tags = if admin {
        base_controller::admin_query(offset, limit)
            .tags(state.reading())
            .await?
    } else if base_controller::enabled(&state).await? {
        base_controller::query(&state, viewer_account_id, offset, limit)
            .tags(state.reading())
            .await?
    } else {
        Vec::new()
    };

    let relationships = TagRelationships::load(
        state.reading(),
        &tags,
        viewer_account_id,
        Default::default(),
        Default::default(),
    )
    .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let trendable_by_default = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;
    let mut documents = Vec::with_capacity(tags.len());
    for tag in &tags {
        let history = tag.history().as_json(&mut redis, now).await?;
        let full = rest_serializer::FullTag {
            id: tag.id,
            display_name: Some(tag.display_name().to_owned()),
            name: tag.name.clone(),
            history,
            viewer: viewer_account_id.map(|_| relationships.viewer(tag.id)),
        };
        documents.push(ap_serializer::render_rest(&if admin {
            rest_serializer::admin_tag(
                &renderer.ctx,
                &rest_serializer::AdminTag {
                    tag: full,
                    trendable: tag.is_trendable(trendable_by_default),
                    usable: tag.is_usable(),
                    requires_review: tag.decision_requires_review(),
                    listable: tag.is_listable(),
                },
            )
        } else {
            rest_serializer::full_tag(&renderer.ctx, &full)
        }));
    }

    let mut response = (
        base_controller::pagination_headers(
            &renderer.routes().api_v1_trends_tags_url(),
            &params,
            offset,
            limit,
            documents.len(),
        ),
        Json(Value::Array(documents)),
    )
        .into_response();

    if deprecated {
        deprecation_concern::deprecate_api(&mut response, deprecated_on(), None);
    }
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
