use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{begin_page, finish_response};
use crate::app::controllers::admin::terms_of_service_controller::{authorize_record, preview_path};
use crate::models::terms_of_service::TermsOfService;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/terms_of_service/{id}/test",
        axum::routing::post(create),
    )
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let id = crate::auth::parse_id(&id)?;
        let record = TermsOfService::find(state.reading(), id).await?;
        authorize_record(&web, crate::policies::terms_of_service::distribute, &record)?;
        let current = current_user(&web)?.clone();

        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            current.user.id,
            crate::app::workers::user_mail_delivery::Action::TermsOfServiceChanged {
                terms_of_service_id: record.id,
            },
            &locale,
            None,
        )
        .await?;
        Ok(web.redirect_to(&preview_path(record.id)))
    }
    .await;
    finish_response(&mut web, result)
}
