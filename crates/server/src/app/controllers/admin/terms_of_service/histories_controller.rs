use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{begin_page, finish_page};
use crate::app::controllers::admin::terms_of_service_controller::{
    authorize, markdown, navigation, HISTORY_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::terms_of_service::histories::show::{self as show_view, Entry, Show};
use crate::app::views::admin::terms_of_service::{self as shared};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::error::AppResult;
use crate::models::terms_of_service::TermsOfService;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(HISTORY_PATH, get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::terms_of_service::index)?;
        render_show(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_show(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let records = TermsOfService::published(state.reading()).await?;

    let prepared: Vec<(String, Option<String>, String)> = records
        .iter()
        .map(|record| {
            (
                record
                    .published_at
                    .map(|at| crate::vendor::ruby_datetime::localized_date(at.date(), &locale))
                    .unwrap_or_default(),
                record
                    .effective_date
                    .map(|date| format!("/terms-of-service/{}", date.format("%Y-%m-%d"))),
                markdown(&record.changelog),
            )
        })
        .collect();
    let entries: Vec<Entry<'_>> = prepared
        .iter()
        .map(|(label, path, changelog)| Entry {
            published_label: label,
            version_path: path.as_deref(),
            changelog_html: changelog,
        })
        .collect();

    let body = show_view::render(&Show {
        locale: &locale,
        entries: &entries,
    });
    let title = show_view::page_title(&locale);
    let heading = shared::heading(&locale, &navigation(state, &locale, HISTORY_PATH));

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: HISTORY_PATH.to_owned(),
        },
    )
    .await
}
