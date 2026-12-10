use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/lists", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(account_id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:lists"])?;
    let account_id = crate::auth::parse_id(&account_id)?;

    let target = account::find_available(state.reading(), account_id).await?;
    let suspended = target.suspended_at.is_some() && !target.is_instance_actor();

    let rows = if suspended {
        Vec::new()
    } else {
        crate::models::list::List::containing_account(state.reading(), target.id, user.account_id)
            .await?
    };

    Ok(Json(Value::Array(
        rows.iter()
            .map(|row| {
                ap_serializer::render_rest(&rest_serializer::list(&rest_serializer::List {
                    id: Some(row.id),
                    title: Some(row.title.clone()),
                    replies_policy: row.replies_policy().map(|policy| policy.name().to_owned()),
                    exclusive: Some(row.exclusive),
                }))
            })
            .collect(),
    )))
}
