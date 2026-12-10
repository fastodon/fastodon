use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::tags::index::{self as index_view, Index};
use crate::app::views::admin::tags::show::{self as show_view, Show};
use crate::app::views::admin::tags::tag::{self as item_view, Tag as TagItem};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::tag::TagRow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const TAGS_PATH: &str = "/admin/tags";

pub const PER_PAGE: i64 = 20;

pub const PERIOD_DAYS: i64 = 6;

pub fn tag_path(id: i64) -> String {
    format!("/admin/tags/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/tags", get(index))
        .route("/admin/tags/{id}", get(show).patch(update).put(update))
}

struct Fields {
    display_name: Option<String>,
    usable: bool,
    trendable: bool,
    listable: bool,
}

impl Fields {
    fn from_record(record: &TagRow) -> Self {
        Self {
            display_name: record.display_name.clone(),
            usable: record.usable.unwrap_or(true),
            trendable: record.trendable.unwrap_or(false),
            listable: record.listable.unwrap_or(true),
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("tag")?;
        let field = |name: &str| {
            params
                .dig(&["tag", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        Ok(Self {
            display_name: field("display_name"),
            usable: crate::vendor::active_model::truthy(field("usable").as_deref()),
            trendable: crate::vendor::active_model::truthy(field("trendable").as_deref()),
            listable: crate::vendor::active_model::truthy(field("listable").as_deref()),
        })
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
        authorize(&web, crate::policies::tag::index)?;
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = TagRow::find(state.reading(), id).await?;
        authorize(&web, crate::policies::tag::show)?;
        let fields = Fields::from_record(&record);
        render_show(&state, &mut web, &record, &fields, &[]).await
    }
    .await;
    finish_page(&mut web, result)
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let record = TagRow::find(state.writing(), id).await?;
        authorize(&web, crate::policies::tag::update)?;
        let fields = Fields::from_params(&params)?;
        let acting_account_id = current_user(&web)?.user.account_id;
        Ok(
            match record
                .update_review(
                    state.writing(),
                    Some(fields.display_name.clone()),
                    Some(Some(fields.listable)),
                    Some(Some(fields.trendable)),
                    Some(Some(fields.usable)),
                    chrono::Utc::now().naive_utc(),
                )
                .await
            {
                Ok(updated) => {
                    let mut changes = serde_json::Map::new();
                    for (key, before, after) in [
                        ("usable", record.usable, updated.usable),
                        ("trendable", record.trendable, updated.trendable),
                        ("listable", record.listable, updated.listable),
                    ] {
                        if before != after {
                            changes.insert(key.to_owned(), serde_json::json!(after));
                        }
                    }
                    let formatted_name = updated.formatted_name();
                    let logged = crate::models::admin_action_log::ActionLog::create_with_changes(
                        state.writing(),
                        crate::models::admin_action_log::NewActionLog {
                            account_id: acting_account_id,
                            action: "update".to_owned(),
                            target: crate::models::admin_action_log::LogTarget {
                                target_type: Some("Tag".to_owned()),
                                target_id: Some(updated.id),
                                human_identifier: Some(formatted_name),
                                route_param: None,
                                permalink: None,
                            },
                        },
                        Value::Object(changes),
                        "tags_format_1.0",
                    )
                    .await;
                    logged?;
                    let locale = web.locale();
                    web.flash.set(
                        "notice",
                        Value::String(t(&locale, "admin.tags.updated_msg").to_owned()),
                    );
                    finish_redirect(&mut web, &tag_path(updated.id))
                }
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered = render_show(&state, &mut web, &record, &fields, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

fn report_range(now: chrono::NaiveDate) -> (chrono::NaiveDate, chrono::NaiveDate) {
    let start = now - chrono::Duration::days(PERIOD_DAYS);
    (start, now)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let mut params: Vec<(String, String)> = crate::models::record_filters::admin_tag::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();
    if !params.iter().any(|(key, _)| key == "order") {
        params.push(("order".to_owned(), "newest".to_owned()));
    }

    let mut redis = state.redis.clone();
    let trendable_by_default = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;
    let ids = crate::models::record_filters::admin_tag::execute(
        state.reading(),
        &params,
        trendable_by_default,
    )
    .await
    .map_err(|error| match error {
        crate::models::record_filters::FilterExecutionError::Database(error) => AppError::Db(error),
        other => AppError::InvalidParameter(other.to_string()),
    })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let mut items = Vec::new();
    let page_ids: Vec<i64> = ids
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .copied()
        .collect();
    for record in TagRow::find_many(state.reading(), &page_ids).await? {
        items.push(item_view::render(&TagItem {
            locale: &locale,
            id: record.id,
            formatted_name: &record.formatted_name(),
            usable: record.usable.unwrap_or(true),
            trendable: record.trendable.unwrap_or(false),
            requires_review: crate::models::reviewable::requires_review(
                record.reviewed_at.map(|value| value.and_utc().timestamp()),
            ),
            requested_review: crate::models::reviewable::requested_review(
                record
                    .requested_review_at
                    .map(|value| value.and_utc().timestamp()),
            ),
            tag_path: &tag_path(record.id),
        }));
    }

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs nothing-here--no-toolbar"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(TAGS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        search_url: &format!("{}{TAGS_PATH}", routes.base()),
        reset_path: TAGS_PATH,
        status: query.get("status").map(String::as_str),
        order: query.get("order").map(String::as_str),
        name: query.get("name").map(String::as_str),
        items: &items,
        nothing_here: &nothing_here,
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
            current_path: TAGS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    record: &TagRow,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let dashboard = current.role.has(
        crate::models::user_role::Privilege::ViewDashboard,
        current.everyone_permissions,
    );

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let tag_url = routes.tag_url(&record.name);

    let (start, end) = report_range(chrono::Utc::now().date_naive());
    let date_range = crate::app::helpers::admin_helpers::dashboard_helper::date_range(
        start.and_hms_opt(0, 0, 0).unwrap_or_default(),
        end.and_hms_opt(0, 0, 0).unwrap_or_default(),
        &locale,
    );

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let field_errors = |attribute: &str| -> Vec<String> {
        if attribute == "display_name" {
            errors.to_vec()
        } else {
            Vec::new()
        }
    };

    let formatted_name = record.formatted_name();
    // `Admin::ActionLogFilter.new(target_tag: @tag.formatted_name).results.limit(5)`
    let log_params = vec![("target_tag".to_owned(), formatted_name.clone())];
    let log_ids =
        crate::models::record_filters::admin_action_log::execute(state.reading(), &log_params)
            .await
            .map_err(|error| match error {
                crate::models::record_filters::FilterExecutionError::Database(error) => {
                    AppError::Db(error)
                }
                other => AppError::InvalidParameter(other.to_string()),
            })?;
    let log_ids = log_ids.into_iter().take(5).collect::<Vec<_>>();
    let action_logs = crate::app::controllers::admin::action_logs_controller::render_items(
        state, &locale, &routes, &log_ids,
    )
    .await?;
    let action_logs_path = crate::config::routes::with_query(
        crate::app::controllers::admin::action_logs_controller::ACTION_LOGS_PATH,
        &[("target_tag", Some(formatted_name.clone()))],
    );

    let body = show_view::render(&Show {
        locale: &locale,
        tag_id: record.id,
        formatted_name: &formatted_name,
        display_name: fields.display_name.as_deref(),
        usable: fields.usable,
        trendable: fields.trendable,
        listable: fields.listable,
        tag_path: &tag_path(record.id),
        tag_url: &tag_url,
        start_at: &start.to_string(),
        end_at: &end.to_string(),
        dashboard,
        assets: &state.web.assets,
        url: &tag_path(record.id),
        authenticity_token: Some(&token),
        error_messages: &messages,
        errors: &field_errors,
        action_logs: &action_logs,
        action_logs_path: &action_logs_path,
    });
    let title = show_view::page_title(&formatted_name);
    let actions = show_view::heading_actions(&locale, dashboard, &date_range, &tag_url);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: TAGS_PATH.to_owned(),
        },
    )
    .await
}
