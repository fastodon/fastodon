//! `Admin::ModerationSubscriptionsController`.

use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, current_user, finish_error, finish_page, finish_redirect,
    finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::moderation_subscriptions::{
    advisory as advisory_view, edit as edit_view, form as form_view, index as index_view,
    links as links_view, logs as logs_view, moderation_subscription as item_view, new as new_view,
    show as show_view, OBJECT_NAME,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::i18n_t_with;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::{ActionLog, LogTarget};
use crate::models::moderation_subscription::{Attributes, Error, ModerationSubscription};
use crate::models::moderation_subscription_advisory::{self as advisory, Advisory};
use crate::vendor::action_controller::{parameter_missing, to_param_string, Parameters};
use crate::AppState;

/// `Kaminari.config.default_per_page`.
const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/moderation_subscriptions", get(index).post(create))
        .route("/admin/moderation_subscriptions/new", get(new))
        .route("/admin/moderation_subscriptions/logs", get(logs))
        .route("/admin/moderation_subscriptions/{id}/edit", get(edit))
        .route(
            "/admin/moderation_subscriptions/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

/// `check_feature_enabled`: `ActionController::RoutingError`, a 404, when the feature is off.
pub(crate) fn check_feature_enabled(state: &AppState) -> AppResult<()> {
    if crate::support::mastodon::feature::moderation_subscriptions_enabled(
        state.runtime.config.experimental_features.as_deref(),
    ) {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// `set_moderation_subscription`.
async fn find(state: &AppState, id: &str) -> AppResult<ModerationSubscription> {
    let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
    ModerationSubscription::find(state.reading(), id).await
}

/// `log_action action, @moderation_subscription`.
async fn log(
    state: &AppState,
    web: &Web,
    action: &str,
    subscription: &ModerationSubscription,
) -> AppResult<()> {
    let account_id = current_user(web)?.user.account_id;
    log_action(
        state.writing(),
        account_id,
        action,
        LogTarget {
            target_type: Some("ModerationSubscription".to_owned()),
            target_id: Some(subscription.id),
            human_identifier: subscription.to_log_human_identifier().map(str::to_owned),
            route_param: None,
            permalink: None,
        },
    )
    .await?;
    Ok(())
}

/// Assigns `params.expect(moderation_subscription: [:name, :url, :priority, :list_action,
/// :apply_conditions, :retract_automatically])`. A key with a value that is not a scalar is
/// not permitted, and the others are dropped.
fn assign(attributes: &mut Attributes, params: &Parameters) -> AppResult<()> {
    let Value::Object(fields) = params.require(OBJECT_NAME)? else {
        return Err(parameter_missing(OBJECT_NAME));
    };
    for (key, value) in fields {
        let value = match value {
            Value::Null => None,
            other => match to_param_string(other) {
                Some(value) => Some(value),
                None => continue,
            },
        };
        match key.as_str() {
            "name" => attributes.name = value,
            "url" => attributes.url = value,
            "priority" => attributes.priority = value,
            "list_action" => attributes.assign_list_action(value.as_deref())?,
            // `apply_conditions=(conditions)` reads `conditions.to_s`.
            "apply_conditions" => {
                attributes.assign_apply_conditions(value.as_deref().unwrap_or_default())?
            }
            "retract_automatically" => {
                attributes.retract_automatically =
                    crate::vendor::active_model::cast(value.as_deref())
            }
            _ => {}
        }
    }
    Ok(())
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
        authorize(&web, crate::policies::moderation_subscription::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        check_feature_enabled(&state)?;
        let subscription = find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_subscription::show)?;
        let query = Parameters::query_strings(raw.as_deref())?;
        render_show(&state, &mut web, &subscription, query.get("page")).await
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
        check_feature_enabled(&state)?;
        authorize(&web, crate::policies::moderation_subscription::create)?;
        render_new(&state, &mut web, &Attributes::default(), &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn edit(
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
        let subscription = find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_subscription::update)?;
        render_edit(
            &state,
            &mut web,
            subscription.id,
            &subscription.attributes(),
            &[],
        )
        .await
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
        check_feature_enabled(&state)?;
        authorize(&web, crate::policies::moderation_subscription::create)?;
        let params = Parameters::from_request(request).await?;
        let mut attributes = Attributes::default();
        assign(&mut attributes, &params)?;
        Ok(
            match ModerationSubscription::create(state.writing(), &attributes).await {
                Ok(Ok(subscription)) => match log(&state, &web, "create", &subscription).await {
                    Ok(()) => {
                        let path = web.routes.admin_moderation_subscriptions_path();
                        finish_redirect(&mut web, &path)
                    }
                    Err(error) => finish_error(&mut web, error),
                },
                Ok(Err(errors)) => {
                    let rendered = render_new(&state, &mut web, &attributes, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        check_feature_enabled(&state)?;
        let subscription = find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_subscription::update)?;
        let params = Parameters::from_request(request).await?;
        let mut attributes = subscription.attributes();
        assign(&mut attributes, &params)?;
        Ok(
            match subscription.update(state.writing(), &attributes).await {
                Ok(Ok(updated)) => match log(&state, &web, "update", &updated).await {
                    Ok(()) => {
                        let path = web.routes.admin_moderation_subscription_path(updated.id);
                        finish_redirect(&mut web, &path)
                    }
                    Err(error) => finish_error(&mut web, error),
                },
                Ok(Err(errors)) => {
                    let rendered =
                        render_edit(&state, &mut web, subscription.id, &attributes, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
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
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        check_feature_enabled(&state)?;
        let subscription = find(&state, &id).await?;
        authorize(&web, crate::policies::moderation_subscription::destroy)?;

        // Upstream runs these steps in one transaction. The services here take the pool, so
        // a failure part way leaves the steps before it done.
        //
        // Processing the lists again without the subscription's advisories handles the
        // retractions.
        advisory::delete_for_subscription(state.writing(), subscription.id).await?;
        let mut redis = state.redis.clone();
        crate::app::services::process_moderation_lists_service::call(
            state.writing(),
            &mut redis,
            state.runtime.config.limited_federation_mode,
        )
        .await?;
        subscription.destroy(state.writing()).await?;
        log(&state, &web, "destroy", &subscription).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(i18n_t_with(
                &locale,
                "admin.moderation_subscriptions.destroyed_msg",
                &[],
            )),
        );
        let path = web.routes.admin_moderation_subscriptions_path();
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn logs(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        check_feature_enabled(&state)?;
        authorize(&web, crate::policies::moderation_subscription::index)?;
        let query = Parameters::query_strings(raw.as_deref())?;
        render_logs(&state, &mut web, query.get("page")).await
    }
    .await;
    finish_page(&mut web, result)
}

fn links(state: &AppState, web: &Web, locale: &str, current_path: &str) -> String {
    let material_symbol = |icon: &str| {
        crate::app::helpers::application_helper::material_symbol(&state.web.assets, icon)
    };
    links_view::render(&links_view::Links {
        locale,
        routes: &web.routes,
        current_path,
        material_symbol: &material_symbol,
    })
}

/// `paginate` of a page of `total_pages`, linking `path?page=n`.
fn pagination(state: &AppState, locale: &str, path: &str, page: i64, total_pages: i64) -> String {
    page::paginate(state, locale, page, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(path, &pairs)
    })
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let can_create = crate::policies::moderation_subscription::create(&current_user(web)?.actor());
    let subscriptions = ModerationSubscription::by_priority(state.reading(), false).await?;

    let items: Vec<String> = subscriptions
        .iter()
        .map(|subscription| item_view::render(&locale, &web.routes, subscription))
        .collect();
    let path = web.routes.admin_moderation_subscriptions_path();
    let new_path = can_create.then(|| web.routes.new_admin_moderation_subscription_path());
    let heading = index_view::heading(
        &locale,
        new_path.as_deref(),
        &links(state, web, &locale, &path),
    );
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

async fn render_show(
    state: &AppState,
    web: &mut Web,
    subscription: &ModerationSubscription,
    page_param: Option<&String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let actor = current_user(web)?.actor();
    let can_update = crate::policies::moderation_subscription::update(&actor);
    let can_destroy = crate::policies::moderation_subscription::destroy(&actor);

    let page_number = crate::vendor::kaminari::page_number(page_param);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE);
    let (advisories, total) =
        Advisory::page_for_subscription(state.reading(), subscription.id, PER_PAGE, offset).await?;
    let items = advisories
        .iter()
        .map(|advisory| advisory_view::render(&locale, &web.routes, advisory))
        .collect::<AppResult<Vec<_>>>()?;

    let path = web
        .routes
        .admin_moderation_subscription_path(subscription.id);
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let pagination = pagination(state, &locale, &path, page_number, total_pages);
    let body = show_view::render(&show_view::Show {
        locale: &locale,
        routes: &web.routes,
        subscription,
        can_update,
        advisories: &items,
        pagination: &pagination,
    })?;
    let title = show_view::page_title(&locale, subscription);
    let heading_actions =
        can_destroy.then(|| show_view::heading_actions(&locale, &web.routes, subscription.id));

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: heading_actions.as_deref(),
            body: &body,
            current_path: path,
        },
    )
    .await
}

fn fields_html(locale: &str, attributes: &Attributes, errors: &[Error]) -> AppResult<String> {
    form_view::render(&form_view::FormFields {
        locale,
        attributes,
        errors,
    })
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    attributes: &Attributes,
    errors: &[Error],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let url = web.routes.admin_moderation_subscriptions_path();
    let body = new_view::render(&new_view::New {
        locale: &locale,
        url: &url,
        authenticity_token: Some(&token),
        error_messages: &messages,
        fields: &fields_html(&locale, attributes, errors)?,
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
            current_path: web.routes.new_admin_moderation_subscription_path(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    attributes: &Attributes,
    errors: &[Error],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let url = web.routes.admin_moderation_subscription_path(id);
    let body = edit_view::render(&edit_view::Edit {
        locale: &locale,
        url: &url,
        authenticity_token: Some(&token),
        persisted_id: id,
        error_messages: &messages,
        fields: &fields_html(&locale, attributes, errors)?,
    });
    let title = edit_view::page_title(&locale, attributes.name.as_deref());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: web.routes.edit_admin_moderation_subscription_path(id),
        },
    )
    .await
}

async fn render_logs(
    state: &AppState,
    web: &mut Web,
    page_param: Option<&String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let page_number = crate::vendor::kaminari::page_number(page_param);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE);
    let (ids, total) =
        ActionLog::moderation_subscription_page(state.reading(), PER_PAGE, offset).await?;
    let items = crate::app::controllers::admin::action_logs_controller::render_items(
        state,
        &locale,
        &web.routes,
        &ids,
    )
    .await?;

    let path = web.routes.logs_admin_moderation_subscriptions_path();
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let pagination = pagination(state, &locale, &path, page_number, total_pages);
    let heading = logs_view::heading(&locale, &links(state, web, &locale, &path));
    let body = logs_view::render(&logs_view::Logs {
        locale: &locale,
        items: &items,
        pagination: &pagination,
    });

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: "",
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: path,
        },
    )
    .await
}
