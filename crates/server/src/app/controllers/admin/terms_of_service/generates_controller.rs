use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_html, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::terms_of_service_controller::{
    authorize, DRAFT_PATH, GENERATE_PATH, INDEX_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::admin::terms_of_service::generates::show::{self as show_view, Show};
use crate::app::views::admin::terms_of_service::{self as shared};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::error::AppResult;
use crate::models::terms_of_service::TermsOfService;
use crate::models::terms_of_service_generator::{Generator, VARIABLES};
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const OBJECT_NAME: &str = "terms_of_service_generator";

pub fn routes() -> Router<AppState> {
    Router::new().route(GENERATE_PATH, get(show).post(create))
}

fn assign(generator: &mut Generator, key: &str, value: Option<String>) {
    match key {
        "admin_email" => generator.admin_email = value,
        "arbitration_address" => generator.arbitration_address = value,
        "arbitration_website" => generator.arbitration_website = value,
        "choice_of_law" => generator.choice_of_law = value,
        "dmca_address" => generator.dmca_address = value,
        "dmca_email" => generator.dmca_email = value,
        "domain" => generator.domain = value,
        "jurisdiction" => generator.jurisdiction = value,
        "min_age" => generator.min_age = value,
        _ => {}
    }
}

fn read(generator: &Generator, key: &str) -> Option<String> {
    match key {
        "admin_email" => generator.admin_email.clone(),
        "arbitration_address" => generator.arbitration_address.clone(),
        "arbitration_website" => generator.arbitration_website.clone(),
        "choice_of_law" => generator.choice_of_law.clone(),
        "dmca_address" => generator.dmca_address.clone(),
        "dmca_email" => generator.dmca_email.clone(),
        "domain" => generator.domain.clone(),
        "jurisdiction" => generator.jurisdiction.clone(),
        "min_age" => generator.min_age.clone(),
        _ => None,
    }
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

        let hosts = state.hosts();
        let mut redis = state.redis.clone();
        let contact_email = state
            .runtime
            .settings
            .read_string(state.reading(), &mut redis, "site_contact_email")
            .await?;
        let generator = Generator {
            domain: Some(hosts.local_domain.clone()),
            admin_email: Some(contact_email),
            ..Generator::default()
        };
        render_show(&state, &mut web, &generator, &[]).await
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
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::terms_of_service::create)?;
        let params = Parameters::from_request(request).await?;
        params.require(OBJECT_NAME)?;

        let mut generator = Generator::default();
        for variable in VARIABLES {
            let key = variable.key();
            assign(
                &mut generator,
                key,
                params
                    .dig(&[OBJECT_NAME, key])
                    .and_then(action_controller::to_param_string),
            );
        }

        let missing = generator.validate();
        if missing.is_empty() {
            let today = crate::models::terms_of_service::today_utc();
            TermsOfService::create(
                state.writing(),
                &generator.render(&state.web.terms_of_service_template),
                "",
                None,
                None,
                today,
            )
            .await?;
            return Ok(finish_redirect(&mut web, DRAFT_PATH));
        }

        let messages: Vec<String> = missing.iter().map(|variable| variable.message()).collect();
        let rendered = render_show(&state, &mut web, &generator, &messages).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    generator: &Generator,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);

    let values: Vec<(String, Option<String>)> = show_view::VARIABLES
        .iter()
        .map(|key| ((*key).to_owned(), read(generator, key)))
        .collect();

    let body = show_view::render(&Show {
        locale: &locale,
        url: GENERATE_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        values: &values,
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
            current_path: GENERATE_PATH.to_owned(),
        },
    )
    .await
}
