use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page, finish_response};
use crate::app::controllers::admin::reports_controller::log;
use crate::app::controllers::admin::reports_controller::{render_show, report_path, REPORTS_PATH};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppError;
use crate::models::report::Report;
use crate::models::report_note::ReportNote;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const REPORT_NOTES_PATH: &str = "/admin/report_notes";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(REPORT_NOTES_PATH, axum::routing::post(create))
        .route("/admin/report_notes/{id}", axum::routing::delete(destroy))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::report::update)?;
        let params = Parameters::from_request(request).await?;
        params.require("report_note")?;
        let current = current_user(&web)?.clone();

        let field = |name: &str| params.dig_string(&["report_note", name]);
        let content = field("content").unwrap_or_default();
        let report_id = field("report_id")
            .map(|value| crate::vendor::ruby_coerce::to_i(&value))
            .unwrap_or_default();

        let report = Report::find(state.reading(), report_id).await?;

        let create_and_resolve = params.get("create_and_resolve").is_some();
        let create_and_unresolve = params.get("create_and_unresolve").is_some();

        match ReportNote::create(
            state.writing(),
            &mut state.redis.clone(),
            current.user.account_id,
            report_id,
            &content,
        )
        .await
        {
            Ok(_) => {}
            Err(AppError::Validation(message)) => {
                let locale = web.locale();
                let messages = error_messages::render(&locale, 1, &[message]);
                let autoplay = params.string("autoplay");
                let rendered = render_show(
                    &state,
                    &mut web,
                    &report,
                    autoplay.as_deref(),
                    &messages,
                    Some(&content),
                    true,
                )
                .await;
                return Ok(finish_page(&mut web, rendered));
            }
            Err(error) => return Err(error),
        }

        if create_and_resolve {
            report
                .resolve(
                    state.writing(),
                    &mut state.redis.clone(),
                    current.user.account_id,
                )
                .await?;
            log(&state, &web, "resolve", &report).await?;
        } else if create_and_unresolve {
            report
                .unresolve(state.writing(), &mut state.redis.clone())
                .await?;
            log(&state, &web, "reopen", &report).await?;
        }

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "admin.report_notes.created_msg").to_owned()),
        );
        let path = if create_and_resolve {
            REPORTS_PATH.to_owned()
        } else {
            report_path(report.id)
        };
        Ok(web.redirect_to(&path))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::report::update)?;
        let id = crate::auth::parse_id(&id)?;
        let note = ReportNote::find(state.reading(), id).await?;
        let report_id = note.report_id;
        note.destroy(state.writing(), &mut state.redis.clone())
            .await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "admin.report_notes.destroyed_msg").to_owned()),
        );
        Ok(web.redirect_to(&report_path(report_id)))
    }
    .await;
    finish_response(&mut web, result)
}
