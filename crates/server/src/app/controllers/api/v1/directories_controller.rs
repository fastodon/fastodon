use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_ACCOUNTS_LIMIT,
};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::{app::serializers::ap_serializer, AppState};

pub const DISCOVERABLE: &str =
    "accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
     AND accounts.moved_to_account_id IS NULL \
     AND accounts.silenced_at IS NULL \
     AND accounts.discoverable = TRUE \
     AND (accounts.domain IS NOT NULL \
          OR (users.id IS NOT NULL AND users.approved = TRUE AND users.confirmed_at IS NOT NULL))";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/directory", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let enabled = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "profile_directory")
        .await?;
    if !enabled {
        return Err(AppError::NotFound);
    }

    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let pairs = query_pairs(raw.as_deref());
    let value =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let offset = value("offset")
        .map(crate::vendor::ruby_coerce::to_i)
        .unwrap_or(0);
    let local_only = crate::vendor::active_model::truthy(value("local"));

    let mut predicates = vec![DISCOVERABLE.to_owned()];
    if local_only {
        predicates.push("accounts.domain IS NULL".to_owned());
    }

    let mut excluded_ids: Vec<i64> = Vec::new();
    let mut excluded_domains: Vec<String> = Vec::new();
    if let Some(account_id) = viewer_account_id {
        let viewer = account::find(state.reading(), account_id).await?;
        excluded_ids = viewer
            .excluded_from_timeline_account_ids(state.reading(), &mut redis)
            .await?;
        if !excluded_ids.is_empty() {
            predicates.push("accounts.id <> ALL($1::bigint[])".to_owned());
        }
        if !local_only {
            excluded_domains = viewer
                .excluded_from_timeline_domains(state.reading(), &mut redis)
                .await?;
            if !excluded_domains.is_empty() {
                let placeholder = if excluded_ids.is_empty() { 1 } else { 2 };
                predicates.push(format!(
                    "(accounts.domain IS NULL OR accounts.domain <> ALL(${placeholder}::text[]))"
                ));
            }
        }
    }

    let order = match value("order") {
        Some("new") => "accounts.id DESC",
        _ => "account_stats.last_status_at DESC NULLS LAST",
    };

    let bound = !excluded_ids.is_empty() as usize + !excluded_domains.is_empty() as usize;
    let limit_placeholder = bound + 1;
    let offset_placeholder = bound + 2;

    let sql = format!(
        "SELECT accounts.id FROM accounts \
         JOIN account_stats ON account_stats.account_id = accounts.id \
         LEFT OUTER JOIN users ON users.account_id = accounts.id \
         WHERE {} ORDER BY {order} LIMIT ${limit_placeholder} OFFSET ${offset_placeholder}",
        predicates.join(" AND ")
    );

    let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*sql));
    if !excluded_ids.is_empty() {
        query = query.bind(excluded_ids);
    }
    if !excluded_domains.is_empty() {
        query = query.bind(excluded_domains);
    }
    let ids = query
        .bind(limit)
        .bind(offset)
        .fetch_all(state.reading())
        .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut documents = Vec::with_capacity(ids.len());
    for row in account::find_by_ids(state.reading(), &ids).await? {
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            viewer_account_id,
        )
        .await?;
        documents.push(ap_serializer::render_rest(&doc));
    }

    let mut response = Json(Value::Array(documents)).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
