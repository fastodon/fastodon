use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::statuses_controller::report_path;
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::collections::{
    index as index_view, show as show_view, BATCH_OBJECT_NAME,
};
use crate::app::views::admin::shared::{collection as collection_view, collection_batch_row};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PER_PAGE: i64 = 20;

pub fn collections_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/collections")
}

pub fn collection_path(account_id: i64, id: i64) -> String {
    format!("/admin/accounts/{account_id}/collections/{id}")
}

pub fn batch_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/collections/batch")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/accounts/{account_id}/collections", get(index))
        .route("/admin/accounts/{account_id}/collections/{id}", get(show))
        .route(
            "/admin/accounts/{account_id}/collections/batch",
            post(batch),
        )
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
        authorize(&web, crate::policies::admin_collection::index)?;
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
        render_show(
            &state,
            &mut web,
            account_id,
            id,
            query.get("autoplay").map(String::as_str),
        )
        .await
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
        let current_account_id = authorize(&web, crate::policies::admin_collection::index)?;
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
        let collection_ids: Vec<i64> = if missing {
            Vec::new()
        } else {
            params
                .dig(&[BATCH_OBJECT_NAME, "collection_ids"])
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
                Value::String(t(&locale, "admin.collections.no_collection_selected").to_owned()),
            );
        } else if let Some(action) = action {
            crate::models::admin_collection_batch_action::process_action(
                state.writing(),
                action,
                current_account_id,
                report_id,
                Some(&collection_ids),
            )
            .await?;
        }

        let redirect = match report_id {
            Some(id) => report_path(id),
            None => {
                let page = query.get("page").cloned();
                crate::config::routes::with_query(&collections_path(account_id), &[("page", page)])
            }
        };
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    finish_response(&mut web, result)
}

async fn accepted_item_count(state: &AppState, collection_id: i64) -> AppResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM collection_items WHERE collection_id = $1 AND state = 1",
    )
    .bind(collection_id)
    .fetch_one(state.reading())
    .await?)
}

async fn accepted_item_account_ids(state: &AppState, collection_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT account_id FROM collection_items \
         WHERE collection_id = $1 AND state = 1 ORDER BY id",
    )
    .bind(collection_id)
    .fetch_all(state.reading())
    .await?)
}

pub async fn collection_html(
    state: &AppState,
    locale: &str,
    record: &crate::models::collection::Collection,
    current_path: Option<&str>,
    can_show: bool,
) -> AppResult<String> {
    let tag = match record.tag_id {
        Some(tag_id) => {
            let name: Option<String> = sqlx::query_scalar("SELECT name FROM tags WHERE id = $1")
                .bind(tag_id)
                .fetch_optional(state.reading())
                .await?;
            name.map(|name| (format!("/admin/tags/{tag_id}"), format!("#{name}")))
        }
        None => None,
    };

    let admin_path = collection_path(record.account_id, record.id);
    let public_path = format!("/collections/{}", record.id);

    Ok(collection_view::render(&collection_view::Collection {
        locale,
        tag: tag.as_ref().map(|(path, name)| collection_view::Tag {
            admin_path: path,
            formatted_name: name,
        }),
        name: &record.name,
        description: record.description.as_deref().unwrap_or(""),
        can_show,
        current_page: current_path == Some(admin_path.as_str()),
        admin_path: &admin_path,
        created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(record.created_at),
        created_at_label: &crate::vendor::ruby_datetime::localized_datetime(
            record.created_at,
            locale,
        ),
        sensitive: record.sensitive,
        accepted_items_count: accepted_item_count(state, record.id).await?,
        public_path: &public_path,
        assets: &state.web.assets,
    }))
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), account_id).await?;
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM collections WHERE account_id = $1 ORDER BY id DESC")
            .bind(account_id)
            .fetch_all(state.reading())
            .await?;

    let number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = ids.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(number, PER_PAGE) as usize;

    let mut rows = String::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let record = crate::models::collection::Collection::find(state.reading(), *id).await?;
        let html = collection_html(state, &locale, &record, None, true).await?;
        rows.push_str(&collection_batch_row::render(
            &collection_batch_row::CollectionBatchRow {
                object_name: BATCH_OBJECT_NAME,
                id: *id,
                collection: &html,
            },
        ));
    }

    let report_id = query.get("report_id").map(String::as_str);
    let back_path = match report_id {
        Some(value) => report_path(crate::vendor::ruby_coerce::to_i(value)),
        None => crate::config::Routes::admin_account_path(account_id),
    };

    let all_link = {
        use crate::app::helpers::admin_helpers::filter_helper::{
            filter_link_to, ParamValue, Params,
        };

        let mut current: Params = Params::new();
        for (key, value) in query {
            current.insert(key.clone(), Some(ParamValue::One(value.clone())));
        }
        let more: Params = [("id".to_owned(), None)].into_iter().collect();
        filter_link_to(
            t(&locale, "generic.all"),
            &collections_path(account_id),
            &current,
            &more,
            None,
        )
    };

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let path = collections_path(account_id);
    let pagination = page::paginate(state, &locale, number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = Vec::new();
        if let Some(value) = report_id {
            pairs.push(("report_id", Some(value.to_owned())));
        }
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(&path, &pairs)
    });

    let token = web.csrf_token();
    let body = index_view::render(&index_view::Index {
        locale: &locale,
        all_link: &all_link,
        back_path: &back_path,
        report_id,
        batch_path: &batch_path(account_id),
        authenticity_token: Some(&token),
        page: &query.get("page").cloned().unwrap_or_else(|| "1".to_owned()),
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
            current_path: collections_path(account_id),
        },
    )
    .await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    id: i64,
    autoplay_param: Option<&str>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), account_id).await?;
    let record = crate::models::collection::Collection::find(state.reading(), id).await?;
    if record.account_id != account_id {
        return Err(AppError::NotFound);
    }
    authorize(web, crate::policies::admin_collection::show)?;

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let own_path = collection_path(account_id, id);

    let collection = collection_html(state, &locale, &record, Some(&own_path), true).await?;

    let now = chrono::Utc::now().naive_utc();
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        autoplay_param,
    )
    .await?;
    let account_ids = accepted_item_account_ids(state, id).await?;
    let mut accounts = String::new();
    for member_id in &account_ids {
        let row = crate::app::controllers::admin::account_row::load(
            state, &locale, &routes, *member_id, "", now, autoplay,
        )
        .await?;
        accounts.push_str(&row.render(&locale, false));
    }

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );

    let body = show_view::render(&show_view::Show {
        locale: &locale,
        collection: &collection,
        accounts: &accounts,
        empty: account_ids.is_empty(),
        nothing_here: &nothing_here,
    });
    let heading_actions = show_view::heading_actions(&locale, &format!("/collections/{id}"));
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
