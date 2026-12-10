use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::fasp::providers_controller::links;
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::fasp::debug::callbacks::{
    callback as item_view, index as index_view,
};
use crate::app::views::admin::fasp::shared;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::fasp::debug_callback::DebugCallback;
use crate::models::fasp::provider::Provider;
use crate::AppState;

pub const CALLBACKS_PATH: &str = "/admin/fasp/debug/callbacks";

pub fn callback_path(id: i64) -> String {
    format!("/admin/fasp/debug/callbacks/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new().route(CALLBACKS_PATH, get(index)).route(
        "/admin/fasp/debug/callbacks/{id}",
        axum::routing::delete(destroy),
    )
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::fasp_provider::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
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
        authorize(&web, crate::policies::fasp_provider::index)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let callback = DebugCallback::find(state.reading(), id).await?;
        callback.destroy(state.writing()).await?;
        Ok(finish_redirect(&mut web, CALLBACKS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let callbacks = DebugCallback::ordered(state.reading()).await?;
    let confirm = t(&locale, "admin.accounts.are_you_sure");

    let mut items = Vec::new();
    for callback in &callbacks {
        let provider = Provider::find(state.reading(), callback.fasp_provider_id).await?;
        let delete_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "close",
            t(&locale, "admin.fasp.debug.callbacks.delete"),
            &callback_path(callback.id),
            &[("method", "delete"), ("data-confirm", confirm)],
        );
        items.push(item_view::render(&item_view::Callback {
            provider_name: &provider.name,
            provider_base_url: &provider.base_url,
            ip: &callback.ip,
            created_at_iso8601: &crate::vendor::ruby_datetime::datetime_iso8601(
                callback.created_at.and_utc().timestamp(),
            )
            .unwrap_or_default(),
            request_body: &callback.request_body,
            delete_link: &delete_link,
        }));
    }

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        items: &items,
    });
    let title = index_view::page_title(&locale);
    let heading = shared::heading(
        t(&locale, index_view::TITLE_KEY),
        &links(state, &locale, CALLBACKS_PATH),
    );

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: CALLBACKS_PATH.to_owned(),
        },
    )
    .await
}
