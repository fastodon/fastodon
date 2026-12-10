use crate::vendor::ruby_string::is_blank;
use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::admin_action_log::LogTarget;
use crate::models::record_filters::account as account_filter;
use crate::models::user::PersistedUser;
use crate::models::user_role::UserRoleRow;
use crate::policies::{self, Record};
use crate::AppState;

pub const LIMIT: i64 = 100;

pub const FILTER_PARAMS: [&str; 14] = [
    "local",
    "remote",
    "by_domain",
    "active",
    "pending",
    "disabled",
    "sensitized",
    "silenced",
    "suspended",
    "username",
    "display_name",
    "email",
    "ip",
    "staff",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/accounts", get(index))
        .route("/api/v1/admin/accounts/{id}", get(show).delete(destroy))
        .route("/api/v1/admin/accounts/{id}/enable", post(enable))
        .route("/api/v1/admin/accounts/{id}/approve", post(approve))
        .route("/api/v1/admin/accounts/{id}/reject", post(reject))
        .route("/api/v1/admin/accounts/{id}/unsensitive", post(unsensitive))
        .route("/api/v1/admin/accounts/{id}/unsilence", post(unsilence))
        .route("/api/v1/admin/accounts/{id}/unsuspend", post(unsuspend))
}

pub fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:accounts"])
}

pub fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:accounts"])
}

pub async fn serialize(state: &AppState, row: &AccountRow) -> AppResult<Value> {
    let mut redis = state.redis.clone();
    let doc = crate::app::serializers::rest_hydrate::admin_account(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        row,
    )
    .await?;
    Ok(crate::app::serializers::ap_serializer::render_rest(&doc))
}

pub async fn translated_filter_params(
    state: &AppState,
    raw: Option<&str>,
) -> AppResult<Vec<(String, String)>> {
    let pairs = query_pairs(raw);
    let given = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .filter(|value| !is_blank(value))
    };

    let mut translated: Vec<(String, String)> = vec![
        ("origin".to_owned(), "local".to_owned()),
        ("status".to_owned(), "active".to_owned()),
    ];
    for (key, value) in &pairs {
        if account_filter::KEYS.contains(&key.as_str()) && FILTER_PARAMS.contains(&key.as_str()) {
            set(&mut translated, key, value);
        }
    }

    if given("remote").is_some() {
        set(&mut translated, "origin", "remote");
    }
    for status in ["active", "pending", "disabled", "silenced", "suspended"] {
        if given(status).is_some() {
            set(&mut translated, "status", status);
        }
    }
    if given("staff").is_some() {
        let ids = staff_role_ids(state).await?;
        translated.retain(|(key, _)| key != "role_ids");
        for id in ids {
            translated.push(("role_ids".to_owned(), id.to_string()));
        }
    }

    Ok(translated)
}

fn set(params: &mut Vec<(String, String)>, key: &str, value: &str) {
    match params.iter_mut().find(|(existing, _)| existing == key) {
        Some(entry) => entry.1 = value.to_owned(),
        None => params.push((key.to_owned(), value.to_owned())),
    }
}

pub async fn staff_role_ids(state: &AppState) -> AppResult<Vec<i64>> {
    Ok(UserRoleRow::that_can(
        state.reading(),
        &[crate::models::user_role::Privilege::ManageReports],
    )
    .await?
    .into_iter()
    .map(|role| role.id)
    .collect())
}

pub async fn render_index(
    state: AppState,
    user: OptionalCurrentUser,
    raw: Option<String>,
    filter_params: Vec<(String, String)>,
    base_url: String,
    pagination_params: &[&str],
) -> AppResult<Response> {
    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(LIMIT, None);

    let ids =
        account_filter::execute_paginated(state.reading(), &filter_params, limit, params.cursor())
            .await
            .map_err(|error| match error {
                crate::models::record_filters::FilterExecutionError::Database(error) => {
                    AppError::Db(error)
                }
                other => AppError::InvalidParameter(other.to_string()),
            })?;

    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::account::index)?;

    let carried: Vec<(String, String)> = query_pairs(raw.as_deref())
        .into_iter()
        .filter(|(key, _)| pagination_params.contains(&key.as_str()))
        .collect();
    let window = pagination::window_with(&base_url, &carried, &ids, limit, true);

    let mut body = Vec::with_capacity(ids.len());
    for row in crate::models::account::find_many(state.reading(), &ids).await? {
        body.push(serialize(&state, &row).await?);
    }
    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(body)),
    )
        .into_response())
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let filter_params = translated_filter_params(&state, raw.as_deref()).await?;
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_accounts_url();
    let mut pagination_params = vec!["limit"];
    pagination_params.extend_from_slice(&FILTER_PARAMS);
    render_index(state, user, raw, filter_params, base, &pagination_params).await
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let row = crate::models::account::find(state.reading(), id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::account::show)?;
    Ok(Json(serialize(&state, &row).await?).into_response())
}

async fn target_record(
    state: &AppState,
    row: &AccountRow,
) -> AppResult<Option<crate::models::user_role::UserRole>> {
    let role_id: Option<i64> =
        sqlx::query_scalar("SELECT role_id FROM users WHERE account_id = $1")
            .bind(row.id)
            .fetch_optional(state.reading())
            .await?
            .flatten();
    match role_id {
        Some(id) => Ok(Some(
            UserRoleRow::find(state.reading(), id).await?.as_role(),
        )),
        None => Ok(None),
    }
}

async fn local_user(state: &AppState, row: &AccountRow) -> AppResult<PersistedUser> {
    if !row.is_local() {
        return Err(AppError::NotPermitted);
    }
    let user_id: Option<i64> = crate::models::user::id_for_account(state.reading(), row.id).await?;
    match user_id {
        Some(id) => PersistedUser::find(state.reading(), id).await,
        None => Err(AppError::NotPermitted),
    }
}

pub async fn enable(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let row = crate::models::account::find(state.reading(), id).await?;
    let mut target_user = local_user(&state, &row).await?;

    let pundit = admin_base::pundit(&state, &user).await?;
    if !policies::user::enable(&pundit.actor()) {
        return Err(AppError::NotPermitted);
    }

    target_user
        .enable(
            state.writing(),
            &mut state.redis.clone(),
            chrono::Utc::now(),
        )
        .await?;
    log_user(&state, &user, "enable", &row, &target_user).await?;
    Ok(Json(serialize(&state, &row).await?).into_response())
}

pub async fn approve(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let row = crate::models::account::find(state.reading(), id).await?;
    let target_user = local_user(&state, &row).await?;

    let role = target_record(&state, &row).await?;
    let record = Record {
        role: role.as_ref(),
        approved: target_user.approved,
        ..Record::default()
    };
    let pundit = admin_base::pundit(&state, &user).await?;
    if !policies::user::approve(&pundit.actor(), &record) {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    let mut target_user = target_user;
    target_user
        .approve(state.writing(), &mut redis, chrono::Utc::now())
        .await?;
    log_user(&state, &user, "approve", &row, &target_user).await?;
    Ok(Json(serialize(&state, &row).await?).into_response())
}

pub async fn reject(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let row = crate::models::account::find(state.reading(), id).await?;
    let target_user = local_user(&state, &row).await?;

    let role = target_record(&state, &row).await?;
    let record = Record {
        role: role.as_ref(),
        approved: target_user.approved,
        ..Record::default()
    };
    let pundit = admin_base::pundit(&state, &user).await?;
    if !policies::user::reject(&pundit.actor(), &record) {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    let backend = state.runtime.storage_backend()?;
    let storage = crate::models::concerns::attachmentable::Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };
    let mut context = crate::app::services::delete_account_service::Context {
        pool: state.writing(),
        redis: &mut redis,
        ap_ctx: &state.runtime.renderer.ctx,
        now: chrono::Utc::now(),
    };
    let mut row = row;
    crate::app::services::delete_account_service::call(
        &mut context,
        &storage,
        &mut row,
        &crate::app::services::delete_account_service::Options {
            reserve_email: false,
            reserve_username: false,
            ..Default::default()
        },
    )
    .await?;
    log_user(&state, &user, "reject", &row, &target_user).await?;
    Ok(Json(json!({})).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let row = crate::models::account::find(state.reading(), id).await?;
    let role = target_record(&state, &row).await?;
    let record = Record {
        role: role.as_ref(),
        suspended_temporarily: row.suspended_at.is_some(),
        instance_actor: row.is_instance_actor(),
        ..Record::default()
    };
    let pundit = admin_base::pundit(&state, &user).await?;
    if !policies::account::destroy(&pundit.actor(), &record) {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::admin_account_deletion(),
        vec![Value::from(row.id)],
    )
    .await?;
    log_account(&state, &user, "destroy", &row).await?;
    Ok(Json(json!({})).into_response())
}

pub async fn unsensitive(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    moderate(state, user, id, Moderation::Unsensitive).await
}

pub async fn unsilence(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    moderate(state, user, id, Moderation::Unsilence).await
}

pub async fn unsuspend(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    moderate(state, user, id, Moderation::Unsuspend).await
}

#[derive(Clone, Copy)]
enum Moderation {
    Unsensitive,
    Unsilence,
    Unsuspend,
}

impl Moderation {
    fn action(self) -> &'static str {
        match self {
            Self::Unsensitive => "unsensitive",
            Self::Unsilence => "unsilence",
            Self::Unsuspend => "unsuspend",
        }
    }
}

async fn moderate(
    state: AppState,
    user: OptionalCurrentUser,
    id: String,
    moderation: Moderation,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let mut row = crate::models::account::find(state.reading(), id).await?;
    let role = target_record(&state, &row).await?;
    let record = Record {
        role: role.as_ref(),
        suspension_origin_local: row.decision(false).suspension_origin_local(),
        ..Record::default()
    };
    let pundit = admin_base::pundit(&state, &user).await?;
    let permitted = match moderation {
        Moderation::Unsensitive => policies::account::unsensitive(&pundit.actor()),
        Moderation::Unsilence => policies::account::unsilence(&pundit.actor()),
        Moderation::Unsuspend => policies::account::unsuspend(&pundit.actor(), &record),
    };
    if !permitted {
        return Err(AppError::NotPermitted);
    }

    let mut redis = state.redis.clone();
    match moderation {
        Moderation::Unsensitive => row.unsensitize(state.writing(), &mut redis).await?,
        Moderation::Unsilence => row.unsilence(state.writing(), &mut redis).await?,
        Moderation::Unsuspend => {
            row.unsuspend(state.writing(), &mut redis).await?;
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::admin_unsuspension(),
                vec![Value::from(row.id)],
            )
            .await?;
        }
    }

    log_account(&state, &user, moderation.action(), &row).await?;
    Ok(Json(serialize(&state, &row).await?).into_response())
}

async fn log_account(
    state: &AppState,
    user: &OptionalCurrentUser,
    action: &str,
    row: &AccountRow,
) -> AppResult<()> {
    let Some(current) = user.resource_owner() else {
        return Ok(());
    };
    log_action(
        state.writing(),
        current.account_id,
        action,
        LogTarget {
            target_type: Some("Account".to_owned()),
            target_id: Some(row.id),
            human_identifier: Some(row.to_log_human_identifier()),
            ..LogTarget::default()
        },
    )
    .await?;
    Ok(())
}

async fn log_user(
    state: &AppState,
    user: &OptionalCurrentUser,
    action: &str,
    row: &AccountRow,
    target_user: &PersistedUser,
) -> AppResult<()> {
    let Some(current) = user.resource_owner() else {
        return Ok(());
    };
    log_action(
        state.writing(),
        current.account_id,
        action,
        LogTarget {
            target_type: Some("User".to_owned()),
            target_id: Some(target_user.id),
            human_identifier: Some(row.to_log_human_identifier()),
            route_param: Some(row.id.to_string()),
            ..LogTarget::default()
        },
    )
    .await?;
    Ok(())
}
