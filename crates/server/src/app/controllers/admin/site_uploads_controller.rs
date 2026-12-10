use axum::extract::{ConnectInfo, Path, State};
use axum::http::header::REFERER;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::delete;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::views::views_i18n::t;
use crate::error::AppError;
use crate::models::site_upload::SiteUpload;
use crate::AppState;

pub const ADMIN_SETTINGS_PATH: &str = "/admin/settings";

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/site_uploads/{id}", delete(destroy))
}

pub async fn destroy(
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

        let record = match sqlx::query_as::<_, SiteUpload>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM site_uploads WHERE id = $1",
            crate::models::site_upload::COLUMNS
        )))
        .bind(id)
        .fetch_optional(state.writing())
        .await?
        {
            Some(record) => record,
            None => return Err(AppError::NotFound),
        };

        let allowed = web
            .current
            .as_ref()
            .is_some_and(|current| crate::policies::settings::destroy(&current.actor()));
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        let mut redis = state.redis.clone();
        record.destroy(state.writing(), &mut redis).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.site_uploads.destroyed_msg").to_owned()),
        );
        let back = headers
            .get(REFERER)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.starts_with('/') || value.starts_with(&web.routes.base()))
            .map(str::to_owned)
            .unwrap_or_else(|| ADMIN_SETTINGS_PATH.to_owned());
        Ok(finish_redirect(&mut web, &back))
    }
    .await;
    finish_response(&mut web, result)
}
