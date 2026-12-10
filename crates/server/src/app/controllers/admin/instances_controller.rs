use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::{json, Value};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::instances::show::{Availability, Delivery};
use crate::app::views::admin::instances::{dashboard, index as index_view, instance as item_view};
use crate::app::views::admin::instances::{show as show_view, FILTER_KEYS};
use crate::app::views::admin::instances::{AVAILABILITY_DAYS, LOGS_LIMIT};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::instance::Instance;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const INSTANCES_PATH: &str = "/admin/instances";

pub const PER_PAGE: i64 = 40;

pub const DASHBOARD_DAYS: i64 = 6;

pub fn instance_path(domain: &str) -> String {
    format!("/admin/instances/{domain}")
}

pub fn restart_delivery_path(domain: &str) -> String {
    format!("/admin/instances/{domain}/restart_delivery")
}

pub fn stop_delivery_path(domain: &str) -> String {
    format!("/admin/instances/{domain}/stop_delivery")
}

pub fn clear_delivery_errors_path(domain: &str) -> String {
    format!("/admin/instances/{domain}/clear_delivery_errors")
}

pub fn moderation_notes_path(domain: &str) -> String {
    format!("/admin/instances/{domain}/moderation_notes")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/instances", get(index))
        .route("/admin/instances/{id}", get(show).delete(destroy))
        .route(
            "/admin/instances/{id}/clear_delivery_errors",
            post(clear_delivery_errors),
        )
        .route(
            "/admin/instances/{id}/restart_delivery",
            post(restart_delivery),
        )
        .route("/admin/instances/{id}/stop_delivery", post(stop_delivery))
}

fn limited_federation_mode(state: &AppState) -> bool {
    state.runtime.config.limited_federation_mode
}

fn normalized_domain(value: &str) -> String {
    crate::vendor::addressable_host::normalize_domain(Some(value))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn confirm(locale: &str) -> &'static str {
    t(locale, "admin.accounts.are_you_sure")
}

fn button(label: &str, path: &str, extra: &[(&str, &str)]) -> String {
    let mut attributes = vec![("class".to_owned(), AttrValue::str("button"))];
    for (key, value) in extra {
        attributes.push(((*key).to_owned(), AttrValue::str(*value)));
    }
    action_view::link_to(Some(&Content::text(label)), path, &attributes)
}

fn plain_link(label: &str, path: &str, extra: &[(&str, &str)]) -> String {
    let attributes: Vec<(String, AttrValue)> = extra
        .iter()
        .map(|(key, value)| ((*key).to_owned(), AttrValue::str(*value)))
        .collect();
    action_view::link_to(Some(&Content::text(label)), path, &attributes)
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
        authorize(&web, crate::policies::instance::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn show(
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
        authorize(&web, crate::policies::instance::show)?;
        render_show(&state, &mut web, &normalized_domain(&id), None, &[]).await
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
        let account_id = authorize(&web, crate::policies::instance::destroy)?;
        let domain = normalized_domain(&id);
        let locale = web.locale();

        let mut redis = state.redis.clone();
        if let Err(error) = crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::admin_domain_purge(),
            vec![json!(domain)],
        )
        .await
        {
            return Err(AppError::from(error));
        }

        log_action(
            state.writing(),
            account_id,
            "destroy",
            LogTarget {
                target_type: Some("Instance".to_owned()),
                target_id: None,
                human_identifier: Some(domain.clone()),
                route_param: Some(domain.clone()),
                permalink: None,
            },
        )
        .await?;

        web.flash.set(
            "notice",
            Value::String(t_with(
                &locale,
                "admin.instances.destroyed_msg",
                &[("domain", &domain)],
            )),
        );
        Ok(finish_redirect(&mut web, INSTANCES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn clear_delivery_errors(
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
        authorize(&web, crate::policies::delivery::clear_delivery_errors)?;
        let domain = normalized_domain(&id);
        let mut redis = state.redis.clone();
        if let Err(error) =
            crate::app::lib::delivery_failure_tracker::clear_failures(&mut redis, &domain).await
        {
            return Err(AppError::Internal(error.to_string()));
        }
        Ok(finish_redirect(&mut web, &instance_path(&domain)))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn restart_delivery(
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
        let account_id = authorize(&web, crate::policies::delivery::restart_delivery)?;
        let domain = normalized_domain(&id);
        let mut redis = state.redis.clone();

        let unavailable = crate::models::unavailable_domain::UnavailableDomain::find_by_domain(
            state.reading(),
            &domain,
        )
        .await?;

        if let Some(record) = unavailable {
            if let Err(error) = crate::app::lib::delivery_failure_tracker::track_success(
                state.writing(),
                &mut redis,
                &domain,
            )
            .await
            {
                return Err(AppError::Internal(error.to_string()));
            }
            log_action(
                state.writing(),
                account_id,
                "destroy",
                LogTarget {
                    target_type: Some("UnavailableDomain".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(domain.clone()),
                    route_param: None,
                    permalink: None,
                },
            )
            .await?;
        }
        Ok(finish_redirect(&mut web, &instance_path(&domain)))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn stop_delivery(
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
        let account_id = authorize(&web, crate::policies::delivery::stop_delivery)?;
        let domain = normalized_domain(&id);
        let mut redis = state.redis.clone();

        let record = match crate::models::unavailable_domain::UnavailableDomain::create(
            state.writing(),
            &mut redis,
            &domain,
        )
        .await?
        {
            Ok(record) => record,
            Err(error) => {
                return Err(AppError::Validation(format!("{error:?}")));
            }
        };

        log_action(
            state.writing(),
            account_id,
            "create",
            LogTarget {
                target_type: Some("UnavailableDomain".to_owned()),
                target_id: Some(record.id),
                human_identifier: Some(domain.clone()),
                route_param: None,
                permalink: None,
            },
        )
        .await?;
        Ok(finish_redirect(&mut web, &instance_path(&domain)))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let limited_federation = limited_federation_mode(state);

    let mut params: Vec<(String, String)> = query
        .iter()
        .filter(|(key, _)| FILTER_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    params.sort_by(|left, right| left.0.cmp(&right.0));
    let effective = if limited_federation {
        vec![("allowed".to_owned(), "true".to_owned())]
    } else {
        params.clone()
    };

    let mut redis = state.redis.clone();
    let warning_domains =
        crate::app::lib::delivery_failure_tracker::warning_domains(state.reading(), &mut redis)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?;
    let warning_map = crate::app::lib::delivery_failure_tracker::warning_domains_map(
        state.reading(),
        &mut redis,
        None,
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;

    let domains = crate::models::record_filters::instance::execute(
        state.reading(),
        &effective,
        &warning_domains,
    )
    .await
    .map_err(|error| match error {
        crate::models::record_filters::FilterExecutionError::Database(error) => AppError::Db(error),
        other => AppError::InvalidParameter(other.to_string()),
    })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = domains.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let mut items = Vec::new();
    for domain in domains.iter().skip(offset).take(PER_PAGE as usize) {
        let record = Instance::find(state.reading(), domain).await?;
        let block = crate::models::domain_block::rule_record_for(state.reading(), domain).await?;
        let allow = record.domain_allow(state.reading()).await?;
        let policies = block.as_ref().map(|block| {
            crate::app::helpers::admin_helpers::content_policies_helper::policy_list(
                block
                    .rule
                    .policies()
                    .into_iter()
                    .map(|policy| policy.name()),
                |name| {
                    t(
                        &locale,
                        &format!("admin.instances.content_policies.policies.{name}"),
                    )
                    .to_owned()
                },
            )
        });
        let accounts_count = record.accounts_count.unwrap_or(0);
        let friendly = crate::app::helpers::application_helper::friendly_number_to_human(
            accounts_count,
            &locale,
        )
        .unwrap_or_else(|| accounts_count.to_string());
        let failing = warning_map.iter().any(|(name, _)| name == domain);

        items.push(item_view::render(&item_view::Instance {
            locale: &locale,
            domain,
            path: &instance_path(domain),
            assets: &state.web.assets,
            failing,
            policy_list: policies.as_deref(),
            public_comment: block.as_ref().and_then(|b| b.public_comment.as_deref()),
            private_comment: block.as_ref().and_then(|b| b.private_comment.as_deref()),
            allowed: allow.is_some(),
            accounts_count,
            friendly_accounts_count: &friendly,
        }));
    }

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = params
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
    let one = |value: &str| {
        Some(crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(value.to_owned()))
    };
    let link = |label: &str, key: &str, value: Option<&str>| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params =
            [(key.to_owned(), value.and_then(one))]
                .into_iter()
                .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            label,
            INSTANCES_PATH,
            &current_params,
            &more,
            None,
        )
    };

    let mut moderation_links = vec![link(
        t(&locale, "admin.instances.moderation.all"),
        "limited",
        None,
    )];
    if !limited_federation {
        moderation_links.push(link(
            t(&locale, "admin.instances.moderation.limited"),
            "limited",
            Some("1"),
        ));
    }
    let availability_links = vec![
        link(
            t(&locale, "admin.instances.delivery.all"),
            "availability",
            None,
        ),
        link(
            t(&locale, "admin.instances.delivery.failing"),
            "availability",
            Some("failing"),
        ),
        link(
            t(&locale, "admin.instances.delivery.unavailable"),
            "availability",
            Some("unavailable"),
        ),
    ];

    let heading_actions = if limited_federation {
        index_view::heading_actions(&[
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_allows.add_new"),
                path: "/admin/domain_allows/new",
                id: Some("add-instance-button"),
            },
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_allows.export"),
                path: "/admin/export_domain_allows/export.csv",
                id: None,
            },
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_allows.import"),
                path: "/admin/export_domain_allows/new",
                id: None,
            },
        ])
    } else {
        index_view::heading_actions(&[
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_blocks.add_new"),
                path: "/admin/domain_blocks/new",
                id: Some("add-instance-button"),
            },
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_blocks.export"),
                path: "/admin/export_domain_blocks/export.csv",
                id: None,
            },
            index_view::HeadingAction {
                label: t(&locale, "admin.domain_blocks.import"),
                path: "/admin/export_domain_blocks/new",
                id: None,
            },
        ])
    };

    let params_for_page = params.clone();
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params_for_page
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(INSTANCES_PATH, &pairs)
    });

    let search_url = format!("{}{INSTANCES_PATH}", web.routes.base());
    let by_domain = query.get("by_domain").cloned();
    let body = index_view::render(&index_view::Index {
        locale: &locale,
        limited_federation,
        search_url: &search_url,
        reset_path: INSTANCES_PATH,
        carried: &params,
        by_domain: by_domain.as_deref(),
        moderation_links: &moderation_links,
        availability_links: &availability_links,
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
            heading_actions: Some(&heading_actions),
            body: &body,
            current_path: INSTANCES_PATH.to_owned(),
        },
    )
    .await
}

pub(super) async fn render_show(
    state: &AppState,
    web: &mut Web,
    domain: &str,
    note_content: Option<&str>,
    note_errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let limited_federation = limited_federation_mode(state);
    let actor = current_user(web)?.actor();
    let can_view_dashboard = crate::policies::dashboard::index(&actor);

    let record = Instance::find_or_initialize_by(state.reading(), domain).await?;
    let persisted = record.accounts_count.is_some();
    let block = crate::models::domain_block::rule_record_for(state.reading(), domain).await?;
    let allow = record.domain_allow(state.reading()).await?;
    let unavailable = record.unavailable_domain(state.reading()).await?;

    let mut redis = state.redis.clone();
    let today = chrono::Utc::now().date_naive();
    let period_start = today - chrono::Duration::days(DASHBOARD_DAYS);
    let period_end = today;

    let accounts_href = crate::policies::account::index(&actor).then(|| {
        crate::config::routes::with_query(
            "/admin/accounts",
            &[
                ("origin", Some("remote".to_owned())),
                ("by_domain", Some(domain.to_owned())),
            ],
        )
    });
    let reports_href = crate::policies::report::index(&actor).then(|| {
        crate::config::routes::with_query(
            "/admin/reports",
            &[("by_target_domain", Some(domain.to_owned()))],
        )
    });
    let dashboard_html = if can_view_dashboard && persisted {
        dashboard::render(&dashboard::Dashboard {
            locale: &locale,
            domain,
            period_start_at: &period_start.to_string(),
            period_end_at: &period_end.to_string(),
            accounts_href: accounts_href.as_deref(),
            reports_href: reports_href.as_deref(),
            assets: &state.web.assets,
        })
    } else {
        String::new()
    };

    let policies = block.as_ref().map(|block| {
        crate::app::helpers::admin_helpers::content_policies_helper::policy_list(
            block
                .rule
                .policies()
                .into_iter()
                .map(|policy| policy.name()),
            |name| {
                t(
                    &locale,
                    &format!("admin.instances.content_policies.policies.{name}"),
                )
                .to_owned()
            },
        )
    });

    // `Mastodon::Feature.moderation_subscriptions_enabled? &&
    // @instance.domain_block.moderation_subscription`.
    let subscription_id = block
        .as_ref()
        .and_then(|block| block.moderation_subscription_id)
        .filter(|_| {
            crate::support::mastodon::feature::moderation_subscriptions_enabled(
                state.runtime.config.experimental_features.as_deref(),
            )
        });
    let moderation_subscription_link = match subscription_id {
        Some(id) => crate::models::moderation_subscription::names(state.reading(), &[id])
            .await?
            .remove(&id)
            .map(|name| {
                // `link_to(nil, path)` shows the path.
                crate::vendor::action_view::link_to(
                    name.map(crate::vendor::action_view::Content::text).as_ref(),
                    &web.routes.admin_moderation_subscription_path(id),
                    &[],
                )
            }),
        None => None,
    };
    let advisories = render_advisories(state, web, &locale, &actor, domain).await?;

    let confirm_text = confirm(&locale);
    let domain_block_links = match &block {
        Some(block) => format!(
            "{}\n{}\n",
            button(
                t(&locale, "admin.domain_blocks.edit"),
                &format!("/admin/domain_blocks/{}/edit", block.id),
                &[],
            ),
            button(
                t(&locale, "admin.domain_blocks.undo"),
                &format!("/admin/domain_blocks/{}", block.id),
                &[("data-confirm", confirm_text), ("data-method", "delete")],
            ),
        ),
        None => format!(
            "{}\n",
            button(
                t(&locale, "admin.domain_blocks.add_new"),
                &crate::config::routes::with_query(
                    "/admin/domain_blocks/new",
                    &[("_domain", Some(domain.to_owned()))],
                ),
                &[],
            )
        ),
    };

    let domain_allow_links = match &allow {
        Some(allow) => format!(
            "{}\n",
            button(
                t(&locale, "admin.domain_allows.undo"),
                &format!("/admin/domain_allows/{}", allow.id),
                &[
                    ("class", "button button--destructive"),
                    ("data-confirm", confirm_text),
                    ("data-method", "delete"),
                ],
            )
        ),
        None => format!(
            "{}\n",
            button(
                t(&locale, "admin.domain_allows.add_new"),
                &crate::config::routes::with_query(
                    "/admin/domain_allows",
                    &[("domain_allow[domain]", Some(domain.to_owned()))],
                ),
                &[("rel", "nofollow"), ("data-method", "post")],
            )
        ),
    };

    let exhausted = record
        .exhausted_deliveries_days(&mut redis)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let failure_days = crate::app::lib::delivery_failure_tracker::days(
        &mut redis,
        domain,
        crate::app::lib::delivery_failure_tracker::Resolution::Days,
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;

    let availability_days = if persisted {
        record
            .availability_over_days(&mut redis, AVAILABILITY_DAYS, period_end)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?
    } else {
        Vec::new()
    };
    let availability: Vec<Availability<'_>> = availability_days
        .iter()
        .map(|(date, failing)| Availability {
            date_title: Box::leak(
                crate::vendor::ruby_datetime::localized_date(*date, &locale).into_boxed_str(),
            ),
            failing: *failing,
        })
        .collect();

    let post = &[("data-confirm", confirm_text), ("data-method", "post")];
    let delivery = if let Some(unavailable) = &unavailable {
        Some(Delivery::Unavailable {
            since: Box::leak(
                crate::vendor::ruby_datetime::localized_date(
                    unavailable.created_at.date(),
                    &locale,
                )
                .into_boxed_str(),
            ),
            restart_link: Box::leak(
                plain_link(
                    t(&locale, "admin.instances.delivery.restart"),
                    &restart_delivery_path(domain),
                    post,
                )
                .into_boxed_str(),
            ),
        })
    } else if exhausted.is_empty() {
        Some(Delivery::Healthy {
            stop_link: Box::leak(
                plain_link(
                    t(&locale, "admin.instances.delivery.stop"),
                    &stop_delivery_path(domain),
                    post,
                )
                .into_boxed_str(),
            ),
        })
    } else {
        Some(Delivery::Failing {
            days: i64::from(failure_days),
            clear_link: Box::leak(
                plain_link(
                    t(&locale, "admin.instances.delivery.clear"),
                    &clear_delivery_errors_path(domain),
                    post,
                )
                .into_boxed_str(),
            ),
            stop_link: Box::leak(
                plain_link(
                    t(&locale, "admin.instances.delivery.stop"),
                    &stop_delivery_path(domain),
                    post,
                )
                .into_boxed_str(),
            ),
        })
    };

    let purge_link = if record.is_purgeable(state.reading()).await? {
        Some(plain_link(
            t(&locale, "admin.instances.purge"),
            &instance_path(domain),
            &[
                ("data-confirm", t(&locale, "admin.instances.confirm_purge")),
                ("data-method", "delete"),
                ("class", "button button--destructive"),
            ],
        ))
    } else {
        None
    };

    let (action_logs, view_all_logs_link) = if persisted {
        let ids = crate::models::record_filters::admin_action_log::execute(
            state.reading(),
            &[("target_domain".to_owned(), domain.to_owned())],
        )
        .await
        .map_err(|error| match error {
            crate::models::record_filters::FilterExecutionError::Database(error) => {
                AppError::Db(error)
            }
            other => AppError::InvalidParameter(other.to_string()),
        })?;
        let ids: Vec<i64> = ids.into_iter().take(LOGS_LIMIT as usize).collect();
        let items = crate::app::controllers::admin::action_logs_controller::render_items(
            state,
            &locale,
            &web.routes.clone(),
            &ids,
        )
        .await?;
        let link = format!(
            "{}\n",
            button(
                t(&locale, "admin.instances.audit_log.view_all"),
                &crate::config::routes::with_query(
                    crate::app::controllers::admin::action_logs_controller::ACTION_LOGS_PATH,
                    &[("target_domain", Some(domain.to_owned()))],
                ),
                &[("class", "button")],
            )
        );
        (items, link)
    } else {
        (Vec::new(), String::new())
    };

    let notes = render_notes(state, web, &locale, domain).await?;
    let token = web.csrf_token();
    let note_url = moderation_notes_path(domain);

    let messages =
        crate::app::views::shared::error_messages::render(&locale, note_errors.len(), note_errors);
    let body = {
        let none = |_: &str| Vec::new();
        show_view::render(&show_view::Show {
            locale: &locale,
            domain,
            persisted,
            can_view_dashboard,
            dashboard: &dashboard_html,
            limited_federation,
            policy_list: policies.as_deref(),
            moderation_subscription_link: moderation_subscription_link.as_deref(),
            advisories: advisories.as_deref(),
            private_comment: block.as_ref().and_then(|b| b.private_comment.as_deref()),
            public_comment: block.as_ref().and_then(|b| b.public_comment.as_deref()),
            domain_block_links: &domain_block_links,
            domain_allow_links: &domain_allow_links,
            action_logs: &action_logs,
            view_all_logs_link: &view_all_logs_link,
            notes: &notes,
            note_form_url: &note_url,
            authenticity_token: Some(&token),
            note_content,
            note_autofocus: !note_errors.is_empty(),
            note_error_messages: &messages,
            note_errors: &none,
            availability: &availability,
            delivery: delivery.as_ref(),
            purge_link: purge_link.as_deref(),
        })
    };
    let title = show_view::page_title(domain);
    let heading_actions = format!(
        "{}\n",
        crate::app::helpers::admin_helpers::dashboard_helper::date_range(
            period_start.and_hms_opt(0, 0, 0).unwrap_or_default(),
            period_end.and_hms_opt(0, 0, 0).unwrap_or_default(),
            &locale,
        )
    );

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&heading_actions),
            body: &body,
            current_path: INSTANCES_PATH.to_owned(),
        },
    )
    .await
}

async fn render_notes(
    state: &AppState,
    web: &Web,
    locale: &str,
    domain: &str,
) -> AppResult<Vec<String>> {
    use crate::app::views::admin::report_notes::report_note;

    let actor = current_user(web)?.actor();
    let can_destroy = |account_id: i64, role: Option<&crate::models::user_role::UserRole>| {
        crate::policies::instance_moderation_note::destroy(
            &actor,
            &crate::policies::Record {
                account_id: Some(account_id),
                account_role: role,
                ..crate::policies::Record::default()
            },
        )
    };

    let rows = crate::models::instance_moderation_note::InstanceModerationNote::chronological(
        state.reading(),
        domain,
    )
    .await?;

    let author_ids: Vec<i64> = rows.iter().map(|row| row.account_id).collect();
    let authors = crate::models::account::find_many(state.reading(), &author_ids).await?;
    let mut notes = Vec::new();
    for (row, account) in rows.iter().zip(authors) {
        let avatar = account.avatar_original_url(&state.runtime.renderer.paperclip);
        let role_row =
            crate::models::user_role::UserRoleRow::for_account(state.reading(), row.account_id)
                .await?;
        let role = role_row.as_ref().map(|row| row.as_role());
        let delete_link = if can_destroy(row.account_id, role.as_ref()) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "delete",
                t(locale, "admin.reports.notes.delete"),
                &format!("/admin/instances/{domain}/moderation_notes/{}", row.id),
                &[("method", "delete")],
            )
        } else {
            String::new()
        };
        notes.push(report_note::render(&report_note::ReportNote {
            dom_id: &report_note::dom_id(report_note::Kind::InstanceModerationNote, row.id),
            avatar_url: &avatar,
            account_username: &account.username,
            account_path: &crate::config::Routes::admin_account_path(row.account_id),
            created_at_iso8601: &crate::vendor::ruby_datetime::datetime_iso8601(
                row.created_at.and_utc().timestamp(),
            )
            .unwrap_or_default(),
            created_at_title: &row.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            created_at_date: &crate::vendor::ruby_datetime::localized_date(
                row.created_at.date(),
                locale,
            ),
            content_html: &crate::app::lib::inline_renderer::linkify_text(
                state.reading(),
                &mut state.redis.clone(),
                &state.runtime.renderer,
                row.content.as_deref().unwrap_or_default(),
            )
            .await?,
            delete_link: &delete_link,
        }));
    }

    Ok(notes)
}

/// `@advisories` and `@suggestions` of the domain, rendered with
/// `admin/moderation_suggestions/_moderation_suggestions` when there are advisories.
async fn render_advisories(
    state: &AppState,
    web: &Web,
    locale: &str,
    actor: &crate::policies::Actor<'_>,
    domain: &str,
) -> AppResult<Option<String>> {
    use crate::app::views::admin::moderation_suggestions::moderation_suggestions::{
        self as suggestions_view, AdvisoryEntry, Subscription, SuggestionEntry,
    };
    use crate::models::moderation_subscription_advisory::Advisory;
    use crate::models::moderation_suggestion::Suggestion;

    let advisories = Advisory::for_domain_by_priority(state.reading(), domain).await?;
    if advisories.is_empty() {
        return Ok(None);
    }
    let suggestions = Suggestion::pending_for_domain(state.reading(), domain).await?;

    let mut ids: Vec<i64> = advisories
        .iter()
        .map(|advisory| advisory.moderation_subscription_id)
        .chain(
            suggestions
                .iter()
                .filter_map(|suggestion| suggestion.moderation_subscription_id),
        )
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let names = crate::models::moderation_subscription::names(state.reading(), &ids).await?;
    let subscription = |id: Option<i64>| {
        id.and_then(|id| {
            names.get(&id).map(|name| Subscription {
                id,
                name: name.as_deref(),
            })
        })
    };

    let advisory_entries: Vec<AdvisoryEntry<'_>> = advisories
        .iter()
        .map(|advisory| AdvisoryEntry {
            action: advisory.action_name().unwrap_or_default(),
            subscription: subscription(Some(advisory.moderation_subscription_id)),
        })
        .collect();
    let suggestion_entries: Vec<SuggestionEntry<'_>> = suggestions
        .iter()
        .map(|suggestion| SuggestionEntry {
            id: suggestion.id,
            action: suggestion.action_name().unwrap_or_default(),
            subscription: subscription(suggestion.moderation_subscription_id),
        })
        .collect();
    let material_symbol = |icon: &str| {
        crate::app::helpers::application_helper::material_symbol(&state.web.assets, icon)
    };
    suggestions_view::render(&suggestions_view::ModerationSuggestions {
        locale,
        routes: &web.routes,
        advisories: &advisory_entries,
        suggestions: &suggestion_entries,
        can_apply: crate::policies::moderation_suggestion::apply(actor),
        material_symbol: &material_symbol,
    })
    .map(Some)
}
