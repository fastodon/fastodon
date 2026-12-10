use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Map, Value};

use crate::app::controllers::concerns::api::pagination::{Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::app::controllers::concerns::deprecation_concern;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::models::account_suggestions::suggestion::Suggestion;
use crate::models::account_suggestions::{self, SourceInputs};
use crate::{app::serializers::ap_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/suggestions", get(index))
        .route("/api/v1/suggestions/{id}", axum::routing::delete(destroy))
}

pub fn deprecated_on() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2021, 5, 16).expect("2021-05-16 is a date")
}

pub async fn suggestions(
    state: &AppState,
    account_id: i64,
    limit: i64,
    offset: i64,
) -> AppResult<Vec<Suggestion>> {
    let mut redis = state.redis.clone();
    let setting = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "follow_recommendations")
        .await?;
    let local_domain = state.runtime.renderer.tag_manager.local_domain.clone();
    let local_domains = [local_domain.as_str()];
    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let inputs = SourceInputs {
        setting: Some(setting.as_str()).filter(|value| !value.is_empty()),
        local_domains: &local_domains,
        locale: &locale,
    };

    account_suggestions::get(
        &state.database,
        &mut redis,
        account_id,
        &inputs,
        limit,
        offset,
    )
    .await
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let offset = crate::app::controllers::concerns::api::pagination::offset_param(raw.as_deref());

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents = Vec::new();
    let account_ids: Vec<i64> = suggestions(&state, user.account_id, limit, offset)
        .await?
        .iter()
        .map(|suggestion| suggestion.account_id)
        .collect();
    for row in account::find_by_ids(state.reading(), &account_ids).await? {
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            Some(user.account_id),
        )
        .await?;
        documents.push(ap_serializer::render_rest(&doc));
    }

    let mut response = Json(Value::Array(documents)).into_response();
    deprecation_concern::deprecate_api(&mut response, deprecated_on(), None);
    Ok(response)
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let mut redis = state.redis.clone();
    account_suggestions::remove(state.writing(), &mut redis, user.account_id, id).await?;

    Ok(Json(Value::Object(Map::new())))
}
