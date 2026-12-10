use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/followers_synchronization",
            get(show_by_username),
        )
        .route(
            "/ap/users/{account_id}/followers_synchronization",
            get(show_by_account_id),
        )
}

async fn show_by_username(
    State(state): State<AppState>,
    Path(username): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, Param::Username(&username), &env).await
}

async fn show_by_account_id(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, Param::IdString(&account_id), &env).await
}

async fn show(state: &AppState, param: Param<'_>, env: &RequestEnv) -> AppResult<Response> {
    let options = Options {
        always_require_signature: true,
        ..Options::default()
    };
    let resolved = match base_controller::resolve(state, env, Some(param), &options).await? {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };

    let signed = resolved
        .signed_request_account()
        .expect("the signature is required");
    let prefix = crate::models::account::url_prefix(&signed.uri).unwrap_or("");
    let items = follower_uris(state, resolved.account(), prefix).await?;

    let id = state
        .runtime
        .renderer
        .ctx
        .routes
        .account_followers_synchronization_url(&resolved.account().username);

    let json = ap::render(&ap::collection(&Collection {
        id: Some(id),
        ordered: true,
        items: Some(items.into_iter().map(Node::Text).collect()),
        ..Default::default()
    }));

    let mut response = base_controller::render(&json);
    base_controller::expires_in(&mut response, 0, false);
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}

async fn follower_uris(
    state: &AppState,
    account: &AccountRow,
    prefix: &str,
) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar::<_, String>(
        "SELECT accounts.uri FROM accounts \
         INNER JOIN follows ON follows.account_id = accounts.id \
         WHERE follows.target_account_id = $1 \
           AND (accounts.uri LIKE $2 OR accounts.uri = $3)",
    )
    .bind(account.id)
    .bind(format!(
        "{}/%",
        crate::models::application_record::sanitize_sql_like(prefix)
    ))
    .bind(prefix)
    .fetch_all(state.reading())
    .await?)
}
