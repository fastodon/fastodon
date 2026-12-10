use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use indexmap::IndexMap;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::reports::index::{self as index_view, Card, Index, Limit, Summary};
use crate::app::views::admin::reports::{header_details, FILTER_KEYS};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::report::Report;
use crate::models::report_filter::ReportFilter;
use crate::AppState;

pub const REPORTS_PATH: &str = "/admin/reports";

pub const PER_PAGE: i64 = 40;

pub fn report_path(id: i64) -> String {
    format!("/admin/reports/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(REPORTS_PATH, get(index))
        .route("/admin/reports/{id}", get(show))
        .route(
            "/admin/reports/{id}/assign_to_self",
            axum::routing::post(assign_to_self),
        )
        .route(
            "/admin/reports/{id}/unassign",
            axum::routing::post(unassign),
        )
        .route("/admin/reports/{id}/reopen", axum::routing::post(reopen))
        .route("/admin/reports/{id}/resolve", axum::routing::post(resolve))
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
        authorize(&web, crate::policies::report::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn assign_to_self(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, report) = match prepare(&state, peer, &headers, id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };
    let current = match current_user(&web) {
        Ok(current) => current.clone(),
        Err(error) => return finish_error(&mut web, error),
    };
    if let Err(error) = report
        .assign_to_self(state.writing(), current.user.account_id)
        .await
    {
        return finish_error(&mut web, error);
    }
    if let Err(error) = log(&state, &web, "assigned_to_self", &report).await {
        return finish_error(&mut web, error);
    }
    finish_redirect(&mut web, &report_path(report.id))
}

pub async fn unassign(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, report) = match prepare(&state, peer, &headers, id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };
    if let Err(error) = report.unassign(state.writing()).await {
        return finish_error(&mut web, error);
    }
    if let Err(error) = log(&state, &web, "unassigned", &report).await {
        return finish_error(&mut web, error);
    }
    finish_redirect(&mut web, &report_path(report.id))
}

pub async fn reopen(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, report) = match prepare(&state, peer, &headers, id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };
    if let Err(error) = report.unresolve(state.writing()).await {
        return finish_error(&mut web, error);
    }
    if let Err(error) = log(&state, &web, "reopen", &report).await {
        return finish_error(&mut web, error);
    }
    finish_redirect(&mut web, &report_path(report.id))
}

pub async fn resolve(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, report) = match prepare(&state, peer, &headers, id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };
    let current = match current_user(&web) {
        Ok(current) => current.clone(),
        Err(error) => return finish_error(&mut web, error),
    };
    if let Err(error) = report
        .resolve(state.writing(), current.user.account_id)
        .await
    {
        return finish_error(&mut web, error);
    }
    if let Err(error) = log(&state, &web, "resolve", &report).await {
        return finish_error(&mut web, error);
    }
    let locale = web.locale();
    web.flash.set(
        "notice",
        serde_json::Value::String(t(&locale, "admin.reports.resolved_msg").to_owned()),
    );
    finish_redirect(&mut web, REPORTS_PATH)
}

async fn prepare(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    id: String,
) -> Result<(Web, Report), crate::app::controllers::application_controller::Halted> {
    let mut web = begin_page(state, peer, headers).await?;
    if let Err(error) = authorize(&web, crate::policies::report::update) {
        return Err(finish_error(&mut web, error).into());
    }
    let id = match id.parse::<i64>() {
        Ok(id) => id,
        Err(_) => return Err(finish_error(&mut web, AppError::NotFound).into()),
    };
    match Report::find(state.reading(), id).await {
        Ok(report) => Ok((web, report)),
        Err(error) => Err(finish_error(&mut web, error).into()),
    }
}

async fn log(state: &AppState, web: &Web, action: &str, report: &Report) -> AppResult<()> {
    let current = current_user(web)?;
    crate::app::controllers::concerns::accountable_concern::log_action(
        state.writing(),
        current.user.account_id,
        action,
        crate::models::admin_action_log::LogTarget {
            target_type: Some(report.object_type().to_owned()),
            target_id: Some(report.id),
            human_identifier: Some(report.to_log_human_identifier().to_string()),
            route_param: None,
            permalink: None,
        },
    )
    .await?;
    Ok(())
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?;

    let mut filter_params: IndexMap<String, String> = IndexMap::new();
    for key in FILTER_KEYS {
        if let Some(value) = query.get(key) {
            filter_params.insert(key.to_owned(), value.clone());
        }
    }
    let reports = ReportFilter::new(filter_params)
        .results(state.reading())
        .await
        .map_err(|error| match error {
            crate::models::report_filter::Error::Database(error) => AppError::Db(error),
            other => AppError::InvalidParameter(other.to_string()),
        })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = reports.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;
    let window: Vec<&Report> = reports
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .collect();

    let mut grouped: Vec<(i64, Vec<&Report>)> = Vec::new();
    for report in &window {
        match grouped
            .iter_mut()
            .find(|(target, _)| *target == report.target_account_id)
        {
            Some((_, entries)) => entries.push(report),
            None => grouped.push((report.target_account_id, vec![report])),
        }
    }

    let target_ids: Vec<i64> = grouped.iter().map(|(id, _)| *id).collect();
    let targets = crate::models::account::find_many(state.reading(), &target_ids).await?;
    let mut cards = String::new();
    for ((target_account_id, entries), target) in grouped.iter().zip(targets) {
        let notes_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM account_moderation_notes WHERE target_account_id = $1",
        )
        .bind(*target_account_id)
        .fetch_one(state.reading())
        .await?;

        let user_disabled: bool = sqlx::query_scalar(
            "SELECT COALESCE((SELECT disabled FROM users WHERE account_id = $1), false)",
        )
        .bind(*target_account_id)
        .fetch_one(state.reading())
        .await?;
        let target_suspended =
            target.suspended_at.is_some() && target.id != crate::models::account::INSTANCE_ACTOR_ID;
        let limit = if target_suspended {
            Limit::Suspended
        } else if target.requested_deletion_at.is_some() && !target.is_instance_actor() {
            Limit::Deleted
        } else if target.silenced_at.is_some() {
            Limit::Silenced
        } else if user_disabled {
            Limit::Disabled
        } else {
            Limit::None
        };

        let emojis =
            crate::app::helpers::accounts_helper::account_custom_emojis(state, &target).await?;
        let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
            &target,
            &emojis,
            autoplay.preferred,
        );
        let activitypub_url = routes.account_url(&target.username);
        let web_url = routes.web_url(&format!("@{}", target.pretty_acct()));
        let avatar_original = target.avatar_original_url(&state.runtime.renderer.paperclip);
        let avatar_static = target.avatar_static_url(&state.runtime.renderer.paperclip);
        let account_link = crate::app::helpers::home_helper::account_link_to(
            Some(&crate::app::helpers::home_helper::MinimalAccount {
                acct: &target.pretty_acct(),
                display_name_html: &display_name,
                avatar_original_url: &avatar_original,
                avatar_static_url: &avatar_static,
                suspended: target_suspended,
                activitypub_url: &activitypub_url,
                web_url: &web_url,
            }),
            "",
            Some(&crate::config::Routes::admin_account_path(
                *target_account_id,
            )),
            autoplay.setting,
            "",
            "",
            "",
        );

        let mut prepared = Vec::with_capacity(entries.len());
        for report in entries {
            let reporter_account =
                crate::models::account::find(state.reading(), report.account_id).await?;
            let reporter_link = if reporter_account.is_instance_actor() {
                None
            } else if reporter_account.is_local() {
                crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                    state.reading(),
                    Some(&reporter_account),
                    None,
                    &state.runtime.renderer.paperclip,
                )
                .await?
            } else {
                None
            };
            let assigned_link = match report.assigned_account_id {
                Some(assigned_id) => {
                    let assigned =
                        crate::models::account::find(state.reading(), assigned_id).await?;
                    crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                        state.reading(),
                        Some(&assigned),
                        None,
                        &state.runtime.renderer.paperclip,
                    )
                    .await?
                }
                None => None,
            };
            let media_count = report.media_attachments_count(state.reading()).await?;
            let collection_count: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM collection_reports WHERE report_id = $1")
                    .bind(report.id)
                    .fetch_one(state.reading())
                    .await?;
            prepared.push((
                report,
                reporter_account,
                reporter_link,
                assigned_link,
                media_count,
                collection_count,
                report_path(report.id),
            ));
        }

        let summaries: Vec<Summary<'_>> = prepared
            .iter()
            .map(
                |(
                    report,
                    reporter_account,
                    reporter_link,
                    assigned_link,
                    media_count,
                    collection_count,
                    path,
                )| Summary {
                    reporter: match reporter_link {
                        Some(link) => header_details::Reporter::Local { link },
                        None if reporter_account.is_instance_actor() => {
                            header_details::Reporter::InstanceActor {
                                hostname: &hosts.web_domain,
                            }
                        }
                        None => header_details::Reporter::Remote {
                            domain: reporter_account.domain.as_deref().unwrap_or_default(),
                        },
                    },
                    report_path: path,
                    comment: Some(report.comment.as_str()).filter(|comment| !is_blank(comment)),
                    status_count: report.status_ids.len() as i64,
                    media_count: *media_count,
                    collection_count: *collection_count,
                    forwarded_to: report
                        .forwarded
                        .unwrap_or(false)
                        .then(|| target.domain.as_deref().unwrap_or_default()),
                    assigned_link: assigned_link.as_deref(),
                },
            )
            .collect();

        cards.push_str(&index_view::card(&Card {
            locale: &locale,
            account_link: &account_link,
            account_path: &crate::config::Routes::admin_account_path(*target_account_id),
            notes_count,
            limit,
            summaries: &summaries,
            assets: &state.web.assets,
        }));
    }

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
    let link = |label_key: &str, key: &str, value: Option<&str>| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params = [(
            key.to_owned(),
            value.map(|value| {
                crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(value.to_owned())
            }),
        )]
        .into_iter()
        .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            t(&locale, label_key),
            REPORTS_PATH,
            &current_params,
            &more,
            None,
        )
    };

    let status_links = vec![
        link("admin.reports.unresolved", "resolved", None),
        link("admin.reports.resolved", "resolved", Some("1")),
    ];
    let origin_links = vec![
        link("admin.accounts.location.all", "target_origin", None),
        link(
            "admin.accounts.location.local",
            "target_origin",
            Some("local"),
        ),
        link(
            "admin.accounts.location.remote",
            "target_origin",
            Some("remote"),
        ),
    ];

    let carried: Vec<(String, String)> = FILTER_KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .filter(|value| !is_blank(value))
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = query
            .iter()
            .filter(|(key, _)| key.as_str() != "page")
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(REPORTS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        status_links: &status_links,
        origin_links: &origin_links,
        search_url: &routes.web_url("admin/reports"),
        carried: &carried,
        by_target_domain: query.get("by_target_domain").map(String::as_str),
        reset_path: REPORTS_PATH,
        cards: &cards,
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
            current_path: REPORTS_PATH.to_owned(),
        },
    )
    .await
}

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
        authorize(&web, crate::policies::report::show)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let report = Report::find(state.reading(), id).await?;
        render_show(
            &state,
            &mut web,
            &report,
            query.get("autoplay").map(String::as_str),
            "",
            None,
            false,
        )
        .await
    }
    .await;
    finish_page(&mut web, result)
}

/// The `admin/reports/_actions` partial, with `@statuses = @report.statuses.with_includes` and
/// `@report.collections`.
async fn report_actions(
    state: &AppState,
    web: &Web,
    report: &Report,
    target: &crate::models::account::AccountRow,
    collection_ids: &[i64],
    locale: &str,
    token: &str,
) -> AppResult<String> {
    use crate::app::views::admin::reports::actions;

    // `Status.with_discarded.where(id: status_ids)`: whether each has media or a preview card and
    // whether it is discarded.
    let statuses: Vec<(bool, Option<Vec<i64>>, Vec<i64>, bool)> = sqlx::query_as(
        "SELECT s.deleted_at IS NOT NULL, s.ordered_media_attachment_ids, \
         ARRAY(SELECT m.id FROM media_attachments m WHERE m.status_id = s.id), \
         EXISTS(SELECT 1 FROM preview_cards_statuses p WHERE p.status_id = s.id) \
         FROM statuses s WHERE s.id = ANY($1)",
    )
    .bind(&report.status_ids)
    .fetch_all(state.reading())
    .await?;
    let show_mark_as_sensitive = !collection_ids.is_empty()
        || statuses
            .iter()
            .any(|(discarded, ordered_ids, media_ids, with_preview_card)| {
                let with_media = !crate::models::status::ordered_media_attachments(
                    media_ids,
                    ordered_ids.as_deref(),
                )
                .is_empty();
                (with_media || *with_preview_card) && !discarded
            });

    let user: Option<(bool, bool, bool)> = sqlx::query_as(
        "SELECT approved, disabled, confirmed_at IS NOT NULL FROM users WHERE account_id = $1",
    )
    .bind(target.id)
    .fetch_optional(state.reading())
    .await?;
    let (user_approved, user_disabled, user_confirmed) = user.unwrap_or_default();
    let role = crate::models::user_role::UserRoleRow::for_account(state.reading(), target.id)
        .await?
        .map(|row| row.as_role());
    let record = crate::policies::Record {
        role: role.as_ref(),
        instance_actor: target.is_instance_actor(),
        ..Default::default()
    };
    let current = current_user(web)?;
    let actor = current.actor();
    let can = actions::Permissions {
        warn: crate::policies::account::warn(&actor, &record),
        enable: crate::policies::user::enable(&actor),
        disable: crate::policies::user::disable(&actor, &record),
        unsensitive: crate::policies::account::unsensitive(&actor),
        sensitive: crate::policies::account::sensitive(&actor, &record),
        unsilence: crate::policies::account::unsilence(&actor),
        silence: crate::policies::account::silence(&actor, &record),
        suspend: crate::policies::account::suspend(&actor, &record),
    };

    Ok(actions::render(&actions::Actions {
        locale,
        authenticity_token: Some(token),
        report_id: report.id,
        target_account_id: target.id,
        show_mark_as_sensitive,
        has_posts: !collection_ids.is_empty() || !statuses.is_empty(),
        local: target.is_local(),
        user_approved,
        user_disabled,
        user_confirmed,
        sensitized: target.sensitized_at.is_some(),
        silenced: target.silenced_at.is_some(),
        suspended_locally: target.suspended_at.is_some() && target.suspension_origin == Some(0),
        can,
    }))
}

pub async fn render_show(
    state: &AppState,
    web: &mut Web,
    report: &Report,
    autoplay_param: Option<&str>,
    error_messages: &str,
    note_content: Option<&str>,
    note_autofocus: bool,
) -> AppResult<page::Rendered> {
    use crate::app::views::admin::reports::{note_form, show as show_view};
    use crate::app::views::admin::shared::{collection_batch_row, status_batch_row};

    let locale = web.locale();
    let token = web.csrf_token();

    let target = crate::models::account::find(state.reading(), report.target_account_id).await?;
    let reporter = crate::models::account::find(state.reading(), report.account_id).await?;
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        autoplay_param,
    )
    .await?
    .preferred;

    let header_card = report_header_card(state, &locale, &target, autoplay).await?;
    let header_details = report_header_details(state, &locale, report, &reporter).await?;

    let comment_html = if is_blank(&report.comment) {
        None
    } else {
        Some(report_comment(state, &locale, report, &reporter).await?)
    };

    let reason_selector = crate::app::helpers::react_component_helper::react_admin_component(
        "report_reason_selector",
        &serde_json::json!({
            "category": report.category,
            "disabled": report.is_action_taken(),
            "id": report.id,
            "rule_ids": report.rule_ids.as_ref().map(|ids| {
                ids.iter().map(|id| id.to_string()).collect::<Vec<_>>()
            }),
        }),
    );

    let card_options = crate::app::controllers::admin::status_card::Options {
        locale: &locale,
        can_show: true,
        current_path: None,
        autoplay,
        viewer_account_id: None,
    };
    let mut status_rows = String::new();
    for status_id in &report.status_ids {
        let card = crate::app::controllers::admin::status_card::render_status(
            state,
            &card_options,
            *status_id,
            false,
        )
        .await?;
        status_rows.push_str(&status_batch_row::render(
            &status_batch_row::StatusBatchRow {
                object_name: crate::app::views::admin::statuses::BATCH_OBJECT_NAME,
                id: *status_id,
                status: &card,
            },
        ));
    }

    let collection_ids: Vec<i64> =
        sqlx::query_scalar("SELECT collection_id FROM collection_reports WHERE report_id = $1")
            .bind(report.id)
            .fetch_all(state.reading())
            .await?;
    let mut collection_rows = String::new();
    for collection_id in &collection_ids {
        let record =
            crate::models::collection::Collection::find(state.reading(), *collection_id).await?;
        let html = crate::app::controllers::admin::collections_controller::collection_html(
            state, &locale, &record, None, true,
        )
        .await?;
        collection_rows.push_str(&collection_batch_row::render(
            &collection_batch_row::CollectionBatchRow {
                object_name: crate::app::views::admin::collections::BATCH_OBJECT_NAME,
                id: *collection_id,
                collection: &html,
            },
        ));
    }

    let unresolved = report.is_unresolved();
    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );

    let statuses_batch_path = crate::config::routes::with_query(
        &format!(
            "/admin/accounts/{}/statuses/batch",
            report.target_account_id
        ),
        &[("report_id", Some(report.id.to_string()))],
    );
    let statuses_add_path = crate::config::routes::with_query(
        &format!("/admin/accounts/{}/statuses", report.target_account_id),
        &[("report_id", Some(report.id.to_string()))],
    );
    let collections_batch_path = crate::config::routes::with_query(
        &format!(
            "/admin/accounts/{}/collections/batch",
            report.target_account_id
        ),
        &[("report_id", Some(report.id.to_string()))],
    );
    let collections_add_path = crate::config::routes::with_query(
        &format!("/admin/accounts/{}/collections", report.target_account_id),
        &[("report_id", Some(report.id.to_string()))],
    );

    let statuses = show_view::Batch {
        batch_path: &statuses_batch_path,
        authenticity_token: Some(&token),
        add_path: &statuses_add_path,
        removable: !report.status_ids.is_empty() && unresolved,
        remove_label: t(&locale, "admin.statuses.batch.remove_from_report"),
        rows: &status_rows,
        empty: report.status_ids.is_empty(),
        nothing_here: &nothing_here,
    };
    let collections = show_view::Batch {
        batch_path: &collections_batch_path,
        authenticity_token: Some(&token),
        add_path: &collections_add_path,
        removable: !collection_ids.is_empty() && unresolved,
        remove_label: t(&locale, "admin.collections.batch.remove_from_report"),
        rows: &collection_rows,
        empty: collection_ids.is_empty(),
        nothing_here: &nothing_here,
    };

    let actions_html = if unresolved {
        Some(
            report_actions(
                state,
                web,
                report,
                &target,
                &collection_ids,
                &locale,
                &token,
            )
            .await?,
        )
    } else {
        None
    };

    let logs = report_action_logs(state, &locale, &web.routes, report).await?;
    let notes = report_notes_html(state, &locale, report).await?;

    let note_form_html = note_form::render(&note_form::NoteForm {
        locale: &locale,
        url: "/admin/report_notes",
        authenticity_token: Some(&token),
        report_id: report.id,
        error_messages,
        content: note_content,
        autofocus: note_autofocus,
        unresolved,
    });

    let body = show_view::render(&show_view::Show {
        locale: &locale,
        forwarded_explanation: !reporter.is_local() && !target.is_local(),
        header_card: &header_card,
        header_details: &header_details,
        reason_selector: &reason_selector,
        comment: comment_html.as_deref(),
        assets: &state.web.assets,
        statuses_open: !report.status_ids.is_empty(),
        statuses_count: report.status_ids.len() as i64,
        statuses,
        collections_open: !collection_ids.is_empty(),
        collections_count: collection_ids.len() as i64,
        collections,
        actions: actions_html.as_deref(),
        actions_description_key: if target.is_local() {
            "admin.reports.actions_description_html"
        } else {
            "admin.reports.actions_description_remote_html"
        },
        action_logs: logs.as_deref(),
        report_notes: &notes,
        note_form: &note_form_html,
    });

    let title = show_view::page_title(&locale, report.id);
    let resolve_path = if unresolved {
        format!("/admin/reports/{}/resolve", report.id)
    } else {
        format!("/admin/reports/{}/reopen", report.id)
    };
    let actions_heading = show_view::heading_actions(&locale, unresolved, &resolve_path);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions_heading),
            body: &body,
            current_path: report_path(report.id),
        },
    )
    .await
}

async fn report_header_card(
    state: &AppState,
    locale: &str,
    target: &crate::models::account::AccountRow,
    autoplay: bool,
) -> AppResult<String> {
    use crate::app::views::admin::reports::header_card;

    let emojis = crate::app::helpers::accounts_helper::account_custom_emojis(state, target).await?;
    let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
        target, &emojis, autoplay,
    );
    let bio_html = if is_blank(&target.note) {
        None
    } else {
        Some(
            crate::app::helpers::accounts_helper::account_bio_html(
                state, target, &emojis, autoplay,
            )
            .await?,
        )
    };

    let stats: (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(statuses_count, 0), COALESCE(followers_count, 0), \
         COALESCE(following_count, 0) FROM account_stats WHERE account_id = $1",
    )
    .bind(target.id)
    .fetch_optional(state.reading())
    .await?
    .unwrap_or((0, 0, 0));

    let strikes: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM account_warnings WHERE target_account_id = $1")
            .bind(target.id)
            .fetch_one(state.reading())
            .await?;

    let last_active: Option<chrono::NaiveDateTime> =
        sqlx::query_scalar("SELECT current_sign_in_at FROM users WHERE account_id = $1")
            .bind(target.id)
            .fetch_optional(state.reading())
            .await?
            .flatten();

    let friendly = |value: i64| {
        crate::app::helpers::application_helper::friendly_number_to_human(value.max(0), locale)
            .unwrap_or_else(|| value.max(0).to_string())
    };
    let joined = target.created_at;
    let joined_label = crate::vendor::ruby_datetime::localized_short_date(joined.date(), locale);
    let last_active_parts = last_active.map(|at| {
        (
            crate::vendor::ruby_datetime::naive_time_iso8601(at),
            crate::vendor::ruby_datetime::localized_datetime(at, locale),
            crate::vendor::ruby_datetime::localized_short_date(at.date(), locale),
        )
    });

    Ok(header_card::render(&header_card::HeaderCard {
        locale,
        suspended: target.suspended_at.is_some(),
        suspension_origin_local: target.suspension_origin
            == Some(crate::models::account::SuspensionOrigin::Local.as_i32()),
        header_url: &target.header_original_url(&state.runtime.renderer.paperclip),
        avatar_url: &target.avatar_original_url(&state.runtime.renderer.paperclip),
        display_name_html: &display_name,
        acct: &target.pretty_acct(),
        locked: target.locked,
        bio_html: bio_html.as_deref(),
        statuses_count: stats.0,
        followers_count: stats.1,
        following_count: stats.2,
        friendly_statuses_count: &friendly(stats.0),
        friendly_followers_count: &friendly(stats.1),
        friendly_following_count: &friendly(stats.2),
        account_path: &crate::config::Routes::admin_account_path(target.id),
        joined_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(joined),
        joined_label: &joined_label,
        last_active: last_active_parts
            .as_ref()
            .map(|(iso, title, label)| (iso.as_str(), title.as_str(), label.as_str())),
        previous_strikes_count: strikes,
        assets: &state.web.assets,
    }))
}

async fn report_header_details(
    state: &AppState,
    locale: &str,
    report: &Report,
    reporter: &crate::models::account::AccountRow,
) -> AppResult<String> {
    let hosts = state.hosts();

    let reporter_link = if reporter.is_instance_actor() || !reporter.is_local() {
        None
    } else {
        crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
            state.reading(),
            Some(reporter),
            None,
            &state.runtime.renderer.paperclip,
        )
        .await?
    };
    let reporter_view = match &reporter_link {
        Some(link) => header_details::Reporter::Local { link },
        None if reporter.is_instance_actor() => header_details::Reporter::InstanceActor {
            hostname: &hosts.web_domain,
        },
        None => header_details::Reporter::Remote {
            domain: reporter.domain.as_deref().unwrap_or_default(),
        },
    };

    let application_name: Option<String> = match report.application_id {
        Some(application_id) => {
            sqlx::query_scalar("SELECT name FROM oauth_applications WHERE id = $1")
                .bind(application_id)
                .fetch_optional(state.reading())
                .await?
        }
        None => None,
    };

    let assigned_link = match report.assigned_account_id {
        Some(assigned_id) => {
            let assigned = crate::models::account::find(state.reading(), assigned_id).await?;
            crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                state.reading(),
                Some(&assigned),
                None,
                &state.runtime.renderer.paperclip,
            )
            .await?
        }
        None => None,
    };
    let action_link = crate::vendor::action_view::link_to(
        Some(&crate::vendor::action_view::Content::text(t(
            locale,
            if report.assigned_account_id.is_some() {
                "admin.reports.unassign"
            } else {
                "admin.reports.assign_to_self"
            },
        ))),
        &format!(
            "/admin/reports/{}/{}",
            report.id,
            if report.assigned_account_id.is_some() {
                "unassign"
            } else {
                "assign_to_self"
            }
        ),
        &[(
            "method".to_owned(),
            crate::vendor::action_view::AttrValue::str("post"),
        )],
    );

    let action_taken_link = match report.action_taken_by_account_id {
        Some(actor_id) => {
            let actor = crate::models::account::find(state.reading(), actor_id).await?;
            crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                state.reading(),
                Some(&actor),
                None,
                &state.runtime.renderer.paperclip,
            )
            .await?
        }
        None => None,
    };

    let assignment = match &action_taken_link {
        Some(link) => header_details::Assignment::ActionTakenBy { link },
        None => header_details::Assignment::Assigned {
            link: assigned_link.as_deref(),
            action: Some(&action_link),
        },
    };

    Ok(header_details::render(&header_details::HeaderDetails {
        locale,
        created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(report.created_at),
        reporter: reporter_view,
        application_name: application_name.as_deref(),
        action_taken: report.is_action_taken(),
        forwarded: (!reporter.is_local()).then(|| report.forwarded.unwrap_or(false)),
        assignment,
    }))
}

async fn report_comment(
    state: &AppState,
    locale: &str,
    report: &Report,
    reporter: &crate::models::account::AccountRow,
) -> AppResult<String> {
    use crate::app::views::admin::reports::comment;

    let hosts = state.hosts();
    let path = crate::config::Routes::admin_account_path(reporter.id);
    let author = if reporter.is_instance_actor() {
        comment::Author::InstanceActor {
            hostname: &hosts.web_domain,
        }
    } else if reporter.is_local() {
        comment::Author::Local {
            username: &reporter.username,
            path: &path,
        }
    } else {
        comment::Author::Remote {
            domain: reporter.domain.as_deref().unwrap_or_default(),
            path: &path,
        }
    };

    let content = crate::app::lib::text_formatter::simple_format(
        &crate::vendor::action_view::escape_once_html(&report.comment),
    );

    Ok(comment::render(&comment::Comment {
        locale,
        author,
        avatar_url: &reporter.avatar_original_url(&state.runtime.renderer.paperclip),
        created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(report.created_at),
        created_at_title: &crate::vendor::ruby_datetime::localized_datetime(
            report.created_at,
            locale,
        ),
        created_at_label: &crate::vendor::ruby_datetime::localized_short_date(
            report.created_at.date(),
            locale,
        ),
        content_html: &content,
    }))
}

/// `@report.history`, rendered with the `admin/action_logs/_action_log` partial.
async fn report_action_logs(
    state: &AppState,
    locale: &str,
    routes: &crate::config::routes::Routes,
    report: &Report,
) -> AppResult<Option<String>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM admin_action_logs \
         WHERE (target_type = 'Report' AND target_id = $1) \
            OR (target_type = 'Account' AND target_id = $2) \
            OR (target_type = 'Status' AND target_id = ANY($3)) \
            OR (target_type = 'AccountWarning' \
                AND target_id IN (SELECT id FROM account_warnings WHERE report_id = $1)) \
         ORDER BY id DESC",
    )
    .bind(report.id)
    .bind(report.target_account_id)
    .bind(&report.status_ids)
    .fetch_all(state.reading())
    .await?;

    if ids.is_empty() {
        return Ok(None);
    }
    let items = crate::app::controllers::admin::action_logs_controller::render_items(
        state, locale, routes, &ids,
    )
    .await?;
    Ok(Some(items.concat()))
}

async fn report_notes_html(state: &AppState, locale: &str, report: &Report) -> AppResult<String> {
    let rows: Vec<(i64, i64, String, chrono::NaiveDateTime)> = sqlx::query_as(
        "SELECT id, account_id, content, created_at FROM report_notes \
         WHERE report_id = $1 ORDER BY id",
    )
    .bind(report.id)
    .fetch_all(state.reading())
    .await?;

    let author_ids: Vec<i64> = rows.iter().map(|row| row.1).collect();
    let authors = crate::models::account::find_many(state.reading(), &author_ids).await?;
    let mut html = String::new();
    for ((id, account_id, content, created_at), author) in rows.iter().zip(authors) {
        let delete_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "delete",
            t(locale, "admin.reports.notes.delete"),
            &format!("/admin/report_notes/{id}"),
            &[("method", "delete")],
        );
        let formatted = crate::app::lib::text_formatter::simple_format(
            &crate::vendor::action_view::escape_once_html(content),
        );
        html.push_str(
            &crate::app::views::admin::report_notes::report_note::render(
                &crate::app::views::admin::report_notes::report_note::ReportNote {
                    dom_id: &crate::app::views::admin::report_notes::report_note::dom_id(
                        crate::app::views::admin::report_notes::report_note::Kind::ReportNote,
                        *id,
                    ),
                    avatar_url: &author.avatar_original_url(&state.runtime.renderer.paperclip),
                    account_username: &author.username,
                    account_path: &crate::config::Routes::admin_account_path(*account_id),
                    created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(
                        *created_at,
                    ),
                    created_at_title: &crate::vendor::ruby_datetime::localized_datetime(
                        *created_at,
                        locale,
                    ),
                    created_at_date: &crate::vendor::ruby_datetime::localized_short_date(
                        created_at.date(),
                        locale,
                    ),
                    content_html: &formatted,
                    delete_link: &delete_link,
                },
            ),
        );
    }
    Ok(html)
}
