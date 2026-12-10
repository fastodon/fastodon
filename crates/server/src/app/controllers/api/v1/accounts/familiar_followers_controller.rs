use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/familiar_followers", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:follows"])?;
    let account_ids = super::relationships_controller::account_ids(raw.as_deref());
    let rows = sqlx::query_as::<_, (i64, Option<bool>)>(
        "SELECT id, hide_collections FROM accounts \
         WHERE id = ANY($1) AND suspended_at IS NULL AND requested_deletion_at IS NULL",
    )
    .bind(&account_ids)
    .fetch_all(state.reading())
    .await?;
    let accounts: Vec<_> = rows
        .into_iter()
        .map(|(id, hide_collections)| {
            crate::app::presenters::familiar_followers_presenter::RequestedAccount {
                id,
                hide_collections,
            }
        })
        .collect();
    let results = crate::app::presenters::familiar_followers_presenter::load(
        state.reading(),
        &accounts,
        user.account_id,
    )
    .await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents = Vec::with_capacity(results.len());
    for result in results {
        let mut rendered_accounts = Vec::with_capacity(result.accounts.len());
        for account in result.accounts {
            rendered_accounts.push(
                crate::app::lib::inline_renderer::account_doc(
                    state.reading(),
                    &mut redis,
                    renderer,
                    &account,
                    Some(user.account_id),
                )
                .await?,
            );
        }
        documents.push(ap_serializer::render_rest(
            &rest_serializer::familiar_followers(&rest_serializer::FamiliarFollowers {
                id: result.id,
                accounts: rendered_accounts,
            }),
        ));
    }
    Ok(Json(Value::Array(documents)))
}
