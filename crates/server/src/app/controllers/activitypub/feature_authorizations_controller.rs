use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::serializers::ap_serializer as ap;
use crate::error::{AppError, AppResult};
use crate::policies::status_policy::CollectionPolicy;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const EXPIRES_IN: i64 = 30;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/ap/users/{account_id}/feature_authorizations/{id}",
        get(show),
    )
}

async fn show(
    State(state): State<AppState>,
    Path((account_id, id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    let resolved = match base_controller::resolve(
        &state,
        &env,
        Some(Param::IdString(&account_id)),
        &Options::default(),
    )
    .await?
    {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };

    let Ok(item_id) = id.parse::<i64>() else {
        return Err(AppError::Status(404));
    };
    let account = resolved.account();

    let item = match crate::models::collection_item::CollectionItem::find(state.reading(), item_id)
        .await
    {
        Ok(item) => item,
        Err(AppError::NotFound) => return Err(AppError::Status(404)),
        Err(error) => return Err(error),
    };
    if item.account_id != Some(account.id) || !item.is_accepted() {
        return Err(AppError::Status(404));
    }

    let viewer = resolved.signed_request_account().map(|account| account.id);
    let policy =
        match CollectionPolicy::load(state.reading(), item.collection_id, viewer, false).await {
            Ok(policy) => policy,
            Err(AppError::NotFound) => return Err(AppError::Status(404)),
            Err(error) => return Err(error),
        };
    if !policy.show() {
        return Err(AppError::Status(404));
    }

    let collection =
        crate::models::collection::Collection::find(state.reading(), item.collection_id).await?;
    let collection_account =
        crate::models::account::find(state.reading(), collection.account_id).await?;

    let record = ap::FeatureRecord {
        id: item.id,
        activity_uri: item.activity_uri.clone(),
        account: crate::app::lib::inline_renderer::account_ref(account),
        account_id: account.id,
        collection: ap::CollectionRef {
            id: collection.id,
            local: collection.local,
            uri: collection.uri.clone(),
            url: collection.url.clone(),
            account: crate::app::lib::inline_renderer::account_ref(&collection_account),
            account_id: collection.account_id,
        },
    };

    let json = ap::render(&ap::feature_authorization(
        &state.runtime.renderer.ctx,
        &record,
    ));
    let mut response = base_controller::render(&json);

    if resolved.public_fetch_mode() {
        base_controller::expires_in(&mut response, EXPIRES_IN, true);
    }
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}
