use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_page, finish_redirect,
};
use crate::app::controllers::settings::featured_tags_controller::{navigation, new_notice};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::verifications::show::{self as show_view, Show};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::{self, Parameters};
use chrono::Datelike;

use crate::AppState;

pub const VERIFICATION_PATH: &str = "/settings/verification";

pub fn routes() -> Router<AppState> {
    Router::new().route(VERIFICATION_PATH, get(show).patch(update).put(update))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_show(&state, &mut web, &[]).await;
    finish_page(&mut web, rendered)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        params.require("account")?;
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };

        let domains: Option<Vec<String>> = params
            .dig(&["account", "attribution_domains"])
            .and_then(action_controller::to_param_string)
            .map(|value| {
                value
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });

        let mut redis = state.redis.clone();
        let mut account =
            crate::models::account::find(state.writing(), current.user.account_id).await?;
        let attributes = crate::models::account::AccountAttributes {
            attribution_domains: domains.map(Some),
            ..crate::models::account::AccountAttributes::default()
        };

        match crate::app::services::update_account_service::call(
            state.writing(),
            &mut redis,
            &mut account,
            &attributes,
        )
        .await
        {
            Ok(()) => {}
            Err(AppError::Validation(message)) => {
                let errors = vec![message];
                let rendered = render_show(&state, &mut web, &errors).await;
                return Ok(finish_page(&mut web, rendered));
            }
            Err(error) => return Err(error),
        }

        crate::app::workers::activitypub::update_distribution_worker::enqueue_debounced(
            &mut redis, account.id,
        )
        .await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, VERIFICATION_PATH))
    }
    .await;
    web.respond(result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), current.user.account_id).await?;

    let verified_links: Vec<String> = account
        .fields()
        .into_iter()
        .filter(crate::models::account_field::Field::is_verified)
        .map(|field| field.value)
        .collect();

    let account_url = state
        .runtime
        .renderer
        .ctx
        .uris
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(&account),
        ))
        .unwrap_or_default();

    let hosts = state.hosts();
    let local_username_and_domain = format!("{}@{}", account.username, hosts.local_domain);

    let display_name = crate::app::helpers::accounts_helper::display_name(
        Some(&account.display_name),
        &account.username,
        false,
        |text| text.to_owned(),
    )
    .text;
    let attribution_name = crate::app::helpers::settings_helper::author_attribution_name(
        Some(&account),
        &state.runtime.renderer.paperclip,
        &web.routes,
        |text| text.to_owned(),
    )
    .unwrap_or_default();

    let preview_url = crate::app::helpers::routing_helper::frontend_asset_url(
        show_view::PREVIEW_ASSET,
        None,
        &state.vite.config,
        &state.vite.manifest,
        &state.runtime.renderer.ctx.assets,
        &state.runtime.renderer.ctx.routes,
    )
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    let logo = crate::app::helpers::branding_helper::logo_as_symbol_icon(&state.web.assets);

    let today = chrono::Utc::now().date_naive();
    let one_year_ago =
        chrono::NaiveDate::from_ymd_opt(today.year() - 1, today.month(), today.day())
            .or_else(|| chrono::NaiveDate::from_ymd_opt(today.year() - 1, today.month(), 28))
            .unwrap_or(today)
            .format("%Y-%m-%d")
            .to_string();

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let heading_navigation = navigation(state, &locale, VERIFICATION_PATH);
    let notice = new_notice(state, &locale);

    let body = show_view::render(&Show {
        locale: &locale,
        url: VERIFICATION_PATH,
        account_id: account.id,
        authenticity_token: Some(&token),
        error_messages: &messages,
        profile_new_notice: &notice,
        account_url: &account_url,
        local_username_and_domain: &local_username_and_domain,
        display_name: &display_name,
        attribution_name: &attribution_name,
        attribution_domains: &account.attribution_domains.clone().unwrap_or_default(),
        verified_links: &verified_links,
        assets: &state.web.assets,
        preview_url: &preview_url,
        logo: &logo,
        one_year_ago: &one_year_ago,
    });
    let title = show_view::page_title(&locale);
    let heading = show_view::heading(&locale, &heading_navigation);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: VERIFICATION_PATH.to_owned(),
        },
    )
    .await
}
