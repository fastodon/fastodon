use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page};
use crate::app::controllers::application_controller::Web;
use crate::app::helpers::admin_helpers::action_logs_helper;
use crate::app::views::admin::action_logs::action_log::{self as item_view, ActionLog as LogItem};
use crate::app::views::admin::action_logs::index::{self as index_view, Index};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::ActionLog;
use crate::models::record_filters::admin_action_log::KEYS;
use crate::AppState;

pub const ACTION_LOGS_PATH: &str = "/admin/action_logs";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/action_logs", get(index))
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
        authorize(&web, crate::policies::audit_log::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

fn filter_params(query: &HashMap<String, String>) -> Vec<(String, String)> {
    KEYS.iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect()
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let routes = web.routes.clone();

    let params = filter_params(query);
    let ids = crate::models::record_filters::admin_action_log::execute(state.reading(), &params)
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
    let page_ids: Vec<i64> = ids
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .copied()
        .collect();

    let items = render_items(state, &locale, &routes, &page_ids).await?;
    let accounts = auditable_accounts(state.reading()).await?;

    let action_types =
        action_logs_helper::sorted_action_log_types(|key| t(&locale, key).to_owned());

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(ACTION_LOGS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        url: &format!("{}{ACTION_LOGS_PATH}", routes.base()),
        target_account_id: query
            .get("target_account_id")
            .filter(|value| !is_blank(value))
            .map(String::as_str),
        accounts: &accounts,
        account_id: query.get("account_id").map(String::as_str),
        action_types: &action_types,
        action_type: query.get("action_type").map(String::as_str),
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
            current_path: ACTION_LOGS_PATH.to_owned(),
        },
    )
    .await
}

pub async fn render_items(
    state: &AppState,
    locale: &str,
    routes: &crate::config::routes::Routes,
    ids: &[i64],
) -> AppResult<Vec<String>> {
    let logs = ActionLog::by_ids(state.reading(), ids).await?;

    let mut authors: HashMap<i64, (String, String)> = HashMap::new();
    for account_id in logs.iter().map(|log| log.account_id) {
        if authors.contains_key(&account_id) {
            continue;
        }
        let account = crate::models::account::find(state.reading(), account_id).await?;
        let avatar = account.avatar_original_url(&state.runtime.renderer.paperclip);
        authors.insert(account_id, (account.username.clone(), avatar));
    }

    let subscription_ids: Vec<i64> = logs
        .iter()
        .filter_map(|log| log.moderation_subscription_id)
        .collect();
    let subscriptions =
        crate::models::moderation_subscription::names(state.reading(), &subscription_ids).await?;

    let deleted_account = t(locale, "admin.action_logs.deleted_account");
    let unavailable_instance = t(locale, "admin.action_logs.unavailable_instance");

    let mut items = Vec::with_capacity(logs.len());
    for log in &logs {
        let helper_error = |error: action_logs_helper::Error| AppError::Internal(error.to_string());
        let target =
            action_logs_helper::log_target(log, routes, deleted_account, unavailable_instance)
                .map_err(helper_error)?;
        let (username, avatar_url) = authors
            .get(&log.account_id)
            .ok_or_else(|| AppError::Internal(format!("action log {} has no account", log.id)))?;
        let title = action_logs_helper::action_log_title(locale, log, username, target.as_ref())
            .map_err(helper_error)?;
        let changes = action_logs_helper::recorded_changes(locale, log)?;
        let subscription = log.moderation_subscription_id.map(|id| {
            action_logs_helper::action_log_subscription(
                locale,
                routes,
                subscriptions.get(&id).map(|name| (id, name.as_deref())),
            )
        });
        items.push(item_view::render(&LogItem {
            avatar_url,
            title: &title,
            changes: changes.as_deref(),
            subscription: subscription.as_deref(),
            created_at: &crate::vendor::ruby_datetime::naive_time_iso8601(log.created_at),
        }));
    }
    Ok(items)
}

async fn auditable_accounts(pool: &sqlx::PgPool) -> AppResult<Vec<(i64, String)>> {
    Ok(sqlx::query_as::<_, (i64, String)>(
        "SELECT accounts.id, accounts.username FROM accounts \
         WHERE accounts.id IN (SELECT DISTINCT account_id FROM admin_action_logs) \
         ORDER BY accounts.username ASC",
    )
    .fetch_all(pool)
    .await?)
}
