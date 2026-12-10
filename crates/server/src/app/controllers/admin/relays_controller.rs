use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::relays::index::{self as index_view, Index};
use crate::app::views::admin::relays::new::{self as new_view, New};
use crate::app::views::admin::relays::relay::{self as item_view, Relay as RelayItem, Status};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::relay::{Direction, NewRelay, Relay, State as RelayState};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const RELAYS_PATH: &str = "/admin/relays";

pub const NEW_RELAY_PATH: &str = "/admin/relays/new";

pub fn relay_path(id: i64) -> String {
    format!("/admin/relays/{id}")
}

pub fn enable_relay_path(id: i64) -> String {
    format!("/admin/relays/{id}/enable")
}

pub fn disable_relay_path(id: i64) -> String {
    format!("/admin/relays/{id}/disable")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/relays", get(index).post(create))
        .route("/admin/relays/new", get(new))
        .route("/admin/relays/{id}", axum::routing::delete(destroy))
        .route("/admin/relays/{id}/enable", post(enable))
        .route("/admin/relays/{id}/disable", post(disable))
}

async fn warn_signatures_not_enabled(
    state: &AppState,
    web: &mut Web,
    locale: &str,
) -> AppResult<()> {
    if state.authorized_fetch_mode().await? {
        web.flash.set_now(
            "error",
            serde_json::Value::String(t(locale, "admin.relays.signatures_not_enabled").to_owned()),
        );
    }
    Ok(())
}

fn log_target(relay: &Relay) -> LogTarget {
    LogTarget {
        target_type: Some("Relay".to_owned()),
        target_id: Some(relay.id),
        human_identifier: Some(relay.to_log_human_identifier().to_owned()),
        route_param: None,
        permalink: None,
    }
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
        authorize(&web, crate::policies::relay::update)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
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
        let locale = web.locale();
        warn_signatures_not_enabled(&state, &mut web, &locale).await?;
        authorize(&web, crate::policies::relay::update)?;
        render_new(&state, &mut web, &RelayForm::default(), &[], 0).await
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
        let locale = web.locale();
        warn_signatures_not_enabled(&state, &mut web, &locale).await?;
        let account_id = authorize(&web, crate::policies::relay::update)?;
        let params = Parameters::from_request(request).await?;

        params.require("relay")?;
        let param = |key: &str| {
            params
                .dig(&["relay", key])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let form = RelayForm {
            acct: param("acct").map(|acct| crate::models::relay::normalize_acct(&acct)),
            direction: param("direction")
                .as_deref()
                .and_then(Direction::from_name)
                .unwrap_or(Direction::Bidirectional),
            requires_opt_in: crate::vendor::active_model::truthy(
                param("requires_opt_in").as_deref(),
            ),
        };

        // `@relay.valid?(:preflight)`: a handle is required before anything is fetched.
        let acct = form.acct.clone().unwrap_or_default();
        if crate::vendor::ruby_string::is_blank(&acct) {
            let errors = vec![crate::app::lib::validation_error_formatter::t(
                "errors.messages.blank",
                &[],
            )];
            let rendered = render_new(&state, &mut web, &form, &errors, errors.len()).await;
            return Ok(finish_page(&mut web, rendered));
        }

        let actor = {
            let runtime = state.runtime.clone();
            let now = chrono::Utc::now();
            let date = crate::app::services::activitypub_context::http_date(now);
            let loader = runtime.loader(&date);
            let mut redis = state.redis.clone();
            let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
            let store = runtime.storage_backend()?;
            let storage = crate::models::concerns::attachmentable::Storage {
                options: &runtime.renderer.paperclip,
                store: &store,
            };
            crate::app::services::activitypub_fetch_relay_service::call(
                &mut context,
                &storage,
                &acct,
            )
            .await?
        };
        let actor = match actor {
            Ok(actor) => actor,
            Err(message) => {
                let rendered = render_new(&state, &mut web, &form, &[message], 1).await;
                return Ok(finish_page(&mut web, rendered));
            }
        };

        let new_relay = NewRelay {
            account_id: actor.id,
            uri: &actor.uri,
            inbox_url: &actor.inbox_url,
            direction: form.direction,
            requires_opt_in: form.requires_opt_in,
        };
        let relay = match Relay::create(state.writing(), &new_relay).await {
            Ok(relay) => relay,
            Err(AppError::Validation(_)) => {
                // The failed validation is on `uri`, which the form has no field for: only the
                // error banner shows it.
                let rendered = render_new(&state, &mut web, &form, &[], 1).await;
                return Ok(finish_page(&mut web, rendered));
            }
            Err(error) => return Err(error),
        };

        log_action(state.writing(), account_id, "create", log_target(&relay)).await?;

        let mut redis = state.redis.clone();
        relay
            .enable(state.writing(), &mut redis, &web.routes)
            .await?;
        Ok(finish_redirect(&mut web, RELAYS_PATH))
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
    act(state, peer, headers, id, Action::Destroy).await
}

pub async fn enable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    act(state, peer, headers, id, Action::Enable).await
}

pub async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    act(state, peer, headers, id, Action::Disable).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Destroy,
    Enable,
    Disable,
}

async fn act(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    id: String,
    action: Action,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let relay = Relay::find(state.writing(), id).await?;
        if action == Action::Enable {
            let locale = web.locale();
            warn_signatures_not_enabled(&state, &mut web, &locale).await?;
        }
        let account_id = authorize(&web, crate::policies::relay::update)?;

        let mut redis = state.redis.clone();
        let outcome = match action {
            Action::Destroy => {
                relay
                    .destroy(state.writing(), &mut redis, &web.routes)
                    .await
            }
            Action::Enable => relay
                .enable(state.writing(), &mut redis, &web.routes)
                .await
                .map(|_| ()),
            Action::Disable => relay
                .disable(state.writing(), &mut redis, &web.routes)
                .await
                .map(|_| ()),
        };
        outcome?;

        let name = match action {
            Action::Destroy => "destroy",
            Action::Enable => "enable",
            Action::Disable => "disable",
        };
        log_action(state.writing(), account_id, name, log_target(&relay)).await?;
        Ok(finish_redirect(&mut web, RELAYS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let relays = Relay::all_with_display_names(state.reading()).await?;

    let confirm = t(&locale, "admin.accounts.are_you_sure");

    let items: Vec<String> = relays
        .iter()
        .map(|(relay, display_name)| {
            let status = match relay.state() {
                Some(RelayState::Accepted) => Status::Accepted,
                Some(RelayState::Pending) => Status::Pending,
                _ => Status::Other,
            };
            let toggle = match status {
                Status::Accepted => {
                    crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                        &state.web.assets,
                        "power_off",
                        t(&locale, "admin.relays.disable"),
                        &disable_relay_path(relay.id),
                        &[("method", "post"), ("data-confirm", confirm)],
                    )
                }
                Status::Pending => String::new(),
                Status::Other => crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "power_off",
                    t(&locale, "admin.relays.enable"),
                    &enable_relay_path(relay.id),
                    &[("method", "post"), ("data-confirm", confirm)],
                ),
            };
            let delete = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(&locale, "admin.relays.delete"),
                &relay_path(relay.id),
                &[("method", "delete"), ("data-confirm", confirm)],
            );
            item_view::render(&RelayItem {
                locale: &locale,
                display_name,
                uri: &relay.uri,
                bidirectional: relay.is_bidirectional(),
                requires_opt_in: relay.requires_opt_in,
                status,
                assets: &state.web.assets,
                toggle_link: &toggle,
                delete_link: &delete,
            })
        })
        .collect();

    let heading_actions = index_view::heading_actions(&locale, items.is_empty(), NEW_RELAY_PATH);
    let body = index_view::render(&Index {
        locale: &locale,
        items: &items,
    });
    let title = index_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&heading_actions),
            body: &body,
            current_path: RELAYS_PATH.to_owned(),
        },
    )
    .await
}

/// What the new-relay form was submitted with, echoed back when it is rendered again.
struct RelayForm {
    /// `None` until the form is submitted, so a fresh form has no value for the handle.
    acct: Option<String>,
    direction: Direction,
    requires_opt_in: bool,
}

impl Default for RelayForm {
    fn default() -> Self {
        Self {
            acct: None,
            direction: Direction::Bidirectional,
            requires_opt_in: false,
        }
    }
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    form: &RelayForm,
    acct_errors: &[String],
    error_count: usize,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = if error_count == 0 {
        String::new()
    } else {
        error_messages::render(&locale, error_count, &[])
    };
    let body = new_view::render(&New {
        locale: &locale,
        url: RELAYS_PATH,
        authenticity_token: Some(&token),
        acct: form.acct.as_deref(),
        acct_errors,
        direction: form.direction.name(),
        requires_opt_in: form.requires_opt_in,
        error_messages: &messages,
    });
    let title = new_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: RELAYS_PATH.to_owned(),
        },
    )
    .await
}
