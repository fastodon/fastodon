use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::follow_recommendations::account::{
    self as item_view, Account as AccountItem,
};
use crate::app::views::admin::follow_recommendations::show::{self as show_view, Show};
use crate::app::views::admin::follow_recommendations::RELATIONSHIP_FILTER_KEYS;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::form::account_batch::{AccountBatch, Authorizer, Services};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const FOLLOW_RECOMMENDATIONS_PATH: &str = "/admin/follow_recommendations";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/follow_recommendations",
        get(show).patch(update).put(update),
    )
}

fn filter_query(query: &HashMap<String, String>) -> Vec<(&str, Option<String>)> {
    crate::models::record_filters::follow_recommendation::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .filter(|value| !is_blank(value))
                .map(|value| (*key, Some(value.clone())))
        })
        .collect()
}

pub async fn show(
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
        authorize(&web, crate::policies::follow_recommendation::show)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_show(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::follow_recommendation::show)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;

        let action = if params.get("suppress").is_some() {
            Some("suppress_follow_recommendation".to_owned())
        } else if params.get("unsuppress").is_some() {
            Some("unsuppress_follow_recommendation".to_owned())
        } else {
            None
        };

        if params.require("form_account_batch").is_ok() {
            let ids: Vec<i64> = match params.dig(&["form_account_batch", "account_ids"]) {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(crate::vendor::action_controller::to_param_string)
                    .filter(|value| !value.is_empty())
                    .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                    .collect(),
                _ => Vec::new(),
            };

            let batch = AccountBatch {
                action,
                current_account_id: Some(account_id),
                account_ids: ids,
                select_all_matching: None,
                query_ids: Vec::new(),
            };

            let actor_can = |allowed: fn(&crate::policies::Actor<'_>) -> bool| -> AppResult<()> {
                let current = current_user(&web)?;
                if allowed(&current.actor()) {
                    Ok(())
                } else {
                    Err(AppError::NotPermitted)
                }
            };
            let suppress = || actor_can(crate::policies::follow_recommendation::suppress);
            let unsuppress = || actor_can(crate::policies::follow_recommendation::unsuppress);
            let deny_account = |_: &crate::models::account::AccountRow| Err(AppError::NotPermitted);
            let deny_report = |_: i64| Err(AppError::NotPermitted);

            let mut redis = state.redis.clone();
            let mut services = Services {
                pool: state.writing(),
                redis: &mut redis,
                config: &state.runtime.config,
                renderer: &state.runtime.renderer,
            };
            let outcome = crate::models::form::account_batch::save(
                &mut services,
                &batch,
                &Authorizer {
                    suppress_follow_recommendation: &suppress,
                    unsuppress_follow_recommendation: &unsuppress,
                    approve_user: &deny_account,
                    reject_user: &deny_account,
                    suspend_account: &deny_account,
                    update_report: &deny_report,
                },
            )
            .await;
            outcome?;
        }

        let pairs = filter_query(&query);
        let path = crate::config::routes::with_query(FOLLOW_RECOMMENDATIONS_PATH, &pairs);
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_suppress = crate::policies::follow_recommendation::suppress(&actor);
    let can_unsuppress = crate::policies::follow_recommendation::unsuppress(&actor);

    let available = crate::models::trends::available_locales();
    let available_refs: Vec<&str> = available.iter().map(String::as_str).collect();
    let language = query
        .get("language")
        .and_then(|value| {
            crate::models::record_filters::follow_recommendation::usable_language(
                value,
                &available_refs,
            )
        })
        .unwrap_or_else(|| {
            crate::app::controllers::concerns::localized::current_locale(&state.env)
        });

    let status = query.get("status").map(String::as_str);
    let ids = crate::models::record_filters::follow_recommendation::execute(
        state.reading(),
        status,
        Some(&language),
    )
    .await
    .map_err(AppError::Db)?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        Some(current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?;
    let mut items = Vec::new();
    let page_ids: Vec<i64> = ids
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .copied()
        .collect();
    for account in crate::models::account::find_many(state.reading(), &page_ids).await? {
        let stats: Option<(i64, i64, Option<chrono::NaiveDateTime>)> = sqlx::query_as(
            "SELECT COALESCE(account_stats.statuses_count, 0), \
             COALESCE(account_stats.followers_count, 0), account_stats.last_status_at \
             FROM account_stats WHERE account_id = $1",
        )
        .bind(account.id)
        .fetch_optional(state.reading())
        .await?;
        let (statuses_count, followers_count, last_status_at) = stats.unwrap_or((0, 0, None));

        let emojis =
            crate::app::helpers::accounts_helper::account_custom_emojis(state, &account).await?;
        let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
            &account,
            &emojis,
            autoplay.preferred,
        );
        let activitypub_url = routes.account_url(&account.username);
        let web_url = routes.web_url(&format!("@{}", account.pretty_acct()));
        let avatar_original = account.avatar_original_url(&state.runtime.renderer.paperclip);
        let avatar_static = account.avatar_static_url(&state.runtime.renderer.paperclip);
        let link = crate::app::helpers::home_helper::account_link_to(
            Some(&crate::app::helpers::home_helper::MinimalAccount {
                acct: &account.pretty_acct(),
                display_name_html: &display_name,
                avatar_original_url: &avatar_original,
                avatar_static_url: &avatar_static,
                suspended: account.suspended_at.is_some(),
                activitypub_url: &activitypub_url,
                web_url: &web_url,
            }),
            "",
            None,
            autoplay.setting,
            "",
            "",
            "",
        );
        let last = last_status_at.map(|value| {
            (
                crate::vendor::ruby_date::iso8601_date(&value.date()),
                crate::vendor::ruby_datetime::localized_date(value.date(), &locale),
            )
        });

        items.push(item_view::render(&AccountItem {
            locale: &locale,
            id: account.id,
            account_link: &link,
            statuses_count,
            followers_count,
            statuses_display: &crate::app::helpers::application_helper::friendly_number_to_human(
                statuses_count,
                &locale,
            )
            .unwrap_or_else(|| statuses_count.to_string()),
            followers_display: &crate::app::helpers::application_helper::friendly_number_to_human(
                followers_count,
                &locale,
            )
            .unwrap_or_else(|| followers_count.to_string()),
            last_status_at: last
                .as_ref()
                .map(|(iso, formatted)| (iso.as_str(), formatted.as_str())),
        }));
    }

    let carried: Vec<(String, String)> = RELATIONSHIP_FILTER_KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .filter(|value| !is_blank(value))
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();

    let languages: Vec<(String, String)> = available
        .iter()
        .map(|key| {
            (
                crate::app::helpers::languages_helper::standard_locale_name(
                    Some(key),
                    crate::app::lib::admin::metrics::Labels::for_locale(&locale).generic_none,
                ),
                key.clone(),
            )
        })
        .collect();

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
    let status_link = |label: &str, value: Option<&str>| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params = [(
            "status".to_owned(),
            value.map(|value| {
                crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(value.to_owned())
            }),
        )]
        .into_iter()
        .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            label,
            FOLLOW_RECOMMENDATIONS_PATH,
            &current_params,
            &more,
            None,
        )
    };
    let status_links = vec![
        status_link(t(&locale, "admin.accounts.moderation.active"), None),
        status_link(
            t(&locale, "admin.follow_recommendations.suppressed"),
            Some("suppressed"),
        ),
    ];

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs = filter_query(query);
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(FOLLOW_RECOMMENDATIONS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let body = show_view::render(&Show {
        locale: &locale,
        path: FOLLOW_RECOMMENDATIONS_PATH,
        authenticity_token: Some(&token),
        carried: &carried,
        languages: &languages,
        language: &language,
        status_links: &status_links,
        suppressed: status == Some("suppressed"),
        can_suppress,
        can_unsuppress,
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = show_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: FOLLOW_RECOMMENDATIONS_PATH.to_owned(),
        },
    )
    .await
}
