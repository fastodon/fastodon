use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_page, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::relationships::show as show_view;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::form::account_batch::{AccountBatch, Authorizer, Services};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PATH: &str = "/relationships";
pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new().route(PATH, get(show).put(update).patch(update))
}

fn filter_query(query: &HashMap<String, String>) -> Vec<(&str, Option<String>)> {
    let mut pairs = Vec::new();
    if let Some(page) = query.get("page").filter(|value| !is_blank(value)) {
        pairs.push(("page", Some(page.clone())));
    }
    for key in crate::models::record_filters::relationship::KEYS {
        if let Some(value) = query.get(key).filter(|value| !is_blank(value)) {
            pairs.push((key, Some(value.clone())));
        }
    }
    pairs
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = Parameters::query_strings(raw.as_deref())?;
        render_show(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(_raw): RawQuery,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let query = params.strings();
        let current_account_id = match web.current.as_ref() {
            Some(current) => current.user.account_id,
            None => return Err(AppError::Internal("missing user".to_owned())),
        };
        let action = if params.get("follow").is_some() {
            Some("follow".to_owned())
        } else if params.get("unfollow").is_some() {
            Some("unfollow".to_owned())
        } else if params.get("remove_from_followers").is_some() {
            Some("remove_from_followers".to_owned())
        } else if params.get("block_domains").is_some()
            || params.get("remove_domains_from_followers").is_some()
        {
            Some("remove_domains_from_followers".to_owned())
        } else {
            None
        };
        if params.require("form_account_batch").is_ok() {
            let account_ids = match params.dig(&["form_account_batch", "account_ids"]) {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(crate::vendor::action_controller::to_param_string)
                    .filter(|value| !value.is_empty())
                    .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                    .collect(),
                _ => Vec::new(),
            };
            let batch = AccountBatch {
                action: action.clone(),
                current_account_id: Some(current_account_id),
                account_ids,
                select_all_matching: None,
                query_ids: Vec::new(),
            };
            let allow = || Ok(());
            let allow_account = |_: &crate::models::account::AccountRow| Ok(());
            let allow_report = |_: i64| Ok(());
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
                    suppress_follow_recommendation: &allow,
                    unsuppress_follow_recommendation: &allow,
                    approve_user: &allow_account,
                    reject_user: &allow_account,
                    suspend_account: &allow_account,
                    update_report: &allow_report,
                },
            )
            .await;
            if let Err(error) = outcome {
                if matches!(error, AppError::NotPermitted | AppError::NotFound) {
                    if action.as_deref() == Some("follow") {
                        web.flash.set(
                            "alert",
                            Value::String(
                                t(&web.locale(), "relationships.follow_failure").to_owned(),
                            ),
                        );
                    }
                } else {
                    return Err(error);
                }
            }
        }
        let redirect = crate::config::routes::with_query(PATH, &filter_query(&query));
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    web.respond(result)
}

fn filter_links(
    locale: &str,
    query: &HashMap<String, String>,
    key: &str,
    choices: &[(&str, Option<&str>)],
) -> Vec<String> {
    let current: crate::app::helpers::admin_helpers::filter_helper::Params = query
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
    choices
        .iter()
        .map(|(label, value)| {
            let more: crate::app::helpers::admin_helpers::filter_helper::Params = [(
                key.to_owned(),
                value.map(|value| {
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.to_owned(),
                    )
                }),
            )]
            .into_iter()
            .collect();
            crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
                t(locale, label),
                PATH,
                &current,
                &more,
                None,
            )
        })
        .collect()
}

fn action_button(state: &AppState, locale: &str, icon: &str, key: &str, confirm: &str) -> String {
    let icon = crate::app::helpers::application_helper::material_symbol(&state.web.assets, icon);
    crate::vendor::action_view::tag(
        "button",
        Some(&crate::vendor::action_view::Content::safe(format!(
            "{}{}",
            icon,
            crate::vendor::action_view::escape_once_html(t(locale, key))
        ))),
        &[
            (
                "class".to_owned(),
                crate::vendor::action_view::AttrValue::str("table-action-link"),
            ),
            (
                "data-confirm".to_owned(),
                crate::vendor::action_view::AttrValue::str(t(locale, confirm)),
            ),
            (
                "name".to_owned(),
                crate::vendor::action_view::AttrValue::str(match key {
                    "relationships.follow_selected_followers" => "follow",
                    "relationships.remove_selected_follows" => "unfollow",
                    "relationships.remove_selected_followers" => "remove_from_followers",
                    _ => "remove_domains_from_followers",
                }),
            ),
            (
                "type".to_owned(),
                crate::vendor::action_view::AttrValue::str("submit"),
            ),
        ],
    )
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let mut filter_params = query
        .iter()
        .filter(|(key, _)| {
            crate::models::record_filters::relationship::KEYS.contains(&key.as_str())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Vec<_>>();
    filter_params.sort_by(|left, right| left.0.cmp(&right.0));
    let ids = crate::models::record_filters::relationship::execute(
        state.reading(),
        current.user.account_id,
        &filter_params,
        chrono::Utc::now(),
    )
    .await
    .map_err(|error| match error {
        crate::models::record_filters::FilterExecutionError::Database(error) => AppError::Db(error),
        other => AppError::InvalidParameter(other.to_string()),
    })?;
    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;
    let page_ids = ids
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .copied()
        .collect::<Vec<_>>();
    let references = page_ids
        .iter()
        .map(
            |id| crate::app::presenters::account_relationships_presenter::AccountReference {
                id: *id,
                domain: None,
            },
        )
        .collect::<Vec<_>>();
    let mut redis = state.redis.clone();
    let relationships =
        crate::app::presenters::account_relationships_presenter::AccountRelationships::load(
            state.reading(),
            &mut redis,
            &references,
            current.user.account_id,
            Default::default(),
        )
        .await?;
    let routes = web.routes.clone();
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        Some(current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?;
    let mut accounts = Vec::new();
    let accounts_on_page = crate::models::account::find_many(state.reading(), &page_ids).await?;
    for (id, account) in page_ids.into_iter().zip(accounts_on_page) {
        let stats =
            crate::models::account_stat::AccountStat::find_by_account(state.reading(), id).await?;
        let statuses_count = stats.as_ref().map_or(0, |stats| stats.statuses_count());
        let followers_count = stats.as_ref().map_or(0, |stats| stats.followers_count());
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
        let account_link = crate::app::helpers::home_helper::account_link_to(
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
        let following = relationships.following.contains_key(&id);
        let followed_by = relationships.followed_by.get(&id).copied().unwrap_or(false);
        let last = stats
            .as_ref()
            .and_then(|stats| stats.last_status_at)
            .map(|value| {
                (
                    crate::vendor::ruby_date::iso8601_date(&value.date()),
                    crate::vendor::ruby_datetime::localized_date(value.date(), &locale),
                )
            });
        accounts.push(show_view::row(&show_view::Row {
            locale: &locale,
            assets: &state.web.assets,
            account_id: id,
            following,
            followed_by,
            account_link: &account_link,
            statuses_count,
            statuses_display: &crate::app::helpers::application_helper::friendly_number_to_human(
                statuses_count,
                &locale,
            )
            .unwrap_or_else(|| statuses_count.to_string()),
            followers_count,
            followers_display: &crate::app::helpers::application_helper::friendly_number_to_human(
                followers_count,
                &locale,
            )
            .unwrap_or_else(|| followers_count.to_string()),
            last_status_at: last
                .as_ref()
                .map(|(iso, label)| (iso.as_str(), label.as_str())),
        }));
    }
    let relationship = query
        .get("relationship")
        .filter(|value| !is_blank(value))
        .map(String::as_str)
        .unwrap_or("following");
    let mut actions = Vec::new();
    if relationship == "followed_by" {
        actions.push(action_button(
            state,
            &locale,
            "person_add",
            "relationships.follow_selected_followers",
            "relationships.confirm_follow_selected_followers",
        ));
    }
    if relationship != "followed_by" {
        actions.push(action_button(
            state,
            &locale,
            "person_remove",
            "relationships.remove_selected_follows",
            "relationships.confirm_remove_selected_follows",
        ));
    }
    if relationship != "following" {
        actions.push(action_button(
            state,
            &locale,
            "delete",
            "relationships.remove_selected_followers",
            "relationships.confirm_remove_selected_followers",
        ));
    }
    if relationship == "followed_by" {
        actions.push(action_button(
            state,
            &locale,
            "delete",
            "relationships.remove_selected_domains",
            "admin.reports.are_you_sure",
        ));
    }
    let relationship_links = filter_links(
        &locale,
        query,
        "relationship",
        &[
            ("relationships.following", None),
            ("relationships.followers", Some("followed_by")),
            ("relationships.mutual", Some("mutual")),
        ],
    );
    let status_links = filter_links(
        &locale,
        query,
        "status",
        &[
            ("generic.all", None),
            ("relationships.primary", Some("primary")),
            ("relationships.moved", Some("moved")),
        ],
    );
    let activity_links = filter_links(
        &locale,
        query,
        "activity",
        &[
            ("generic.all", None),
            ("relationships.dormant", Some("dormant")),
        ],
    );
    let order_links = filter_links(
        &locale,
        query,
        "order",
        &[
            ("relationships.most_recent", None),
            ("relationships.last_active", Some("active")),
        ],
    );
    let carried = filter_params
        .into_iter()
        .filter(|(_, value)| !is_blank(value))
        .collect::<Vec<_>>();
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs = filter_query(query)
            .into_iter()
            .filter(|(key, _)| *key != "page")
            .collect::<Vec<_>>();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(PATH, &pairs)
    });
    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let token = web.csrf_token();
    let body = show_view::render(&show_view::Show {
        locale: &locale,
        token: Some(&token),
        page: page_number,
        carried: &carried,
        relationship,
        relationship_links: &relationship_links,
        status_links: &status_links,
        activity_links: &activity_links,
        order_links: &order_links,
        actions: &actions.join("\n"),
        accounts: &accounts,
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
            current_path: PATH.to_owned(),
        },
    )
    .await
}
