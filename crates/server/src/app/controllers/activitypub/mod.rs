pub mod base_controller;
pub mod collections_controller;
pub mod contexts_controller;
pub mod feature_authorizations_controller;
pub mod featured_collections_controller;
pub mod followers_synchronizations_controller;
pub mod inboxes_controller;
pub mod likes_controller;
pub mod outboxes_controller;
pub mod quote_authorizations_controller;
pub mod replies_controller;

use axum::Router;

use crate::AppState;

pub fn routes(limited_federation_mode: bool) -> Router<AppState> {
    Router::new()
        .merge(collections_controller::routes())
        .merge(contexts_controller::routes())
        .merge(feature_authorizations_controller::routes())
        .merge(featured_collections_controller::routes())
        .merge(followers_synchronizations_controller::routes())
        .merge(inboxes_controller::routes())
        .merge(likes_controller::routes())
        .merge(outboxes_controller::routes())
        .merge(quote_authorizations_controller::routes())
        .merge(replies_controller::routes())
        .layer(axum::middleware::from_fn(
            crate::app::controllers::concerns::api::content_security_policy::layer,
        ))
        .layer(axum::middleware::from_fn(move |request, next| async move {
            crate::app::controllers::concerns::api::caching_concern::layer(
                limited_federation_mode,
                request,
                next,
            )
            .await
        }))
}
