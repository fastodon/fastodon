use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::account_moderation_notes_controller as account_page;
use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::views::admin::accounts::index as index_view;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::form::account_batch::{AccountBatch, Authorizer, Services};
use crate::models::user::PersistedUser;
use crate::models::user_role::UserRoleRow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

#[derive(Clone, Copy)]
pub enum Action {
    Enable,
    Approve,
    Reject,
    Destroy,
    Redownload,
    RemoveAvatar,
    RemoveHeader,
    UnblockEmail,
    Memorialize,
    Unsensitive,
    Unsilence,
    Unsuspend,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/accounts", get(index))
        .route("/admin/accounts/batch", post(batch))
        .route("/admin/accounts/{id}", get(show).delete(destroy))
        .route("/admin/accounts/{id}/enable", post(enable))
        .route("/admin/accounts/{id}/approve", post(approve))
        .route("/admin/accounts/{id}/reject", post(reject))
        .route("/admin/accounts/{id}/redownload", post(redownload))
        .route("/admin/accounts/{id}/remove_avatar", post(remove_avatar))
        .route("/admin/accounts/{id}/remove_header", post(remove_header))
        .route("/admin/accounts/{id}/unblock_email", post(unblock_email))
        .route("/admin/accounts/{id}/memorialize", post(memorialize))
        .route("/admin/accounts/{id}/unsensitive", post(unsensitive))
        .route("/admin/accounts/{id}/unsilence", post(unsilence))
        .route("/admin/accounts/{id}/unsuspend", post(unsuspend))
}

const PER_PAGE: i64 = 40;

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let account = crate::models::account::find(state.reading(), id).await?;
        authorize(&web, crate::policies::account::show)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        account_page::render_show(
            &state,
            &mut web,
            &account,
            &account_page::NoteForm {
                errors: &[],
                content: None,
                autofocus: false,
            },
            false,
            query.get("autoplay").map(String::as_str),
        )
        .await
    }
    .await;
    finish_page(&mut web, result)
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
        let current = current_user(&web)?.clone();
        if !crate::policies::account::index(&current.actor()) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        Ok(match render_index(&state, &mut web, &query).await {
            Ok(rendered) => {
                crate::app::controllers::admin::base_controller::finish_html(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let mut filter_params: Vec<(String, String)> = crate::models::record_filters::account::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();
    if !filter_params.iter().any(|(key, _)| key == "order") {
        filter_params.push(("order".to_owned(), "recent".to_owned()));
    }
    let ids = crate::models::record_filters::account::execute(state.reading(), &filter_params)
        .await
        .map_err(|error| match error {
            crate::models::record_filters::FilterExecutionError::Database(error) => {
                AppError::Db(error)
            }
            other => AppError::InvalidParameter(other.to_string()),
        })?;
    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_count = ids.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total_count, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;
    let page_ids: Vec<i64> = ids
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .copied()
        .collect();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let now = chrono::Utc::now().naive_utc();
    let ip_query = query.get("ip").map(String::as_str).unwrap_or("");
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?;
    let mut rows = Vec::with_capacity(page_ids.len());
    for id in page_ids {
        rows.push(
            crate::app::controllers::admin::account_row::load(
                state, &locale, &routes, id, ip_query, now, autoplay,
            )
            .await?,
        );
    }
    let any_pending = rows.iter().any(|row| row.user_pending);
    let items: Vec<String> = rows.iter().map(|row| row.render(&locale, true)).collect();
    let moderation_options =
        crate::app::helpers::admin_helpers::accounts_helper::admin_accounts_moderation_options(
            state.reading(),
            &locale,
            |key| t(&locale, key).to_owned(),
        )
        .await?;
    let roles: Vec<(i64, String)> = UserRoleRow::assignable(state.reading())
        .await?
        .into_iter()
        .map(|role| (role.id, role.name))
        .collect();
    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = query
            .iter()
            .filter(|(key, _)| key.as_str() != "page")
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        pairs.sort_by(|left, right| left.0.cmp(right.0));
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query("/admin/accounts", &pairs)
    });
    let token = web.csrf_token();
    let body = index_view::render(&index_view::Index {
        locale: &locale,
        search_url: &format!("{}/admin/accounts", routes.base().trim_end_matches('/')),
        reset_path: "/admin/accounts",
        batch_path: "/admin/accounts/batch",
        authenticity_token: Some(&token),
        params: query,
        moderation_options: &moderation_options,
        roles: &roles,
        items: &items,
        any_pending,
        total_count,
        nothing_here: &nothing_here,
        pagination: &pagination,
        assets: &state.web.assets,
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
            current_path: "/admin/accounts".to_owned(),
        },
    )
    .await
}

fn batch_redirect(params: &Parameters) -> String {
    let mut pairs = Vec::new();
    if let Some(page) = params.string("page") {
        pairs.push(("page", Some(page)));
    }
    for key in crate::models::record_filters::account::KEYS {
        if let Some(value) = params.string(key) {
            pairs.push((key, Some(value)));
        }
    }
    crate::config::routes::with_query("/admin/accounts", &pairs)
}

pub async fn batch(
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
        let current = current_user(&web)?.clone();
        let params = Parameters::from_request(request).await?;
        if !crate::policies::account::index(&current.actor()) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        let redirect = batch_redirect(&params);
        if !matches!(params.get("form_account_batch"), Some(Value::Object(_))) {
            let locale = web.locale();
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.accounts.no_account_selected").to_owned()),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }
        let account_ids = match params.dig(&["form_account_batch", "account_ids"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .filter(|value| !value.is_empty())
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let select_all_matching = params.string("select_all_matching");
        let mut query_params: Vec<(String, String)> = crate::models::record_filters::account::KEYS
            .iter()
            .filter_map(|key| params.string(key).map(|value| ((*key).to_owned(), value)))
            .collect();
        if !query_params.iter().any(|(key, _)| key == "order") {
            query_params.push(("order".to_owned(), "recent".to_owned()));
        }
        let query_ids = if select_all_matching.as_deref() == Some("1") {
            match crate::models::record_filters::account::execute(state.reading(), &query_params)
                .await
            {
                Ok(ids) => ids,
                Err(crate::models::record_filters::FilterExecutionError::Database(error)) => {
                    return Err(AppError::Db(error));
                }
                Err(error) => {
                    return Err(AppError::InvalidParameter(error.to_string()));
                }
            }
        } else {
            Vec::new()
        };
        let target_ids = if select_all_matching.as_deref() == Some("1") {
            &query_ids
        } else {
            &account_ids
        };
        if target_ids.is_empty() {
            let locale = web.locale();
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.accounts.no_account_selected").to_owned()),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }
        let action = if params.get("suspend").is_some() {
            Some("suspend".to_owned())
        } else if params.get("approve").is_some() {
            Some("approve".to_owned())
        } else if params.get("reject").is_some() {
            Some("reject".to_owned())
        } else {
            None
        };
        let actor = current.actor();
        let mut approve_allowed = HashMap::new();
        let mut reject_allowed = HashMap::new();
        let mut suspend_allowed = HashMap::new();
        for account in crate::models::account::find_many(state.reading(), target_ids).await? {
            let approved: Option<bool> =
                sqlx::query_scalar("SELECT approved FROM users WHERE account_id = $1")
                    .bind(account.id)
                    .fetch_optional(state.reading())
                    .await?;
            let role = UserRoleRow::for_account(state.reading(), account.id)
                .await?
                .map(|role| role.as_role());
            let user_record = crate::policies::Record {
                approved: approved.unwrap_or(true),
                ..Default::default()
            };
            let account_record = crate::policies::Record {
                role: role.as_ref(),
                instance_actor: account.is_instance_actor(),
                ..Default::default()
            };
            approve_allowed.insert(
                account.id,
                crate::policies::user::approve(&actor, &user_record),
            );
            reject_allowed.insert(
                account.id,
                crate::policies::user::reject(&actor, &user_record),
            );
            suspend_allowed.insert(
                account.id,
                crate::policies::account::suspend(&actor, &account_record),
            );
        }
        let allowed = |value: bool| {
            if value {
                Ok(())
            } else {
                Err(AppError::NotPermitted)
            }
        };
        let suppress = || allowed(crate::policies::follow_recommendation::suppress(&actor));
        let unsuppress = || allowed(crate::policies::follow_recommendation::unsuppress(&actor));
        let approve = |account: &crate::models::account::AccountRow| {
            allowed(approve_allowed.get(&account.id).copied().unwrap_or(false))
        };
        let reject = |account: &crate::models::account::AccountRow| {
            allowed(reject_allowed.get(&account.id).copied().unwrap_or(false))
        };
        let suspend = |account: &crate::models::account::AccountRow| {
            allowed(suspend_allowed.get(&account.id).copied().unwrap_or(false))
        };
        let update_report = |_: i64| allowed(crate::policies::report::update(&actor));
        let form = AccountBatch {
            action,
            current_account_id: Some(current.user.account_id),
            account_ids,
            select_all_matching,
            query_ids,
        };
        let mut redis = state.redis.clone();
        let mut services = Services {
            pool: state.writing(),
            redis: &mut redis,
            config: &state.runtime.config,
            renderer: &state.runtime.renderer,
        };
        crate::models::form::account_batch::save(
            &mut services,
            &form,
            &Authorizer {
                suppress_follow_recommendation: &suppress,
                unsuppress_follow_recommendation: &unsuppress,
                approve_user: &approve,
                reject_user: &reject,
                suspend_account: &suspend,
                update_report: &update_report,
            },
        )
        .await?;
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    finish_response(&mut web, result)
}

async fn target_user(pool: &sqlx::PgPool, account_id: i64) -> AppResult<Option<PersistedUser>> {
    let id: Option<i64> = crate::models::user::id_for_account(pool, account_id).await?;
    match id {
        Some(id) => Ok(Some(PersistedUser::find(pool, id).await?)),
        None => Ok(None),
    }
}

async fn log_user(
    state: &AppState,
    acting_account_id: i64,
    action: &str,
    account: &crate::models::account::AccountRow,
    user_id: i64,
) -> AppResult<()> {
    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        acting_account_id,
        action,
        LogTarget {
            target_type: Some("User".to_owned()),
            target_id: Some(user_id),
            human_identifier: Some(account.username.clone()),
            route_param: Some(account.id.to_string()),
            permalink: None,
        },
    )
    .await?;
    Ok(())
}

async fn log_account(
    state: &AppState,
    acting_account_id: i64,
    action: &str,
    account: &crate::models::account::AccountRow,
) -> AppResult<()> {
    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        acting_account_id,
        action,
        LogTarget {
            target_type: Some("Account".to_owned()),
            target_id: Some(account.id),
            human_identifier: Some(account.acct()),
            route_param: None,
            permalink: None,
        },
    )
    .await?;
    Ok(())
}

async fn log_missing_target(
    state: &AppState,
    acting_account_id: i64,
    action: &str,
) -> AppResult<()> {
    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        acting_account_id,
        action,
        LogTarget::default(),
    )
    .await?;
    Ok(())
}

async fn reject_account(
    state: &AppState,
    account: &mut crate::models::account::AccountRow,
) -> AppResult<()> {
    let runtime = state.runtime.clone();
    let mut redis = state.redis.clone();
    let store = runtime.storage_backend()?;
    let storage = crate::models::concerns::attachmentable::Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };
    let mut context = crate::app::services::delete_account_service::Context {
        pool: state.writing(),
        redis: &mut redis,
        ap_ctx: &runtime.renderer.ctx,
        now: chrono::Utc::now(),
    };
    crate::app::services::delete_account_service::call(
        &mut context,
        &storage,
        account,
        &crate::app::services::delete_account_service::Options::default(),
    )
    .await
}

async fn resolve_account(
    state: &AppState,
    account: crate::models::account::AccountRow,
) -> AppResult<()> {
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
    let _ = crate::app::services::resolve_account_service::call(
        &mut context,
        &storage,
        account,
        &crate::app::services::resolve_account_service::Options::default(),
    )
    .await?;
    Ok(())
}

async fn clear_media(
    state: &AppState,
    account: &mut crate::models::account::AccountRow,
    avatar: bool,
) -> AppResult<()> {
    let runtime = state.runtime.clone();
    let store = runtime.storage_backend()?;
    let attachment = if avatar {
        account.avatar_attachment()
    } else {
        account.header_attachment()
    };
    let _ =
        crate::support::paperclip::write::destroy(&attachment, &runtime.renderer.paperclip, &store)
            .await;
    if avatar {
        account.clear_avatar();
    } else {
        account.clear_header();
    }
    crate::models::account::update_full(state.writing(), account).await?;
    account
        .enqueue_accounts_index(&mut state.redis.clone())
        .await
        .map(|_| ())
}

pub async fn apply_action(
    state: &AppState,
    account: &mut crate::models::account::AccountRow,
    user: &mut Option<PersistedUser>,
    action: Action,
) -> AppResult<i64> {
    match action {
        Action::Enable => {
            let target = user.as_mut().expect("local account has a user");
            target
                .enable(state.writing(), &mut state.redis.clone(), chrono::Utc::now())
                .await
                .map(|_| target.id)
        }
        Action::Approve => {
            let target = user.as_mut().expect("local account has a user");
            let mut redis = state.redis.clone();
            target
                .approve(state.writing(), &mut redis, chrono::Utc::now())
                .await
                .map(|_| target.id)
        }
        Action::Reject => {
            let user_id = user.as_ref().expect("local account has a user").id;
            reject_account(state, account).await.map(|_| user_id)
        }
        Action::Destroy => {
            let mut redis = state.redis.clone();
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::admin_account_deletion(),
                vec![Value::from(account.id)],
            )
            .await
            .map(|_| 0)
            .map_err(AppError::from)
        }
        Action::Redownload => match sqlx::query(
            "UPDATE accounts SET last_webfingered_at = NULL, updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(account.id)
        .execute(state.writing())
        .await
        {
            Ok(_) => resolve_account(state, account.clone()).await.map(|_| 0),
            Err(error) => Err(error.into()),
        },
        Action::RemoveAvatar => clear_media(state, account, true)
            .await
            .map(|_| user.as_ref().map(|user| user.id).unwrap_or_default()),
        Action::RemoveHeader => clear_media(state, account, false)
            .await
            .map(|_| user.as_ref().map(|user| user.id).unwrap_or_default()),
        Action::UnblockEmail => {
            crate::models::canonical_email_block::delete_for_reference_account(
                state.writing(),
                account.id,
            )
            .await
            .map(|_| 0)
        }
        Action::Memorialize => {
            let mut redis = state.redis.clone();
            account
                .memorialize(state.writing(), &mut redis)
                .await
                .map(|_| 0)
        }
        Action::Unsensitive => {
            let mut redis = state.redis.clone();
            account
                .unsensitize(state.writing(), &mut redis)
                .await
                .map(|_| 0)
        }
        Action::Unsilence => {
            let mut redis = state.redis.clone();
            account
                .unsilence(state.writing(), &mut redis)
                .await
                .map(|_| 0)
        }
        Action::Unsuspend => {
            let mut redis = state.redis.clone();
            match account.unsuspend(state.writing(), &mut redis).await {
                Ok(()) => crate::app::workers::perform_async(
                    &mut redis,
                    crate::app::workers::admin_unsuspension(),
                    vec![Value::from(account.id)],
                )
                .await
                .map(|_| 0)
                .map_err(AppError::from),
                Err(error) => Err(error),
            }
        }
    }
}

async fn perform(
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
        let mut account = crate::models::account::find(state.reading(), id).await?;
        let mut user = target_user(state.reading(), account.id).await?;
        let requires_local = matches!(
            action,
            Action::Enable | Action::Approve | Action::Reject | Action::Memorialize
        );
        if requires_local && (!account.is_local() || user.is_none()) {
            return Ok(finish_redirect(
                &mut web,
                &crate::config::Routes::admin_account_path(id),
            ));
        }
        if matches!(action, Action::Redownload) && account.is_local() {
            return Ok(finish_redirect(
                &mut web,
                &crate::config::Routes::admin_account_path(id),
            ));
        }
        let role_row = UserRoleRow::for_account(state.reading(), account.id).await?;
        let role = role_row.as_ref().map(UserRoleRow::as_role);
        let deletion_request =
            crate::models::account_deletion_request::AccountDeletionRequest::find_by_account(
                state.reading(),
                account.id,
            )
            .await?;
        let account_record = crate::policies::Record {
            role: role.as_ref(),
            instance_actor: account.is_instance_actor(),
            suspended_temporarily: account.suspended_at.is_some() && deletion_request.is_some(),
            suspension_origin_local: account.suspension_origin == Some(0),
            ..Default::default()
        };
        let user_record = crate::policies::Record {
            role: role.as_ref(),
            confirmed: user.as_ref().is_some_and(PersistedUser::is_confirmed),
            approved: user.as_ref().is_some_and(|user| user.approved),
            ..Default::default()
        };
        let current = current_user(&web)?.clone();
        let actor = current.actor();
        let allowed = match action {
            Action::Enable => crate::policies::user::enable(&actor),
            Action::Approve => crate::policies::user::approve(&actor, &user_record),
            Action::Reject => crate::policies::user::reject(&actor, &user_record),
            Action::Destroy => crate::policies::account::destroy(&actor, &account_record),
            Action::Redownload => crate::policies::account::redownload(&actor),
            Action::RemoveAvatar => {
                crate::policies::account::remove_avatar(&actor, &account_record)
            }
            Action::RemoveHeader => {
                crate::policies::account::remove_header(&actor, &account_record)
            }
            Action::UnblockEmail => crate::policies::account::unblock_email(&actor),
            Action::Memorialize => crate::policies::account::memorialize(&actor, &account_record),
            Action::Unsensitive => crate::policies::account::unsensitive(&actor),
            Action::Unsilence => crate::policies::account::unsilence(&actor),
            Action::Unsuspend => crate::policies::account::unsuspend(&actor, &account_record),
        };
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        let outcome = apply_action(&state, &mut account, &mut user, action).await;
        let target_id = outcome?;
        let log = match action {
            Action::Enable => {
                log_user(
                    &state,
                    current.user.account_id,
                    "enable",
                    &account,
                    target_id,
                )
                .await
            }
            Action::Approve => {
                log_user(
                    &state,
                    current.user.account_id,
                    "approve",
                    &account,
                    target_id,
                )
                .await
            }
            Action::Reject => {
                log_user(
                    &state,
                    current.user.account_id,
                    "reject",
                    &account,
                    target_id,
                )
                .await
            }
            Action::RemoveAvatar => match user.as_ref() {
                Some(user) => {
                    log_user(
                        &state,
                        current.user.account_id,
                        "remove_avatar",
                        &account,
                        user.id,
                    )
                    .await
                }
                None => log_missing_target(&state, current.user.account_id, "remove_avatar").await,
            },
            Action::RemoveHeader => match user.as_ref() {
                Some(user) => {
                    log_user(
                        &state,
                        current.user.account_id,
                        "remove_header",
                        &account,
                        user.id,
                    )
                    .await
                }
                None => log_missing_target(&state, current.user.account_id, "remove_header").await,
            },
            Action::UnblockEmail => {
                log_account(&state, current.user.account_id, "unblock_email", &account).await
            }
            Action::Memorialize => {
                log_account(&state, current.user.account_id, "memorialize", &account).await
            }
            Action::Unsensitive => {
                log_account(&state, current.user.account_id, "unsensitive", &account).await
            }
            Action::Unsilence => {
                log_account(&state, current.user.account_id, "unsilence", &account).await
            }
            Action::Unsuspend => {
                log_account(&state, current.user.account_id, "unsuspend", &account).await
            }
            Action::Destroy => {
                log_account(&state, current.user.account_id, "destroy", &account).await
            }
            Action::Redownload => Ok(()),
        };
        log?;
        let message_key = match action {
            Action::Enable => Some("admin.accounts.enabled_msg"),
            Action::Approve => Some("admin.accounts.approved_msg"),
            Action::Reject => Some("admin.accounts.rejected_msg"),
            Action::Destroy => Some("admin.accounts.destroyed_msg"),
            Action::Redownload => Some("admin.accounts.redownloaded_msg"),
            Action::RemoveAvatar => Some("admin.accounts.removed_avatar_msg"),
            Action::RemoveHeader => Some("admin.accounts.removed_header_msg"),
            Action::UnblockEmail => Some("admin.accounts.unblocked_email_msg"),
            Action::Memorialize => Some("admin.accounts.memorialized_msg"),
            Action::Unsensitive => None,
            Action::Unsilence => Some("admin.accounts.unsilenced_msg"),
            Action::Unsuspend => Some("admin.accounts.unsuspended_msg"),
        };
        if let Some(key) = message_key {
            let locale = web.locale();
            let username = account.acct();
            web.flash.set(
                "notice",
                Value::String(crate::app::views::views_i18n::t_with(
                    &locale,
                    key,
                    &[("username", &username)],
                )),
            );
        }
        let path = if matches!(action, Action::Approve | Action::Reject) {
            "/admin/accounts?status=pending".to_owned()
        } else {
            crate::config::Routes::admin_account_path(id)
        };
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

macro_rules! action_handler {
    ($name:ident, $action:expr) => {
        pub async fn $name(
            State(state): State<AppState>,
            peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
            headers: HeaderMap,
            Path(id): Path<String>,
        ) -> Response {
            perform(state, peer, headers, id, $action).await
        }
    };
}

action_handler!(enable, Action::Enable);
action_handler!(approve, Action::Approve);
action_handler!(reject, Action::Reject);
action_handler!(destroy, Action::Destroy);
action_handler!(redownload, Action::Redownload);
action_handler!(remove_avatar, Action::RemoveAvatar);
action_handler!(remove_header, Action::RemoveHeader);
action_handler!(unblock_email, Action::UnblockEmail);
action_handler!(memorialize, Action::Memorialize);
action_handler!(unsensitive, Action::Unsensitive);
action_handler!(unsilence, Action::Unsilence);
action_handler!(unsuspend, Action::Unsuspend);
