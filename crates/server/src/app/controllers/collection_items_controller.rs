use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::application_controller::Guards;
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::error::{AppError, AppResult};
use crate::policies::status_policy::CollectionPolicy;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/ap/users/{account_id}/collection_items/{id}",
        get(show_by_account_id),
    )
}

pub async fn load_item(
    pool: &sqlx::PgPool,
    account_id: i64,
    id: i64,
) -> AppResult<(
    crate::models::collection_item::CollectionItem,
    crate::models::collection::Collection,
)> {
    let collection_id: i64 = sqlx::query_scalar(
        "SELECT items.collection_id FROM collection_items items \
         JOIN collections ON collections.id = items.collection_id \
         WHERE items.id = $1 AND collections.account_id = $2",
    )
    .bind(id)
    .bind(account_id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)?;
    let item = crate::models::collection_item::CollectionItem::find(pool, id).await?;
    let collection = crate::models::collection::Collection::find(pool, collection_id).await?;
    Ok((item, collection))
}

async fn show_by_account_id(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path((account_id, segment)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    show(&state, peer, &headers, account_id, segment, &env).await
}

async fn show(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    account_id: String,
    segment: String,
    env: &RequestEnv,
) -> Response {
    let mut web = match crate::app::controllers::application_controller::begin_web_json(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: state.runtime.config.limited_federation_mode,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let resolved = match base_controller::resolve(
            state,
            env,
            Some(Param::Id(account_id)),
            &Options {
                require_account_signature: true,
                ..Options::default()
            },
        )
        .await?
        {
            Ok(resolved) => resolved,
            Err(response) => {
                let authorized_fetch_mode = state.authorized_fetch_mode().await?;
                let mut response = web.finish(response);
                crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
                    &mut response,
                    authorized_fetch_mode,
                );
                return Ok(response);
            }
        };

        let id = crate::app::controllers::collections_controller::parse_id(&segment)?;

        let account = resolved.account();

        let (item, collection) = load_item(state.reading(), account.id, id).await?;
        let collection_id = collection.id;

        let viewer = web
            .current
            .as_ref()
            .map(|current| current.user.account_id)
            .or_else(|| resolved.signed_request_account().map(|account| account.id));
        let policy = CollectionPolicy::load(
            state.reading(),
            collection_id,
            viewer,
            web.current.is_some(),
        )
        .await?;
        if !policy.show() {
            return Err(AppError::NotFound);
        }

        let wants_json = crate::app::controllers::collections_controller::wants_json(env, true)?;
        if !wants_json {
            return Err(AppError::Status(406));
        }
        let json = crate::app::services::collection_payload::featured_item_json(
            state.reading(),
            &state.runtime.renderer.ctx,
            &collection,
            &item,
        )
        .await?;

        let mut response = web.finish(base_controller::render(&json));
        base_controller::expires_in(&mut response, EXPIRES_IN, resolved.public_fetch_mode());
        crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
            &mut response,
            resolved.authorized_fetch_mode,
        );
        Ok(response)
    }
    .await;
    web.respond(result)
}
