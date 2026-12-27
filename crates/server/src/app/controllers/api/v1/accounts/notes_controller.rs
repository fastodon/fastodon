use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::models::account_note::AccountNote;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/{account_id}/note", post(create))
}

#[derive(Debug, Default, Deserialize)]
pub struct NoteParams {
    pub comment: Option<String>,
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;
    let account_id = crate::auth::parse_id(&account_id)?;

    let target = account::find_available(state.reading(), account_id).await?;
    let existing = AccountNote::find_by_pair(state.reading(), user.account_id, target.id).await?;
    let params: NoteParams = crate::vendor::action_controller::Parameters::from_request(request)
        .await?
        .deserialize()?;
    let mut redis = state.redis.clone();

    if crate::vendor::ruby_string::is_nil_or_blank(params.comment.as_deref()) {
        if let Some(note) = existing {
            note.destroy(state.writing(), &mut redis).await?;
        }
    } else {
        let comment = params.comment.as_deref().unwrap_or_default();
        let unchanged = existing
            .as_ref()
            .is_some_and(|note| note.comment == comment);
        if !unchanged {
            AccountNote::upsert(
                state.writing(),
                &mut redis,
                user.account_id,
                target.id,
                comment,
            )
            .await?;
        }
    }

    let reference = crate::app::presenters::account_relationships_presenter::AccountReference {
        id: target.id,
        domain: target.domain.clone(),
    };
    Ok(Json(
        crate::app::presenters::account_relationships_presenter::relationship_json(
            state.reading(),
            &mut redis,
            user.account_id,
            target.id,
            Some(reference),
        )
        .await?,
    ))
}
