use axum::extract::{Request, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Map, Value};

use crate::app::serializers::rest_serializer as rest;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::web::push_subscription::{NewWebPushSubscription, WebPushSubscription};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/push/subscription",
        get(show)
            .post(create)
            .put(update)
            .patch(update)
            .delete(destroy),
    )
}

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["push"])?;
    let subscription = first_subscription(&state, user.token_id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Json(serialize(&state, &subscription)))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["push"])?;

    let params = Parameters::from_request(request).await?;
    let subscription = params
        .get("subscription")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| crate::vendor::action_controller::parameter_missing("subscription"))?;

    let keys = subscription
        .get("keys")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let new = NewWebPushSubscription {
        id: None,
        data: Some(data_params(&params)),
        endpoint: subscription
            .get("endpoint")
            .and_then(crate::vendor::action_controller::to_param_string),
        key_auth: keys
            .get("auth")
            .and_then(crate::vendor::action_controller::to_param_string),
        key_p256dh: keys
            .get("p256dh")
            .and_then(crate::vendor::action_controller::to_param_string),
        standard: subscription
            .get("standard")
            .and_then(crate::vendor::active_model::cast_json)
            .unwrap_or(false),
        access_token_id: Some(user.token_id),
        user_id: Some(user.user_id),
    };

    let mut redis = state.redis.clone();
    let pool = state.writing();
    let token_id = user.token_id;

    let created = crate::models::concerns::lockable::with_redis_lock(
        &mut redis,
        &format!("push_subscription:{}", user.user_id),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async move {
            destroy_web_push_subscriptions(pool, token_id).await?;
            WebPushSubscription::create(pool, new).await
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?
    .ok_or_else(|| AppError::Internal("push subscription lock was not held".to_owned()))??;

    Ok(Json(serialize(&state, &created)))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["push"])?;

    let subscription = first_subscription(&state, user.token_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let params = Parameters::from_request(request).await?;
    let updated = subscription
        .update_data(state.writing(), Some(data_params(&params)))
        .await?;
    Ok(Json(serialize(&state, &updated)))
}

pub async fn destroy(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["push"])?;
    destroy_web_push_subscriptions(state.writing(), user.token_id).await?;
    Ok(Json(json!({})))
}

async fn first_subscription(
    state: &AppState,
    access_token_id: i64,
) -> AppResult<Option<WebPushSubscription>> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM web_push_subscriptions WHERE access_token_id = $1 ORDER BY id ASC LIMIT 1",
    )
    .bind(access_token_id)
    .fetch_optional(state.reading())
    .await?;
    match id {
        Some(id) => WebPushSubscription::find(state.reading(), id)
            .await
            .map(Some),
        None => Ok(None),
    }
}

async fn destroy_web_push_subscriptions(
    pool: &sqlx::PgPool,
    access_token_id: i64,
) -> AppResult<()> {
    sqlx::query("DELETE FROM web_push_subscriptions WHERE access_token_id = $1")
        .bind(access_token_id)
        .execute(pool)
        .await?;
    Ok(())
}

fn data_params(params: &Parameters) -> Value {
    let Some(data) = params.get("data").and_then(Value::as_object) else {
        return Value::Object(Map::new());
    };

    let mut out = Map::new();
    if let Some(policy) = data.get("policy") {
        out.insert("policy".to_owned(), policy.clone());
    }
    if let Some(alerts) = data.get("alerts").and_then(Value::as_object) {
        let mut permitted = Map::new();
        for known in crate::models::notification::KnownType::ALL {
            if let Some(value) = alerts.get(known.name()) {
                permitted.insert(known.name().to_owned(), value.clone());
            }
        }
        out.insert("alerts".to_owned(), Value::Object(permitted));
    }
    Value::Object(out)
}

fn serialize(state: &AppState, record: &WebPushSubscription) -> Value {
    let data = record.data_value();
    crate::app::serializers::ap_serializer::render_rest(&rest::web_push_subscription(
        &rest::WebPushSubscription {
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
