pub mod authorizations_controller;
pub mod authorized_applications_controller;
pub mod tokens_controller;
pub mod userinfo_controller;

pub fn disabled_application_routes() -> axum::Router<crate::AppState> {
    use axum::routing::get;

    async fn forbidden() -> axum::http::StatusCode {
        axum::http::StatusCode::FORBIDDEN
    }

    axum::Router::new()
        .route("/oauth/applications", get(forbidden).post(forbidden))
        .route("/oauth/applications/new", get(forbidden))
        .route("/oauth/applications/{id}/edit", get(forbidden))
        .route(
            "/oauth/applications/{id}",
            get(forbidden)
                .patch(forbidden)
                .put(forbidden)
                .delete(forbidden),
        )
}
