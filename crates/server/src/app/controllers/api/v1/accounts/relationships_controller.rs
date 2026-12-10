use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/relationships", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:follows"])?;
    let params = Params::parse(raw.as_deref());
    let rows = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, domain FROM accounts \
         WHERE id = ANY($1) AND requested_deletion_at IS NULL AND ($2 OR suspended_at IS NULL)",
    )
    .bind(&params.account_ids)
    .bind(params.with_suspended)
    .fetch_all(state.reading())
    .await?;
    let accounts: Vec<_> = rows
        .into_iter()
        .map(|(id, domain)| {
            crate::app::presenters::account_relationships_presenter::AccountReference { id, domain }
        })
        .collect();
    let mut redis = state.redis.clone();
    let relationships = crate::app::presenters::account_relationships_presenter::AccountRelationships::load(
        state.reading(),
        &mut redis,
        &accounts,
        user.account_id,
        crate::app::presenters::account_relationships_presenter::AccountRelationshipOverrides::default(),
    )
    .await?;
    let documents = accounts
        .into_iter()
        .map(|account| {
            ap_serializer::render_rest(&rest_serializer::relationship(
                &relationships.relationship(account.id),
            ))
        })
        .collect();
    Ok(Json(Value::Array(documents)))
}

struct Params {
    account_ids: Vec<i64>,
    with_suspended: bool,
}

impl Params {
    fn parse(raw: Option<&str>) -> Self {
        let mut array_ids = Vec::new();
        let mut scalar_id = None;
        let mut with_suspended = false;
        for pair in raw
            .unwrap_or_default()
            .split('&')
            .filter(|pair| !pair.is_empty())
        {
            let mut parts = pair.splitn(2, '=');
            let key = crate::vendor::rack::unescape(parts.next().unwrap_or_default());
            let value = crate::vendor::rack::unescape(parts.next().unwrap_or_default());
            match key.as_str() {
                "id[]" => array_ids.push(crate::vendor::ruby_coerce::to_i(&value)),
                "id" => scalar_id = Some(crate::vendor::ruby_coerce::to_i(&value)),
                "with_suspended" => with_suspended = active_model_boolean(&value),
                _ => {}
            }
        }
        let account_ids = if array_ids.is_empty() {
            scalar_id.into_iter().collect()
        } else {
            array_ids
        };
        Self {
            account_ids,
            with_suspended,
        }
    }
}

pub(crate) fn account_ids(raw: Option<&str>) -> Vec<i64> {
    Params::parse(raw).account_ids
}

fn active_model_boolean(value: &str) -> bool {
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "" | "0" | "f" | "false" | "off"
    )
}
