//! `Admin::ModerationSuggestionsController`.

use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, current_user, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::moderation_subscriptions_controller::check_feature_enabled;
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::moderation_subscriptions::links as links_view;
use crate::app::views::admin::moderation_suggestions::moderation_suggestions::{
    self as suggestions_view, AdvisoryEntry, Subscription, SuggestionEntry,
};
use crate::app::views::admin::moderation_suggestions::{
    index as index_view, moderation_suggestion_target as target_view,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::i18n_t_with;
use crate::error::{AppError, AppResult};
use crate::models::moderation_subscription;
use crate::models::moderation_subscription_advisory::{target_type_value, Advisory};
use crate::models::moderation_suggestion::Suggestion;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/moderation_suggestions", get(index))
        .route(
            "/admin/moderation_suggestions/{id}",
            axum::routing::delete(destroy),
        )
        .route("/admin/moderation_suggestions/{id}/apply", post(apply))
}

/// `set_moderation_suggestion`.
async fn find(state: &AppState, id: &str) -> AppResult<Suggestion> {
    let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
    Suggestion::find(state.reading(), id).await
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
        check_feature_enabled(&state)?;
        authorize(&web, crate::policies::moderation_suggestion::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn destroy(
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
        check_feature_enabled(&state)?;
        let suggestion = find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_suggestion::dismiss)?;

        // Every suggestion for the target is dismissed.
        suggestion.dismiss_target(state.writing()).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(i18n_t_with(
                &locale,
                "admin.moderation_suggestions.destroyed_msg",
                &[("target_key", &suggestion.target_key)],
            )),
        );
        let path = web.routes.admin_moderation_suggestions_path();
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

/// `apply` calls `ApplyModerationSuggestion`, which upstream does not define (the service is
/// `ApplyModerationSuggestionService`), so an authorized request fails with a `NameError`.
pub async fn apply(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result: AppResult<Response> = async {
        check_feature_enabled(&state)?;
        find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_suggestion::apply)?;
        Err(AppError::Internal(
            "NameError: uninitialized constant \
             Admin::ModerationSuggestionsController::ApplyModerationSuggestion"
                .to_owned(),
        ))
    }
    .await;
    finish_response(&mut web, result)
}

/// `current_state_by_target`, by domain, and the state of a domain it does not list.
async fn current_states(
    state: &AppState,
    domains: &[String],
) -> AppResult<(HashMap<String, &'static str>, &'static str)> {
    if state.runtime.config.limited_federation_mode {
        let allowed =
            crate::models::domain_allow::existing_domains(state.reading(), domains).await?;
        Ok((
            allowed
                .into_iter()
                .map(|domain| (domain, "accept"))
                .collect(),
            "reject",
        ))
    } else {
        let blocks = crate::models::domain_block::severities_for(state.reading(), domains).await?;
        Ok((
            blocks
                .into_iter()
                .map(|(domain, severity)| {
                    // `DOMAIN_BLOCK_SEVERITY_TO_ACTION.fetch(domain_block.severity, 'accept')`
                    let action = severity
                        .and_then(|severity| {
                            moderation_subscription::domain_block_severity_to_action(
                                severity.name(),
                            )
                        })
                        .unwrap_or("accept");
                    (domain, action)
                })
                .collect(),
            "accept",
        ))
    }
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let can_apply = crate::policies::moderation_suggestion::apply(&current_user(web)?.actor());

    // `pending_review.reorder(target_type: :asc, target_key: :asc).distinct`; domains are the
    // only target type.
    let domain_type = target_type_value("domain");
    let domains: Vec<String> = Suggestion::pending_targets(state.reading())
        .await?
        .into_iter()
        .filter(|(target_type, _)| Some(*target_type) == domain_type)
        .map(|(_, key)| key)
        .collect();

    let suggestions = Suggestion::for_domains(state.reading(), &domains).await?;
    let mut advisories = Advisory::for_domains(state.reading(), &domains).await?;
    // `advisories.sort_by! { |advisory| advisory.moderation_subscription.priority }`
    advisories.sort_by_key(|(_, priority)| *priority);
    let (states, default_state) = current_states(state, &domains).await?;

    let mut ids: Vec<i64> = advisories
        .iter()
        .map(|(advisory, _)| advisory.moderation_subscription_id)
        .chain(
            suggestions
                .iter()
                .filter_map(|suggestion| suggestion.moderation_subscription_id),
        )
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let names = moderation_subscription::names(state.reading(), &ids).await?;
    let subscription = |id: Option<i64>| {
        id.and_then(|id| {
            names.get(&id).map(|name| Subscription {
                id,
                name: name.as_deref(),
            })
        })
    };
    let material_symbol = |icon: &str| {
        crate::app::helpers::application_helper::material_symbol(&state.web.assets, icon)
    };

    let mut items = Vec::new();
    for domain in &domains {
        let target_suggestions: Vec<&Suggestion> = suggestions
            .iter()
            .filter(|suggestion| &suggestion.target_key == domain)
            .collect();
        // The targets are those of pending suggestions, so each has one.
        let Some(first) = target_suggestions.first() else {
            continue;
        };
        let advisory_entries: Vec<AdvisoryEntry<'_>> = advisories
            .iter()
            .filter(|(advisory, _)| &advisory.target_key == domain)
            .map(|(advisory, _)| AdvisoryEntry {
                action: advisory.action_name().unwrap_or_default(),
                subscription: subscription(Some(advisory.moderation_subscription_id)),
            })
            .collect();
        let suggestion_entries: Vec<SuggestionEntry<'_>> = target_suggestions
            .iter()
            .map(|suggestion| SuggestionEntry {
                id: suggestion.id,
                action: suggestion.action_name().unwrap_or_default(),
                subscription: subscription(suggestion.moderation_subscription_id),
            })
            .collect();
        let partial = suggestions_view::render(&suggestions_view::ModerationSuggestions {
            locale: &locale,
            routes: &web.routes,
            advisories: &advisory_entries,
            suggestions: &suggestion_entries,
            can_apply,
            material_symbol: &material_symbol,
        })?;
        items.push(target_view::render(&target_view::Target {
            locale: &locale,
            routes: &web.routes,
            target_key: domain,
            current_state: states.get(domain).copied().unwrap_or(default_state),
            first_suggestion_id: first.id,
            material_symbol: &material_symbol,
            suggestions: &partial,
        })?);
    }

    let path = web.routes.admin_moderation_suggestions_path();
    let links = links_view::render(&links_view::Links {
        locale: &locale,
        routes: &web.routes,
        current_path: &path,
        material_symbol: &material_symbol,
    });
    let heading = index_view::heading(&locale, &links);
    let body = index_view::render(&index_view::Index {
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
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: path,
        },
    )
    .await
}
