pub mod base_controller;
pub mod data_sharing;
pub mod debug;
pub mod registrations_controller;

use axum::Router;

use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(registrations_controller::routes())
        .merge(data_sharing::v0::backfill_requests_controller::routes())
        .merge(data_sharing::v0::continuations_controller::routes())
        .merge(data_sharing::v0::event_subscriptions_controller::routes())
        .merge(debug::v0::callback::responses_controller::routes())
}
