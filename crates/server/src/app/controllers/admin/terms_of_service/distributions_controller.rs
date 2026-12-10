use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::terms_of_service_controller::{authorize_record, INDEX_PATH};
use crate::error::AppError;
use crate::models::terms_of_service::TermsOfService;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/terms_of_service/{id}/distribution",
        axum::routing::post(create),
    )
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = TermsOfService::find(state.reading(), id).await?;
        authorize_record(&web, crate::policies::terms_of_service::distribute, &record)?;
        record.mark_notification_sent(state.writing()).await?;
        let mut redis = state.redis.clone();
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::admin_distribute_terms_of_service_notification(),
            vec![serde_json::json!(record.id)],
        )
        .await?;
        Ok(finish_redirect(&mut web, INDEX_PATH))
    }
    .await;
    finish_response(&mut web, result)
}
