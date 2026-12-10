use axum::extract::{RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::api::v1::admin::accounts_controller as v1;
use crate::app::controllers::concerns::api::pagination::query_pairs;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::record_filters::account as account_filter;
use crate::AppState;

pub const FILTER_PARAMS: [&str; 10] = [
    "origin",
    "status",
    "permissions",
    "username",
    "by_domain",
    "display_name",
    "email",
    "ip",
    "invited_by",
    "role_ids",
];

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/admin/accounts", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    v1::authorize_read(&user)?;

    let pairs = query_pairs(raw.as_deref());
    let mut filter_params: Vec<(String, String)> = Vec::new();
    for (key, value) in &pairs {
        if account_filter::KEYS.contains(&key.as_str()) && FILTER_PARAMS.contains(&key.as_str()) {
            filter_params.push((key.clone(), value.clone()));
        }
    }

    let staff = pairs
        .iter()
        .any(|(key, value)| key == "permissions" && value == "staff");
    if staff {
        filter_params.retain(|(key, _)| key != "role_ids");
        for id in v1::staff_role_ids(&state).await? {
            filter_params.push(("role_ids".to_owned(), id.to_string()));
        }
    }

    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v2_admin_accounts_url();
    let mut pagination_params = vec!["limit"];
    pagination_params.extend_from_slice(&FILTER_PARAMS);
    v1::render_index(state, user, raw, filter_params, base, &pagination_params).await
}
