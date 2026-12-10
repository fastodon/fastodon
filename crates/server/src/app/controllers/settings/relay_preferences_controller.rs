//! `Settings::RelayPreferencesController`: opting in to the relays that require it.

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_page, finish_redirect,
};
use crate::app::models::form::relay_preferences_batch::{self, Batch};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::relay_preferences::show::{self as show_view, RelayRow, Show};
use crate::error::{AppError, AppResult};
use crate::models::relay::Relay;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const RELAY_PREFERENCES_PATH: &str = "/settings/relay_preferences";

pub fn routes() -> Router<AppState> {
    Router::new().route(RELAY_PREFERENCES_PATH, get(show).patch(update).put(update))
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
    let rendered = render_show(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

/// `params.expect(form_relay_preferences_batch: [relay_ids: []])`.
fn resource_params(params: &Parameters) -> AppResult<Vec<i64>> {
    let batch = params.require(show_view::OBJECT_NAME)?;
    let values = match batch.get("relay_ids") {
        Some(serde_json::Value::Array(items)) if !items.is_empty() => items
            .iter()
            .filter_map(action_controller::to_param_string)
            .collect::<Vec<_>>(),
        _ => {
            return Err(action_controller::parameter_missing(show_view::OBJECT_NAME));
        }
    };
    Ok(relay_preferences_batch::relay_ids(
        values.iter().map(String::as_str),
    ))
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
        let current = web
            .current
            .clone()
            .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
        let relay_ids = resource_params(&params)?;
        let account =
            crate::models::account::find(state.writing(), current.user.account_id).await?;

        let mut redis = state.redis.clone();
        let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
            loader: &crate::vendor::json_ld::context::NoRemoteContexts,
            authorized_fetch_mode: state.authorized_fetch_mode().await?,
            created: &crate::app::services::activitypub_context::signature_created(
                chrono::Utc::now(),
            ),
        };
        Batch {
            pool: state.writing(),
            redis: &mut redis,
            renderer: &state.runtime.renderer,
            payload_context: &payload_context,
            current_account: &account,
        }
        .save(&relay_ids)
        .await?;

        Ok(finish_redirect(&mut web, RELAY_PREFERENCES_PATH))
    }
    .await;
    web.respond(result)
}

async fn render_show(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let enabled = crate::models::relay_preference::enabled_relay_ids(
        state.reading(),
        current.user.account_id,
    )
    .await?;
    let relays = Relay::opt_in_enabled(state.reading()).await?;
    let mut actors = Vec::with_capacity(relays.len());
    for relay in &relays {
        let actor = crate::models::account::find(state.reading(), relay.account_id).await?;
        let bio = bio_html(state, &actor).await?;
        actors.push((actor, bio));
    }
    let rows: Vec<RelayRow<'_>> = relays
        .iter()
        .zip(&actors)
        .map(|(relay, (actor, bio))| RelayRow {
            id: relay.id,
            display_name: &actor.display_name,
            bio_html: bio,
            enabled: enabled.contains(&relay.id),
        })
        .collect();

    let hosts = state.hosts();
    let site_hostname = crate::app::helpers::instance_helper::site_hostname(&hosts.local_domain)
        .unwrap_or_else(|| hosts.local_domain.clone());
    let token = web.csrf_token();
    let body = show_view::render(&Show {
        locale: &locale,
        url: RELAY_PREFERENCES_PATH,
        authenticity_token: Some(&token),
        site_hostname: &site_hostname,
        relays: &rows,
    });
    let title = show_view::page_title(&locale);
    let heading = show_view::heading(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: RELAY_PREFERENCES_PATH.to_owned(),
        },
    )
    .await
}

/// `account_bio_format(relay.account)`.
async fn bio_html(
    state: &AppState,
    account: &crate::models::account::AccountRow,
) -> AppResult<String> {
    let note = account.note.clone();
    let local = account.is_local();
    let mut redis = state.redis.clone();
    crate::app::lib::inline_renderer::with_resolved_mentions(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        move |context| {
            crate::app::helpers::formatting_helper::account_bio_format(&note, local, context)
                .into_string()
        },
    )
    .await
}
