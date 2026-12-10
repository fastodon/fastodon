use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page};
use crate::app::controllers::admin::terms_of_service_controller::{
    authorize_record, distribution_path, markdown, preview_path, test_path, INDEX_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::terms_of_service::previews::show::{self as show_view, Show};
use crate::app::views::admin::terms_of_service::{self as shared};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::{t, t_count_or, t_with};
use crate::error::{AppError, AppResult};
use crate::models::terms_of_service::TermsOfService;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/terms_of_service/{id}/preview", get(show))
}

pub async fn show(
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
        render_show(&state, &mut web, &record).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    record: &TermsOfService,
) -> AppResult<page::Rendered> {
    let current = current_user(web)?.clone();
    let locale = web.locale();

    let recipients = record.scope_for_notification(state.reading()).await?;
    let user_count = recipients.len() as i64;
    let display_count =
        crate::vendor::number_helper::number_with_delimiter_for_locale(user_count, &locale)
            .unwrap_or_else(|| user_count.to_string());

    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(current.user.id)
        .fetch_one(state.reading())
        .await?;

    let test_link = action_view::link_to(
        Some(&Content::text(t_with(
            &locale,
            "admin.terms_of_service.preview.send_preview",
            &[("email", &email)],
        ))),
        &test_path(record.id),
        &[
            (
                "class".to_owned(),
                AttrValue::str("button button-secondary"),
            ),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    );
    let distribution_link = action_view::link_to(
        Some(&Content::text(
            t_count_or(
                &locale,
                "admin.terms_of_service.preview.send_to_all",
                user_count,
            )
            .replace("%{display_count}", &display_count),
        )),
        &distribution_path(record.id),
        &[
            ("class".to_owned(), AttrValue::str("button")),
            (
                "data-confirm".to_owned(),
                AttrValue::str(t(&locale, "admin.reports.are_you_sure")),
            ),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    );

    let published_date = record
        .published_at
        .map(|at| crate::vendor::ruby_datetime::localized_date(at.date(), &locale))
        .unwrap_or_default();

    let body = show_view::render(&Show {
        locale: &locale,
        user_count,
        display_count: &display_count,
        published_date: &published_date,
        changelog_html: &markdown(&record.changelog),
        test_link: &test_link,
        distribution_link: &distribution_link,
    });
    let title = show_view::page_title(&locale);
    let actions = shared::back_link(&locale, &state.web.assets, INDEX_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: preview_path(record.id),
        },
    )
    .await
}
