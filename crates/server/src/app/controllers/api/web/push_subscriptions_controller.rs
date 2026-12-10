use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Map, Value};

use crate::app::controllers::api::web::base_controller;
use crate::error::{AppError, AppResult};
use crate::models::web::push_subscription::{NewWebPushSubscription, WebPushSubscription};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/web/push_subscriptions", post(create))
        .route(
            "/api/web/push_subscriptions/{id}",
            axum::routing::put(update).patch(update),
        )
}

pub fn destroy_route() -> Router<AppState> {
    Router::new().route(
        "/api/web/push_subscriptions/{id}",
        axum::routing::delete(destroy),
    )
}

fn serialize(state: &AppState, record: &WebPushSubscription) -> Value {
    let data = record.data_value();
    ap_serializer::render_rest(&rest_serializer::web_push_subscription(
        &rest_serializer::WebPushSubscription {
            id: record.id,
            endpoint: Some(record.endpoint.clone()),
            standard: record.standard,
            alerts: data
                .and_then(|data| data.get("alerts").cloned())
                .unwrap_or(Value::Null),
            server_key: crate::config::env::get(&state.env, "VAPID_PUBLIC_KEY")
                .unwrap_or_default()
                .to_owned(),
            policy: data
                .and_then(|data| data.get("policy"))
                .and_then(crate::vendor::action_controller::to_param_string),
        },
    ))
}

fn subscription_params(params: &Parameters) -> AppResult<Map<String, Value>> {
    let subscription = params
        .get("subscription")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| crate::vendor::action_controller::parameter_missing("subscription"))?;
    Ok(subscription)
}

fn default_subscription_data(alerts_enabled: bool) -> Value {
    let mut alerts = Map::new();
    for kind in crate::models::notification::KnownType::ALL {
        alerts.insert(kind.name().to_owned(), Value::Bool(alerts_enabled));
    }
    json!({ "policy": "all", "alerts": Value::Object(alerts) })
}

fn deep_merge(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(key) {
                    Some(existing) => deep_merge(existing, value),
                    None => {
                        base.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (base, overlay) => *base = overlay.clone(),
    }
}

pub async fn create(State(state): State<AppState>, env: RequestEnv) -> AppResult<Response> {
    let current = base_controller::require_session(&state, &env).await?;

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;
    let subscription = subscription_params(&params)?;

    if let Some(previous_id) = current.session.web_push_subscription_id {
        match WebPushSubscription::find(state.reading(), previous_id).await {
            Ok(previous) => previous.destroy(state.writing()).await?,
            Err(AppError::NotFound) => {}
            Err(error) => return Err(error),
        }
        crate::models::session_activation::clear_web_push_subscription(
            state.writing(),
            current.session.id,
        )
        .await?;
    }

    let detection = current.session.detection().ok();
    let alerts_enabled = detection
        .map(|detection| detection.mobile() || detection.tablet())
        .unwrap_or(false);
    let mut data = default_subscription_data(alerts_enabled);
    if let Some(overlay) = params.get("data") {
        deep_merge(&mut data, overlay);
    }

    let keys = subscription.get("keys").and_then(Value::as_object);
    let record = WebPushSubscription::create(
        state.writing(),
        NewWebPushSubscription {
            id: None,
            access_token_id: current.session.access_token_id,
            user_id: Some(current.user.id),
            endpoint: subscription
                .get("endpoint")
                .and_then(Value::as_str)
                .map(str::to_owned),
            key_auth: keys
                .and_then(|keys| keys.get("auth"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            key_p256dh: keys
                .and_then(|keys| keys.get("p256dh"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            standard: subscription
                .get("standard")
                .and_then(crate::vendor::active_model::cast_json)
                .unwrap_or(false),
            data: Some(data),
        },
    )
    .await?;

    crate::models::session_activation::set_web_push_subscription(
        state.writing(),
        current.session.id,
        record.id,
    )
    .await?;

    Ok(Json(serialize(&state, &record)).into_response())
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    let current = base_controller::require_session(&state, &env).await?;
    let id = crate::app::controllers::api::base_controller::parse_id(&id)?;

    let record = WebPushSubscription::find(state.reading(), id).await?;
    if record.user_id != current.session.user_id {
        return Err(AppError::NotFound);
    }

    let params = Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;
    let data = params.get("data").cloned();

    let record = record.update_data(state.writing(), data).await?;

    Ok(Json(serialize(&state, &record)).into_response())
}

pub async fn destroy(State(state): State<AppState>, Path(id): Path<String>) -> AppResult<Response> {
    let secret = crate::config::env::get(&state.env, "SECRET_KEY_BASE").unwrap_or_default();
    if let Some(record) = WebPushSubscription::find_by_unsubscribe_token(
        state.reading(),
        secret,
        &id,
        chrono::Utc::now(),
    )
    .await?
    {
        record.destroy(state.writing()).await?;
    }

    Ok((StatusCode::OK, Json(json!({}))).into_response())
}
