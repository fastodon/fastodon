use axum::routing::get;
use axum::Router;

use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/admin/disputes/strikes",
            get(crate::app::controllers::disputes::strikes_controller::admin_index),
        )
        .route(
            "/admin/disputes/strikes/{id}",
            get(crate::app::controllers::disputes::strikes_controller::admin_show),
        )
}
