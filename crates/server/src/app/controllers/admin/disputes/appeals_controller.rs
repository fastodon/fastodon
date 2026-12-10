use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::disputes::appeals::appeal::{
    self as item_view, Appeal as AppealItem, Status,
};
use crate::app::views::admin::disputes::appeals::index::{self as index_view, Index};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::appeal::Appeal;
use crate::AppState;

pub const APPEALS_PATH: &str = "/admin/disputes/appeals";

pub const PER_PAGE: i64 = 40;

pub fn approve_path(id: i64) -> String {
    format!("/admin/disputes/appeals/{id}/approve")
}

pub fn reject_path(id: i64) -> String {
    format!("/admin/disputes/appeals/{id}/reject")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/disputes/appeals", get(index))
        .route("/admin/disputes/appeals/{id}/approve", post(approve))
        .route("/admin/disputes/appeals/{id}/reject", post(reject))
}

fn status_of(appeal: &Appeal) -> Status {
    if appeal.approved_at.is_some() {
        Status::Approved
    } else if appeal.rejected_at.is_some() {
        Status::Rejected
    } else {
        Status::Pending
    }
}

fn record_of(appeal: &Appeal) -> crate::policies::Record<'static> {
    crate::policies::Record {
        pending: appeal.approved_at.is_none() && appeal.rejected_at.is_none(),
        ..crate::policies::Record::default()
    }
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let allowed = web
            .current
            .as_ref()
            .is_some_and(|current| crate::policies::appeal::index(&current.actor()));
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn approve(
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let mut appeal = match Appeal::find(state.writing(), id).await? {
            Some(appeal) => appeal,
            None => return Err(AppError::NotFound),
        };
        let current = current_user(&web)?.clone();
        if !crate::policies::appeal::approve(&current.actor(), &record_of(&appeal)) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        log_action(
            state.writing(),
            current.user.account_id,
            "approve",
            log_target(&appeal),
        )
        .await?;

        let strike = match crate::models::account_warning::AccountWarning::find(
            state.writing(),
            appeal.account_warning_id,
        )
        .await?
        {
            Some(strike) => strike,
            None => return Err(AppError::NotFound),
        };

        let runtime = state.runtime.clone();
        let now = chrono::Utc::now();
        let date = crate::app::services::activitypub_context::http_date(now);
        let loader = runtime.loader(&date);
        let mut redis = state.redis.clone();
        let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
        let verifier =
            crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
                pool: state.writing(),
                uris: &runtime.renderer.ctx.uris,
                tag_manager: &runtime.renderer.tag_manager,
                ostatus: &runtime.renderer.ctx.ostatus,
                loader: &loader,
                now,
            };
        let store = match runtime.storage_backend() {
            Ok(store) => store,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        let storage = crate::models::concerns::attachmentable::Storage {
            options: &runtime.renderer.paperclip,
            store: &store,
        };

        let outcome = crate::app::services::approve_appeal_service::call(
            &verifier,
            &mut context,
            &storage,
            &mut appeal,
            &strike,
            current.user.account_id,
            None,
        )
        .await;
        outcome?;
        let path = web
            .routes
            .admin_disputes_strike_path(appeal.account_warning_id);
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn reject(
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let mut appeal = match Appeal::find(state.writing(), id).await? {
            Some(appeal) => appeal,
            None => return Err(AppError::NotFound),
        };
        let current = current_user(&web)?.clone();
        if !crate::policies::appeal::reject(&current.actor(), &record_of(&appeal)) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        log_action(
            state.writing(),
            current.user.account_id,
            "reject",
            log_target(&appeal),
        )
        .await?;

        appeal
            .reject(state.writing(), current.user.account_id)
            .await?;

        let user_id: Option<i64> =
            crate::models::user::id_for_account(state.reading(), appeal.account_id).await?;

        if let Some(user_id) = user_id {
            let locale = web.locale();
            let mut redis = state.redis.clone();
            crate::app::workers::user_mail_delivery::enqueue(
                &mut redis,
                user_id,
                crate::app::workers::user_mail_delivery::Action::AppealRejected {
                    appeal_id: appeal.id,
                },
                &locale,
                None,
            )
            .await?;
        }
        let path = web
            .routes
            .admin_disputes_strike_path(appeal.account_warning_id);
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

fn log_target(appeal: &Appeal) -> LogTarget {
    LogTarget {
        target_type: Some("Appeal".to_owned()),
        target_id: Some(appeal.id),
        human_identifier: None,
        route_param: Some(appeal.to_log_route_param().to_string()),
        permalink: None,
    }
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let routes = web.routes.clone();

    let mut params: Vec<(String, String)> = crate::models::record_filters::admin_appeal::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();
    if !params.iter().any(|(key, _)| key == "status") {
        params.push(("status".to_owned(), "pending".to_owned()));
    }

    let ids = crate::models::record_filters::admin_appeal::execute(state.reading(), &params)
        .await
        .map_err(|error| match error {
            crate::models::record_filters::FilterExecutionError::Database(error) => {
                AppError::Db(error)
            }
            other => AppError::InvalidParameter(other.to_string()),
        })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let translations =
        crate::app::helpers::admin_helpers::settings_helper::Translations::load_detached(
            &state.web.rails_root,
            &locale,
        )
        .await?;

    let mut items = Vec::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let Some(appeal) = Appeal::find(state.reading(), *id).await? else {
            continue;
        };
        let Some(strike) = crate::models::account_warning::AccountWarning::find(
            state.reading(),
            appeal.account_warning_id,
        )
        .await?
        else {
            continue;
        };
        let author = crate::models::account::find(state.reading(), appeal.account_id).await?;
        let label = crate::app::helpers::admin_helpers::disputes_helper::strike_action_label(
            state.reading(),
            &appeal,
            &translations,
        )
        .await?;

        items.push(item_view::render(&AppealItem {
            locale: &locale,
            strike_path: &routes.admin_disputes_strike_path(strike.id),
            avatar_url: &author.avatar_original_url(&state.runtime.renderer.paperclip),
            action_label: &label,
            created_at_iso: &crate::vendor::ruby_datetime::time_iso8601(
                strike.created_at.and_utc().timestamp(),
            )
            .unwrap_or_default(),
            created_at: &crate::vendor::ruby_datetime::localized_datetime(
                strike.created_at,
                &locale,
            ),
            has_report: strike.report_id.is_some(),
            status: status_of(&appeal),
        }));
    }

    let pending = Appeal::pending(state.reading()).await?.len() as i64;
    let pending_display =
        crate::vendor::number_helper::number_with_delimiter_for_locale(pending, &locale)
            .unwrap_or_else(|| pending.to_string());

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = query
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                Some(
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.clone(),
                    ),
                ),
            )
        })
        .collect();
    let status_link = |label: &str, value: &str| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params = [(
            "status".to_owned(),
            Some(
                crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                    value.to_owned(),
                ),
            ),
        )]
        .into_iter()
        .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            label,
            APPEALS_PATH,
            &current_params,
            &more,
            None,
        )
    };
    let filter_links = vec![
        status_link(
            &index_view::pending_label(&locale, &pending_display),
            "pending",
        ),
        status_link(t(&locale, "admin.trends.approved"), "approved"),
        status_link(t(&locale, "admin.trends.rejected"), "rejected"),
    ];

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(APPEALS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        filter_links: &filter_links,
        items: &items,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: APPEALS_PATH.to_owned(),
        },
    )
    .await
}
