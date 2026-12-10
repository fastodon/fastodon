use axum::extract::{Path, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::concerns::deprecation_concern;
use crate::app::controllers::controllers_i18n;
use crate::app::serializers::rest_serializer as rest;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::custom_filter::{Action, CustomFilter, FilterKeyword, FilterRecord};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn deprecated_on() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2022, 11, 14).expect("2022-11-14 is a date")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/filters", get(index).post(create))
        .route(
            "/api/v1/filters/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    user.require_scope(&["read", "read:filters"])?;

    let keywords = sqlx::query_as::<_, FilterKeyword>(
        "SELECT custom_filter_keywords.id, custom_filter_keywords.custom_filter_id, \
                custom_filter_keywords.keyword, custom_filter_keywords.whole_word \
         FROM custom_filter_keywords \
         JOIN custom_filters ON custom_filters.id = custom_filter_keywords.custom_filter_id \
         WHERE custom_filters.account_id = $1",
    )
    .bind(user.account_id)
    .fetch_all(state.reading())
    .await?;

    let mut documents = Vec::with_capacity(keywords.len());
    for keyword in &keywords {
        documents.push(serialize(&state, keyword).await?);
    }
    Ok(respond(Json(Value::Array(documents)).into_response()))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;
    let keyword = FilterKeyword::find_for_account(state.reading(), user.account_id, id).await?;
    Ok(respond(
        Json(serialize(&state, &keyword).await?).into_response(),
    ))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:filters"])?;

    let params = Parameters::from_request(request).await?;
    let phrase = params.string("phrase").unwrap_or_default();
    let mut body = json!({
        "title": phrase,
        "context": params.array("context"),
        "keywords_attributes": [{
            "keyword": phrase,
            "whole_word": params.get("whole_word").cloned().unwrap_or(Value::Null),
        }],
    });
    if let Some(expires_in) = params.get("expires_in") {
        body["expires_in"] = expires_in.clone();
    }
    if params.get("irreversible").is_some() {
        body["filter_action"] = Value::String(
            crate::models::custom_filter::irreversible_to_action(
                params.string("irreversible").as_deref(),
            )
            .name()
            .to_owned(),
        );
    }

    let mut redis = state.redis.clone();
    let record = FilterRecord::create(state.writing(), &mut redis, user.account_id, &body).await?;
    let keyword = record
        .keywords
        .first()
        .ok_or_else(|| AppError::Internal("the v1 filter keyword was not created".to_owned()))?;

    Ok(respond(
        Json(serialize(&state, keyword).await?).into_response(),
    ))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;
    let keyword = FilterKeyword::find_for_account(state.writing(), user.account_id, id).await?;

    let locale = crate::app::controllers::concerns::localized::LocaleRequest::from_uri_headers(
        request.uri(),
        request.headers(),
    )
    .resolve(&state.env, user.locale.as_deref());
    let filter = CustomFilter::find(state.writing(), keyword.custom_filter_id).await?;
    let params = Parameters::from_request(request).await?;

    let phrase = params.string("phrase");
    let title = phrase.clone().unwrap_or_else(|| filter.phrase.clone());
    let context = match params.get("context") {
        Some(_) => crate::models::custom_filter::normalize_context(&params.array("context")),
        None => filter.context.clone(),
    };
    let action = match params.string("irreversible") {
        Some(value) => crate::models::custom_filter::irreversible_to_action(Some(&value)),
        None => filter.filter_action(),
    };
    let expires_at = match params
        .present_string("expires_in")
        .map(|value| crate::vendor::ruby_coerce::to_i(&value))
    {
        Some(seconds) => Some(chrono::Utc::now().naive_utc() + chrono::Duration::seconds(seconds)),
        None => filter.expires_at,
    };

    let changed = title != filter.phrase
        || context != filter.context
        || action != filter.filter_action()
        || expires_at != filter.expires_at;
    let keyword_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM custom_filter_keywords WHERE custom_filter_id = $1",
    )
    .bind(filter.id)
    .fetch_one(state.reading())
    .await?;

    if changed && keyword_count > 1 {
        return Err(AppError::RawValidation(
            controllers_i18n::t(&locale, "filters.errors.deprecated_api_multiple_keywords")
                .to_owned(),
        ));
    }

    let mut redis = state.redis.clone();
    let updated = keyword
        .update(
            state.writing(),
            &mut redis,
            user.account_id,
            phrase.as_deref(),
            params
                .get("whole_word")
                .and_then(crate::vendor::active_model::cast_json),
        )
        .await?;

    if changed {
        filter
            .update_attributes(
                state.writing(),
                &mut redis,
                &title,
                &context,
                action,
                expires_at,
            )
            .await?;
    }

    Ok(respond(
        Json(serialize(&state, &updated).await?).into_response(),
    ))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:filters"])?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let keyword = FilterKeyword::find_for_account(state.writing(), user.account_id, id).await?;
    let mut redis = state.redis.clone();
    keyword
        .destroy(state.writing(), &mut redis, user.account_id)
        .await?;

    Ok(respond(Json(json!({})).into_response()))
}

fn respond(mut response: Response) -> Response {
    deprecation_concern::deprecate_api(&mut response, deprecated_on(), None);
    response
}

async fn serialize(state: &AppState, keyword: &FilterKeyword) -> AppResult<Value> {
    let filter = CustomFilter::find(state.reading(), keyword.custom_filter_id).await?;
    Ok(crate::app::serializers::ap_serializer::render_rest(
        &rest::v1_filter(&rest::V1Filter {
            id: keyword.id,
            phrase: keyword.keyword.clone(),
            context: filter.context.clone(),
            whole_word: keyword.whole_word,
            expires_at: filter.expires_at.map(|at| at.and_utc()),
            irreversible: filter.filter_action() == Action::Hide,
        }),
    ))
}
