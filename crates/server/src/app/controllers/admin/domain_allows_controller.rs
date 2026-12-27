use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page, finish_response};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::admin::domain_allows::new::{self as new_view, New};
use crate::app::views::admin_page;
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::models::domain_allow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const DOMAIN_ALLOWS_PATH: &str = "/admin/domain_allows";

pub const INSTANCES_PATH: &str = "/admin/instances";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/domain_allows", axum::routing::post(create))
        .route("/admin/domain_allows/new", get(new))
        .route("/admin/domain_allows/{id}", axum::routing::delete(destroy))
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::domain_allow::create)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let domain = query.get("_domain").cloned();
        render_new(&state, &mut web, domain.as_deref(), &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let account_id = authorize(&web, crate::policies::domain_allow::create)?;
        let params = Parameters::from_request(request).await?;
        params.require("domain_allow")?;
        let domain = params
            .dig_string(&["domain_allow", "domain"])
            .unwrap_or_default();

        let mut redis = state.redis.clone();
        Ok(
            match domain_allow::create(state.writing(), &mut redis, &domain).await {
                Ok(Ok(record)) => {
                    let target = crate::models::admin_action_log::LogTarget::from(&record);
                    log_action(state.writing(), account_id, "create", target).await?;
                    let locale = web.locale();
                    web.flash.set(
                        "notice",
                        Value::String(t(&locale, "admin.domain_allows.created_msg").to_owned()),
                    );
                    web.redirect_to(INSTANCES_PATH)
                }
                Ok(Err(error)) => {
                    let errors = vec![error.attribute_message()];
                    let rendered = render_new(&state, &mut web, Some(&domain), &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => web.halt(error),
            },
        )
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
        let id = crate::auth::parse_id(&id)?;
        let record = domain_allow::find(state.writing(), id).await?;
        let account_id = authorize(&web, crate::policies::domain_allow::destroy)?;

        let mut redis = state.redis.clone();
        crate::app::services::unallow_domain_service::call(
            state.writing(),
            &mut redis,
            &state.runtime.config,
            &record,
        )
        .await?;

        let target = crate::models::admin_action_log::LogTarget::from(&record);
        log_action(state.writing(), account_id, "destroy", target).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.domain_allows.destroyed_msg").to_owned()),
        );
        Ok(web.redirect_to(INSTANCES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    domain: Option<&str>,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = new_view::render(&New {
        locale: &locale,
        url: DOMAIN_ALLOWS_PATH,
        authenticity_token: Some(&token),
        domain,
        domain_errors: errors,
        error_messages: &messages,
    });
    let title = new_view::page_title(&locale);

    admin_page::render_plain(state, web, &locale, &title, &body, INSTANCES_PATH).await
}
