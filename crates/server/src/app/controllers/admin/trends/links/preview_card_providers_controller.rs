use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::trends::tags_controller::{
    action_from_button, carried, ids_from, ordered, redirect_with, review_links, slice,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::trends::links::preview_card_providers::{
    index as index_view, preview_card_provider as item_view, FILTER_KEYS,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::trends::preview_card_provider_batch::PreviewCardProviderBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PROVIDERS_PATH: &str = "/admin/trends/links/publishers";

pub const BATCH_PROVIDERS_PATH: &str = "/admin/trends/links/publishers/batch";

pub const LINKS_PATH: &str = "/admin/trends/links";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PROVIDERS_PATH, get(index))
        .route(BATCH_PROVIDERS_PATH, post(batch))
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
        authorize(&web, crate::policies::preview_card_provider::review)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn batch(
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
        let account_id = authorize(&web, crate::policies::preview_card_provider::review)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();
        let filters = slice(&ordered(&query), &FILTER_KEYS);
        let redirect = redirect_with(PROVIDERS_PATH, &filters);

        if params
            .require("trends_preview_card_provider_batch")
            .is_err()
        {
            web.flash.set(
                "alert",
                Value::String(
                    t(
                        &locale,
                        "admin.trends.links.publishers.no_publisher_selected",
                    )
                    .to_owned(),
                ),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }

        let form = PreviewCardProviderBatch {
            preview_card_provider_ids: ids_from(
                &params,
                "trends_preview_card_provider_batch",
                "preview_card_provider_ids",
            ),
            action: action_from_button(&params, &["approve", "reject"]),
            current_account_id: Some(account_id),
        };

        form.save(state.writing(), |_| Ok(())).await?;
        Ok(finish_redirect(&mut web, &redirect))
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
    let params = ordered(query);
    let filters = slice(&params, &FILTER_KEYS);

    let lookup: HashMap<String, String> = filters.iter().cloned().collect();
    let records =
        crate::models::trends::preview_card_provider_filter::results(state.reading(), &lookup)
            .await
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;

    let pending_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM preview_card_providers WHERE reviewed_at IS NULL")
            .fetch_one(state.reading())
            .await?;

    let number = crate::vendor::kaminari::page_number(
        crate::app::controllers::concerns::api::pagination::param(&params, "page"),
    );
    let total = records.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(number, PER_PAGE) as usize;

    let items: Vec<String> = records
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .map(|record| {
            item_view::render(&item_view::PreviewCardProvider {
                locale: &locale,
                id: record.id,
                domain: &record.domain,
                trendable: record.trendable.unwrap_or(false),
                requires_review: record.requires_review(),
            })
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let filters_for_page = filters.clone();
    let pagination = page::paginate(state, &locale, number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = filters_for_page
            .iter()
            .filter(|(key, _)| key != "page")
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(PROVIDERS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let links = review_links(&locale, PROVIDERS_PATH, query, pending_count);

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        batch_path: BATCH_PROVIDERS_PATH,
        links_path: LINKS_PATH,
        authenticity_token: Some(&token),
        page: &number.to_string(),
        carried: &carried(&params, &FILTER_KEYS),
        review_links: &links,
        assets: &state.web.assets,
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
            current_path: PROVIDERS_PATH.to_owned(),
        },
    )
    .await
}
