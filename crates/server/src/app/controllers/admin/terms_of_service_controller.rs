use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page, FORBIDDEN};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::terms_of_service::index::{self as index_view, Index, Live};
use crate::app::views::admin::terms_of_service::links::{self, Links};
use crate::app::views::admin::terms_of_service::{self as shared};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::terms_of_service::TermsOfService;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const INDEX_PATH: &str = "/admin/terms_of_service";

pub const DRAFT_PATH: &str = "/admin/terms_of_service/draft";

pub const HISTORY_PATH: &str = "/admin/terms_of_service/history";

pub const GENERATE_PATH: &str = "/admin/terms_of_service/generate";

pub fn preview_path(id: i64) -> String {
    format!("/admin/terms_of_service/{id}/preview")
}

pub fn test_path(id: i64) -> String {
    format!("/admin/terms_of_service/{id}/test")
}

pub fn distribution_path(id: i64) -> String {
    format!("/admin/terms_of_service/{id}/distribution")
}

pub fn routes() -> Router<AppState> {
    Router::new().route(INDEX_PATH, get(index))
}

pub fn authorize(
    web: &Web,
    allowed: impl Fn(&crate::policies::Actor<'_>) -> bool,
) -> AppResult<()> {
    let current = current_user(web)?;
    if allowed(&current.actor()) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

pub fn authorize_record(
    web: &Web,
    allowed: impl Fn(&crate::policies::Actor<'_>, &crate::policies::Record<'_>) -> bool,
    record: &TermsOfService,
) -> AppResult<()> {
    let current = current_user(web)?;
    let policy_record = crate::policies::Record {
        published: record.is_published(),
        notification_sent: record.notification_sent(),
        ..Default::default()
    };
    if allowed(&current.actor(), &policy_record) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

pub fn navigation(state: &AppState, locale: &str, current_path: &str) -> String {
    links::render(&Links {
        locale,
        current_path,
        index_path: INDEX_PATH,
        draft_path: DRAFT_PATH,
        history_path: HISTORY_PATH,
        assets: &state.web.assets,
    })
}

pub fn time_tag(date: chrono::NaiveDate, locale: &str) -> String {
    format!(
        "<time class=\"formatted\" datetime=\"{}\">{}</time>",
        date.format("%Y-%m-%d"),
        crate::vendor::action_view::escape_once_html(
            &crate::vendor::ruby_datetime::localized_date(date, locale)
        )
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
        authorize(&web, crate::policies::terms_of_service::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub fn markdown(text: &str) -> String {
    crate::app::lib::markdown::render(text)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let published = TermsOfService::published(state.reading()).await?;
    let current = published.first();
    let today = crate::models::terms_of_service::today_utc();

    let prepared = current.map(|record| {
        let effective_time = record.effective_date.map(|date| time_tag(date, &locale));
        let published_time = record
            .published_at
            .map(|at| time_tag(at.date(), &locale))
            .unwrap_or_default();
        let notified_time = record
            .notification_sent_at
            .map(|at| time_tag(at.date(), &locale));
        let notify_link = action_view::link_to(
            Some(&Content::text(t(
                &locale,
                "admin.terms_of_service.notify_users",
            ))),
            &preview_path(record.id),
            &[("class".to_owned(), AttrValue::str("link-button"))],
        );
        (
            record.is_effective(today),
            effective_time,
            published_time,
            notified_time,
            notify_link,
            markdown(&record.text),
            markdown(&record.changelog),
        )
    });

    let create_link = action_view::link_to(
        Some(&Content::text(t(&locale, "admin.terms_of_service.create"))),
        DRAFT_PATH,
        &[("class".to_owned(), AttrValue::str("button"))],
    );

    let live = prepared.as_ref().map(
        |(
            effective,
            effective_time,
            published_time,
            notified_time,
            notify_link,
            text_html,
            changelog_html,
        )| Live {
            effective: *effective,
            effective_time: effective_time.as_deref(),
            published_time,
            notified_time: notified_time.as_deref(),
            notify_link,
            text_html,
            changelog_html,
        },
    );

    let body = index_view::render(&Index {
        locale: &locale,
        live,
        create_link: &create_link,
    });
    let title = index_view::page_title(&locale);
    let heading = shared::heading(&locale, &navigation(state, &locale, INDEX_PATH));

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: INDEX_PATH.to_owned(),
        },
    )
    .await
}
