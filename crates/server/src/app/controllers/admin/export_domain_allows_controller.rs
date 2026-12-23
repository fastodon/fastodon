use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::admin::export_controller_concern::{
    accepts_csv, import_params, send_export_file,
};
use crate::app::views::admin::export_domain_allows::new::{self as new_view, New};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::admin_import::{self as import, Field};
use crate::models::domain_allow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const NEW_PATH: &str = "/admin/export_domain_allows/new";

pub const EXPORT_PATH: &str = "/admin/export_domain_allows/export";

pub const IMPORT_PATH: &str = "/admin/export_domain_allows/import";

pub const INSTANCES_PATH: &str = "/admin/instances";

pub const EXPORT_FILENAME: &str = "domain_allows.csv";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/export_domain_allows/new", get(new))
        .route("/admin/export_domain_allows/export", get(export))
        .route("/admin/export_domain_allows/export.csv", get(export))
        .route("/admin/export_domain_allows/import", post(import))
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::domain_allow::create)?;
        render_new(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn export(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::instance::index)?;
        if !accepts_csv(&env) {
            return Err(AppError::Status(406));
        }
        let domains = domain_allow::allowed_domains_db(state.reading()).await?;
        let mut rows: Vec<Vec<Option<String>>> = vec![vec![Some(import::DOMAIN_HEADER.to_owned())]];
        for domain in domains {
            rows.push(vec![Some(domain)]);
        }
        let data = crate::vendor::ruby_csv::generate(&rows);
        let response = send_export_file(data, EXPORT_FILENAME);
        Ok(web.finish(response))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn import(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let account_id = match authorize(&web, crate::policies::domain_allow::create) {
        Ok(account_id) => account_id,
        Err(error) => return finish_error(&mut web, error),
    };
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return finish_error(&mut web, error),
    };
    let locale = web.locale();

    let file = match import_params(&params) {
        Ok(file) => file,
        Err(_) => {
            web.flash.set(
                "error",
                Value::String(t(&locale, "admin.export_domain_allows.no_file").to_owned()),
            );
            return finish_redirect(&mut web, INSTANCES_PATH);
        }
    };

    let source = match file {
        Some(file) => match file.read().await {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => return finish_error(&mut web, AppError::Internal(error.to_string())),
        },
        None => String::new(),
    };

    if !import::validate(Some(&source)).is_empty() {
        let rendered = render_new(&state, &mut web).await;
        return finish_page(&mut web, rendered);
    }

    let rows = match import::csv_rows(&source) {
        Ok(rows) => rows,
        Err(_) => {
            let rendered = render_new(&state, &mut web).await;
            return finish_page(&mut web, rendered);
        }
    };

    let mut redis = state.redis.clone();
    for row in rows {
        let Some(domain) = row.iter().find_map(|(header, field)| {
            if header.as_deref() != Some(import::DOMAIN_HEADER) {
                return None;
            }
            match field {
                Field::Text(value) => value.clone(),
                _ => None,
            }
        }) else {
            continue;
        };
        let domain = crate::vendor::ruby_string::strip(&domain).to_owned();
        let domain = domain.as_str();
        match domain_allow::allowed_db(state.writing(), Some(domain)).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => return finish_error(&mut web, error),
        }
        match domain_allow::create(state.writing(), &mut redis, domain).await {
            Ok(Ok(record)) => {
                let target = LogTarget {
                    target_type: Some("DomainAllow".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.to_log_human_identifier().to_owned()),
                    ..LogTarget::default()
                };
                if let Err(error) = log_action(state.writing(), account_id, "create", target).await
                {
                    return finish_error(&mut web, error);
                }
            }
            Ok(Err(_)) => {}
            Err(error) => return finish_error(&mut web, error),
        }
    }

    web.flash.set(
        "notice",
        Value::String(t(&locale, "admin.domain_allows.created_msg").to_owned()),
    );
    finish_redirect(&mut web, INSTANCES_PATH)
}

async fn render_new(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let body = new_view::render(&New {
        locale: &locale,
        url: IMPORT_PATH,
        authenticity_token: Some(&token),
    });
    let title = new_view::page_title(&locale, new_view::TITLE_KEY);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: INSTANCES_PATH.to_owned(),
        },
    )
    .await
}
