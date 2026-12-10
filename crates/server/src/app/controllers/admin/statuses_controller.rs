use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::actor;
use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::admin::status_card::{self, status_path};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::shared::status_batch_row;
use crate::app::views::admin::status_edits::status_edit;
use crate::app::views::admin::statuses::{index as index_view, show as show_view};
use crate::app::views::admin::statuses::{BATCH_OBJECT_NAME, FILTER_KEYS};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PER_PAGE: i64 = 20;

pub fn statuses_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/statuses")
}

pub fn batch_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/statuses/batch")
}

pub fn report_path(report_id: i64) -> String {
    format!("/admin/reports/{report_id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/accounts/{account_id}/statuses", get(index))
        .route("/admin/accounts/{account_id}/statuses/{id}", get(show))
        .route("/admin/accounts/{account_id}/statuses/batch", post(batch))
}

pub async fn is_reported(state: &AppState, account_id: i64, status_id: i64) -> AppResult<bool> {
    let reported: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM reports \
         WHERE target_account_id = $1 AND action_taken_at IS NULL AND $2 = ANY(status_ids))",
    )
    .bind(account_id)
    .bind(status_id)
    .fetch_one(state.reading())
    .await?;
    if reported {
        return Ok(true);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_warnings \
         WHERE target_account_id = $1 AND $2 = ANY(status_ids))",
    )
    .bind(account_id)
    .bind(status_id.to_string())
    .fetch_one(state.reading())
    .await?)
}

async fn viewable_through_normal_policy(
    state: &AppState,
    web: &Web,
    status: &crate::models::status::StatusRow,
) -> AppResult<bool> {
    let viewer = web.current.as_ref().map(|current| current.user.account_id);
    let facts =
        crate::policies::status_policy::StatusPolicyFacts::load(state.reading(), status.id, viewer)
            .await?;
    Ok(facts.show())
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::admin_status::index)?;
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, account_id, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(String, String)>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_show(&state, &mut web, account_id, id, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn batch(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let current_account_id = authorize(&web, crate::policies::admin_status::index)?;
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();

        let report_id = params
            .get("report_id")
            .and_then(|value| value.as_str().map(crate::vendor::ruby_coerce::to_i))
            .or_else(|| {
                query
                    .get("report_id")
                    .map(|value| crate::vendor::ruby_coerce::to_i(value))
            })
            .filter(|value| *value > 0);

        let action = if params.get("report").is_some() {
            Some("report")
        } else if params.get("remove_from_report").is_some() {
            Some("remove_from_report")
        } else {
            None
        };

        let missing = params.require(BATCH_OBJECT_NAME).is_err();
        let status_ids: Vec<i64> = if missing {
            Vec::new()
        } else {
            params
                .dig(&[BATCH_OBJECT_NAME, "status_ids"])
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(crate::vendor::action_controller::to_param_string)
                        .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                        .collect()
                })
                .unwrap_or_default()
        };

        if missing {
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.statuses.no_status_selected").to_owned()),
            );
        } else if let Some(action) = action {
            crate::models::admin_status_batch_action::process_action(
                state.writing(),
                action,
                current_account_id,
                report_id,
                &status_ids,
            )
            .await?;
        }

        let redirect = match report_id {
            Some(id) => report_path(id),
            None => {
                let carried: Vec<(&str, Option<String>)> = ["media", "page"]
                    .iter()
                    .filter_map(|key| query.get(*key).map(|value| (*key, Some(value.clone()))))
                    .collect();
                crate::config::routes::with_query(&statuses_path(account_id), &carried)
            }
        };
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    finish_response(&mut web, result)
}

fn card_options<'a>(
    locale: &'a str,
    current_path: Option<&'a str>,
    autoplay: bool,
) -> status_card::Options<'a> {
    status_card::Options {
        locale,
        can_show: true,
        current_path,
        autoplay,
        viewer_account_id: None,
    }
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), account_id).await?;

    let mut params: Vec<(String, String)> = query
        .iter()
        .filter(|(key, _)| FILTER_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    params.sort_by(|left, right| left.0.cmp(&right.0));

    let ids =
        crate::models::record_filters::admin_status::execute(state.reading(), account_id, &params)
            .await
            .map_err(|error| match error {
                crate::models::record_filters::FilterExecutionError::Database(error) => {
                    AppError::Db(error)
                }
                other => AppError::InvalidParameter(other.to_string()),
            })?;

    let number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = ids.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(number, PER_PAGE) as usize;

    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?
    .preferred;
    let options = card_options(&locale, None, autoplay);

    let mut rows = String::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let card = status_card::render_status(state, &options, *id, false).await?;
        rows.push_str(&status_batch_row::render(
            &status_batch_row::StatusBatchRow {
                object_name: BATCH_OBJECT_NAME,
                id: *id,
                status: &card,
            },
        ));
    }

    let report_id = query.get("report_id").map(String::as_str);
    let back_path = match report_id {
        Some(value) => report_path(crate::vendor::ruby_coerce::to_i(value)),
        None => crate::config::Routes::admin_account_path(account_id),
    };

    let filter_links = {
        use crate::app::helpers::admin_helpers::filter_helper::{
            filter_link_to, ParamValue, Params,
        };

        let mut current: Params = Params::new();
        for (key, value) in query {
            current.insert(key.clone(), Some(ParamValue::One(value.clone())));
        }
        let path = statuses_path(account_id);
        let all: Params = [("media".to_owned(), None), ("id".to_owned(), None)]
            .into_iter()
            .collect();
        let with_media: Params = [("media".to_owned(), Some(ParamValue::One("true".to_owned())))]
            .into_iter()
            .collect();
        (
            filter_link_to(t(&locale, "generic.all"), &path, &current, &all, None),
            filter_link_to(
                t(&locale, "admin.statuses.with_media"),
                &path,
                &current,
                &with_media,
                None,
            ),
        )
    };

    let carried: Vec<(String, String)> = FILTER_KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .filter(|value| !value.is_empty())
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let statuses_url = statuses_path(account_id);
    let pagination = page::paginate(state, &locale, number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = carried
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(&statuses_url, &pairs)
    });

    let token = web.csrf_token();
    let body = index_view::render(&index_view::Index {
        locale: &locale,
        all_link: &filter_links.0,
        media_link: &filter_links.1,
        back_path: &back_path,
        report_id,
        batch_path: &batch_path(account_id),
        authenticity_token: Some(&token),
        page: &query.get("page").cloned().unwrap_or_else(|| "1".to_owned()),
        carried: &carried,
        assets: &state.web.assets,
        rows: &rows,
        empty: ids.is_empty(),
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale, &account.pretty_acct());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: statuses_path(account_id),
        },
    )
    .await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), account_id).await?;
    let record = crate::models::status::StatusRow::find(state.reading(), id).await?;
    if record.account_id != account_id {
        return Err(AppError::NotFound);
    }

    let actor = actor(web)?;
    let eligible = record.is_distributable()
        || is_reported(state, account_id, id).await?
        || viewable_through_normal_policy(state, web, &record).await?;
    let policy_record = crate::policies::Record {
        distributable: record.is_distributable(),
        reported: eligible,
        viewable_through_normal_policy: eligible,
        ..Default::default()
    };
    if !crate::policies::admin_status::show(&actor, &policy_record) {
        return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
    }

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let own_path = status_path(account_id, id);
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?
    .preferred;
    let options = card_options(&locale, Some(&own_path), autoplay);
    let card = status_card::render_status(state, &options, id, false).await?;

    let account_link =
        crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
            state.reading(),
            Some(&account),
            None,
            &state.runtime.renderer.paperclip,
        )
        .await?
        .unwrap_or_default();

    let reply_link = if record.reply && record.in_reply_to_id.is_some() {
        let target = match record.in_reply_to_account_id {
            Some(target_id) => {
                Some(crate::models::account::find(state.reading(), target_id).await?)
            }
            None => None,
        };
        let thread = match record.in_reply_to_id {
            Some(thread_id) => {
                crate::models::status::StatusRow::find_by_id(state.reading(), thread_id).await?
            }
            None => None,
        };
        let path = thread
            .as_ref()
            .map(|row| status_path(row.account_id, row.id));
        crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
            state.reading(),
            target.as_ref(),
            path.as_deref(),
            &state.runtime.renderer.paperclip,
        )
        .await?
    } else {
        None
    };

    let application_name = match record.application_id {
        Some(app_id) => {
            sqlx::query_scalar::<_, String>("SELECT name FROM oauth_applications WHERE id = $1")
                .bind(app_id)
                .fetch_optional(state.reading())
                .await?
        }
        None => None,
    };

    let language_name = crate::app::helpers::languages_helper::standard_locale_name(
        record.language.as_deref(),
        t(&locale, "generic.none"),
    );
    let visibility = crate::models::status::Visibility::from_i32(record.visibility)
        .unwrap_or(crate::models::status::Visibility::Public);
    let visibility_name = t(
        &locale,
        &format!("statuses.visibilities.{}", visibility.name()),
    );

    let trend =
        crate::models::status_trend::StatusTrend::find_by_status(state.reading(), id).await?;
    let requires_review = record.trendable.is_none() && account.reviewed_at.is_none();
    let score = trend
        .as_ref()
        .map(|trend| crate::vendor::psych::ruby_float_to_s(trend.score));
    let trend_view = trend.as_ref().map(|trend| {
        if trend.allowed {
            show_view::Trend::Allowed {
                score: score.as_deref().unwrap_or_default(),
                rank: i64::from(trend.rank),
            }
        } else if requires_review {
            show_view::Trend::PendingReview
        } else {
            show_view::Trend::NotAllowed
        }
    });

    let stats = crate::models::status_stat::StatusStat::find_by_status(state.reading(), id).await?;
    let friendly = |count: i64| {
        crate::app::helpers::application_helper::friendly_number_to_human(count, &locale)
            .unwrap_or_else(|| count.to_string())
    };
    let reblogs = friendly(stats.as_ref().map(|stat| stat.reblogs_count()).unwrap_or(0));
    let quotes = friendly(stats.as_ref().map(|stat| stat.quotes_count()).unwrap_or(0));
    let favourites = friendly(
        stats
            .as_ref()
            .map(|stat| stat.favourites_count())
            .unwrap_or(0),
    );

    let edit_rows = crate::models::status_edit::StatusEdit::ordered(state.reading(), id).await?;
    let mut edits = String::new();
    for (index, edit) in edit_rows.iter().enumerate() {
        let content = status_card::render_status_edit(state, &options, edit).await?;
        edits.push_str(&status_edit::render(&status_edit::StatusEdit {
            locale: &locale,
            first: index == 0,
            created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(edit.created_at),
            created_at_label: &crate::vendor::ruby_datetime::localized_datetime(
                edit.created_at,
                &locale,
            ),
            content: &content,
            sensitive: edit.sensitive.unwrap_or(false),
            assets: &state.web.assets,
        }));
    }

    let public_url = crate::app::lib::activitypub_tag_manager::Uris::new(routes.clone())
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
            crate::app::lib::inline_renderer::status_ref(&record, &account, None),
        ))
        .unwrap_or_default();

    let token = web.csrf_token();
    let heading_actions = show_view::heading_actions(&show_view::HeadingActions {
        locale: &locale,
        batch_path: &batch_path(account_id),
        authenticity_token: Some(&token),
        status_id: id,
        assets: &state.web.assets,
        public_url: &public_url,
    });

    let body = show_view::render(&show_view::Show {
        locale: &locale,
        account_link: &account_link,
        reply_link: reply_link.as_deref(),
        application_name: application_name.as_deref().unwrap_or(""),
        language_name: &language_name,
        visibility_name,
        trend: trend_view,
        reblogs_count: &reblogs,
        quotes_count: &quotes,
        favourites_count: &favourites,
        status: &card,
        edits: &edits,
        has_edits: !edit_rows.is_empty(),
    });
    let title = show_view::page_title(&locale, &account.pretty_acct());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&heading_actions),
            body: &body,
            current_path: own_path,
        },
    )
    .await
}
