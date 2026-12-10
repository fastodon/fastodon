use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use std::collections::HashMap;

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::disputes::base_controller::{begin, finish_page};
use crate::app::controllers::filters_controller::edit_path;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::filters::statuses::index::{self as index_view, Index};
use crate::app::views::filters::statuses::status_filter::{self as row_view, Media, StatusFilter};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::custom_filter::FilterRecord;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PER_PAGE: i64 = 20;

pub const FILTER_KEYS: [&str; 2] = ["media", "report_id"];

pub fn statuses_path(filter_id: i64) -> String {
    format!("/filters/{filter_id}/statuses")
}

pub fn batch_path(filter_id: i64) -> String {
    format!("/filters/{filter_id}/statuses/batch")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/filters/{filter_id}/statuses", get(index))
        .route("/filters/{filter_id}/statuses/batch", post(batch))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(filter_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let filter_id = match filter_id.parse::<i64>() {
        Ok(filter_id) => filter_id,
        Err(_) => return web.halt(AppError::NotFound),
    };
    let query = match Parameters::query_strings(raw.as_deref()) {
        Ok(query) => query,
        Err(error) => return web.halt(error),
    };
    let rendered = render_index(&state, &mut web, filter_id, &query).await;
    finish_page(&mut web, rendered)
}

pub async fn batch(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(filter_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let filter_id = filter_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;

        let record =
            FilterRecord::find_for_account(state.writing(), current.user.account_id, filter_id)
                .await?;

        let ids: Vec<i64> = params
            .dig(&["form_status_filter_batch_action", "status_filter_ids"])
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(crate::vendor::action_controller::to_param_string)
            .filter_map(|value| value.parse().ok())
            .collect();

        let removing = params.get("remove").is_some();

        if ids.is_empty() {
            let locale = web.locale();
            web.flash.set(
                crate::support::action_dispatch::flash::ALERT,
                serde_json::Value::String(
                    t(&locale, "admin.statuses.no_status_selected").to_owned(),
                ),
            );
        } else if removing {
            let mut redis = state.redis.clone();
            for id in ids {
                let found = record.statuses.iter().find(|row| row.id == id);
                if let Some(row) = found {
                    crate::models::custom_filter_status::CustomFilterStatus::find_for_account(
                        state.writing(),
                        current.user.account_id,
                        row.id,
                    )
                    .await?
                    .destroy(state.writing(), &mut redis)
                    .await?;
                }
            }
        }

        let path = edit_path(filter_id);
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    filter_id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let record =
        FilterRecord::find_for_account(state.reading(), current.user.account_id, filter_id).await?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));

    let total = record.statuses.len() as i64;
    let total_pages = ((total + PER_PAGE - 1) / PER_PAGE).max(1);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;
    let window: Vec<&crate::models::custom_filter::FilterStatus> = record
        .statuses
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .collect();

    let renderer = &state.runtime.renderer;

    let mut rows = Vec::with_capacity(window.len());
    for entry in &window {
        let Some(status) =
            crate::models::status::StatusRow::find_by_id(state.reading(), entry.status_id).await?
        else {
            continue;
        };
        let status = match status.reblog_of_id {
            Some(reblog_id) => {
                crate::models::status::StatusRow::find_by_id(state.reading(), reblog_id)
                    .await?
                    .unwrap_or(status)
            }
            None => status,
        };
        let author = crate::models::account::find(state.reading(), status.account_id).await?;

        let mut redis = state.redis.clone();
        let content = crate::app::lib::inline_renderer::format_status_content(
            state.reading(),
            &mut redis,
            renderer,
            &status,
        )
        .await?;

        let media: Vec<(String, String)> = sqlx::query_as(
            "SELECT COALESCE(description, ''), COALESCE(file_file_name, '') \
             FROM media_attachments WHERE status_id = $1 ORDER BY id",
        )
        .bind(status.id)
        .fetch_all(state.reading())
        .await?;

        let account_url = renderer
            .ctx
            .uris
            .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&author),
            ))
            .unwrap_or_default();
        let status_url = renderer
            .ctx
            .uris
            .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
                crate::app::lib::inline_renderer::status_ref(&status, &author, None),
            ))
            .unwrap_or_default();

        let visibility = crate::models::status::Visibility::from_i32(status.visibility)
            .unwrap_or(crate::models::status::Visibility::Public);

        rows.push(Row {
            id: entry.id,
            spoiler_text: status.spoiler_text.clone(),
            content,
            media,
            account_url,
            account_acct: author.decision(false).pretty_acct(),
            avatar_url: author.avatar_original_url(&state.runtime.renderer.paperclip),
            status_url,
            created_at: status.created_at,
            edited_at: status.edited_at,
            visibility,
            sensitive: status.sensitive,
        });
    }

    let media_views: Vec<Vec<Media<'_>>> = rows
        .iter()
        .map(|row| {
            row.media
                .iter()
                .map(|(description, file_name)| Media {
                    description,
                    file_name,
                })
                .collect()
        })
        .collect();

    let rendered: Vec<String> = rows
        .iter()
        .zip(media_views.iter())
        .map(|(row, media)| {
            row_view::render(&StatusFilter {
                locale: &locale,
                id: row.id,
                spoiler_text: &row.spoiler_text,
                content: &row.content,
                media,
                account_url: &row.account_url,
                account_acct: &row.account_acct,
                avatar_url: &row.avatar_url,
                status_url: &row.status_url,
                created_at: row.created_at,
                edited_at: row.edited_at,
                visibility: row.visibility,
                sensitive: row.sensitive,
                assets: &state.web.assets,
            })
        })
        .collect();

    let extra_params: Vec<(String, String)> = FILTER_KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .filter(|value| !is_blank(value))
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();

    let paginator = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut params: Vec<(&str, Option<String>)> = extra_params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            params.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(&statuses_path(filter_id), &params)
    });

    let nothing = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );

    let body = index_view::render(&Index {
        locale: &locale,
        edit_path: &edit_path(filter_id),
        batch_path: &batch_path(filter_id),
        page: &page_number.to_string(),
        extra_params: &extra_params,
        rows: &rendered,
        nothing_here: &nothing,
        paginator: &paginator,
        assets: &state.web.assets,
    });
    let title = index_view::page_title(&locale, &record.filter.phrase);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: statuses_path(filter_id),
        },
    )
    .await
}

struct Row {
    id: i64,
    spoiler_text: String,
    content: String,
    media: Vec<(String, String)>,
    account_url: String,
    account_acct: String,
    avatar_url: String,
    status_url: String,
    created_at: chrono::NaiveDateTime,
    edited_at: Option<chrono::NaiveDateTime>,
    visibility: crate::models::status::Visibility,
    sensitive: bool,
}
