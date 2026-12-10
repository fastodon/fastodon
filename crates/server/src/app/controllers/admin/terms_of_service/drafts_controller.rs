use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use chrono::Datelike;

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::terms_of_service_controller::{
    authorize, navigation, DRAFT_PATH, INDEX_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::terms_of_service::drafts::show::{self as show_view, Show};
use crate::app::views::admin::terms_of_service::{self as shared};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::error::AppResult;
use crate::models::terms_of_service::TermsOfService;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(DRAFT_PATH, get(show).patch(update).put(update))
}

fn month_names() -> Vec<String> {
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

async fn load_draft(state: &AppState) -> AppResult<TermsOfService> {
    if let Some(record) = TermsOfService::drafts(state.reading())
        .await?
        .into_iter()
        .next()
    {
        return Ok(record);
    }
    let text = TermsOfService::live(state.reading())
        .await?
        .into_iter()
        .next()
        .map(|record| record.text)
        .unwrap_or_default();
    Ok(TermsOfService::new(
        text,
        Some(crate::models::terms_of_service::today_utc() + chrono::Duration::days(10)),
    ))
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
        authorize(&web, crate::policies::terms_of_service::create)?;
        let record = load_draft(&state).await?;
        render_show(&state, &mut web, &record, &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let record = load_draft(&state).await?;
        crate::app::controllers::admin::terms_of_service_controller::authorize_record(
            &web,
            crate::policies::terms_of_service::update,
            &record,
        )?;
        let params = Parameters::from_request(request).await?;
        let publish = params
            .get("action_type")
            .and_then(action_controller::to_param_string)
            .as_deref()
            == Some("publish");
        let field = |name: &str| {
            params
                .dig(&[show_view::OBJECT_NAME, name])
                .and_then(action_controller::to_param_string)
                .unwrap_or_default()
        };
        let effective_date = {
            let get = |key: &str| {
                params
                    .dig(&[show_view::OBJECT_NAME, key])
                    .and_then(action_controller::to_param_string)
            };
            match (
                get("effective_date(1i)"),
                get("effective_date(2i)"),
                get("effective_date(3i)"),
            ) {
                (Some(year), Some(month), Some(day)) => {
                    match (year.parse(), month.parse(), day.parse()) {
                        (Ok(year), Ok(month), Ok(day)) => {
                            chrono::NaiveDate::from_ymd_opt(year, month, day)
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        };
        let published_at = publish.then(|| chrono::Utc::now().naive_utc());
        let result = if record.id == 0 {
            TermsOfService::create(
                state.writing(),
                &field("text"),
                &field("changelog"),
                effective_date,
                published_at,
                crate::models::terms_of_service::today_utc(),
            )
            .await
        } else {
            record
                .update(
                    state.writing(),
                    &field("text"),
                    &field("changelog"),
                    effective_date,
                    published_at,
                    crate::models::terms_of_service::today_utc(),
                )
                .await
        };
        Ok(match result {
            Ok(updated) => finish_redirect(
                &mut web,
                if updated.is_published() {
                    INDEX_PATH
                } else {
                    DRAFT_PATH
                },
            ),
            Err(error) => {
                let rendered = render_show(&state, &mut web, &record, &[error.to_string()]).await;
                finish_page(&mut web, rendered)
            }
        })
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    record: &TermsOfService,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let months = month_names();
    let date = record.effective_date.unwrap_or_else(|| {
        crate::models::terms_of_service::today_utc() + chrono::Duration::days(10)
    });
    let body = show_view::render(&Show {
        locale: &locale,
        url: DRAFT_PATH,
        authenticity_token: Some(&token),
        persisted_id: Some(record.id),
        error_messages: &messages,
        text: Some(&record.text),
        changelog: Some(&record.changelog),
        effective_date: Some((date.year(), date.month(), date.day())),
        start_year: date.year(),
        end_year: date.year() + 5,
        month_names: &months,
    });
    let title = show_view::page_title(&locale);
    let heading = shared::heading(&locale, &navigation(state, &locale, DRAFT_PATH));
    let actions = shared::back_link(&locale, &state.web.assets, INDEX_PATH);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: Some(&actions),
            body: &body,
            current_path: DRAFT_PATH.to_owned(),
        },
    )
    .await
}
