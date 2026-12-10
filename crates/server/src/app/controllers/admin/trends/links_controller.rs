use crate::vendor::ruby_string::is_blank;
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
    action_from_button, carried, ids_from, ordered, redirect_with, slice,
    MAX_SCORE_COOLDOWN_SECONDS,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::trends::links::{
    index as index_view, preview_card as item_view, FILTER_KEYS,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::trends::preview_card_batch::PreviewCardBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const LINKS_PATH: &str = "/admin/trends/links";

pub const BATCH_LINKS_PATH: &str = "/admin/trends/links/batch";

pub const PROVIDERS_PATH: &str = "/admin/trends/links/publishers";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(LINKS_PATH, get(index))
        .route(BATCH_LINKS_PATH, post(batch))
}

fn with_trending_default(filters: &[(String, String)]) -> HashMap<String, String> {
    let mut lookup: HashMap<String, String> = filters.iter().cloned().collect();
    lookup
        .entry("trending".to_owned())
        .or_insert_with(|| "all".to_owned());
    lookup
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
        authorize(&web, crate::policies::preview_card::review)?;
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
        let account_id = authorize(&web, crate::policies::preview_card::review)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();
        let filters = slice(&ordered(&query), &FILTER_KEYS);
        let redirect = redirect_with(LINKS_PATH, &filters);

        if params.require("trends_preview_card_batch").is_err() {
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.trends.links.no_link_selected").to_owned()),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }

        let form = PreviewCardBatch {
            preview_card_ids: ids_from(&params, "trends_preview_card_batch", "preview_card_ids"),
            action: action_from_button(
                &params,
                &["approve", "approve_providers", "reject", "reject_providers"],
            ),
            current_account_id: Some(account_id),
            precision: None,
        };

        form.save(state.writing(), |_| Ok(()), |_| Ok(())).await?;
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

    let records = crate::models::trends::preview_card_filter::results(
        state.reading(),
        &with_trending_default(&filters),
    )
    .await
    .map_err(|error| AppError::InvalidParameter(error.to_string()))?;

    let number = crate::vendor::kaminari::page_number(
        crate::app::controllers::concerns::api::pagination::param(&params, "page"),
    );
    let total = records.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(number, PER_PAGE) as usize;

    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();

    let mut items = Vec::new();
    for record in records.iter().skip(offset).take(PER_PAGE as usize) {
        let history = record.history();
        let mut accounts = 0;
        for day in history.days(now) {
            accounts += day.accounts(&mut redis).await?;
        }
        let provider_row = record.provider(state.reading()).await?;
        let provider = provider_row
            .as_ref()
            .map(|row| crate::models::preview_card::Provider {
                trendable: row.trendable,
                reviewed_at: row.reviewed_at.map(|at| at.and_utc().timestamp()),
                requested_review_at: row.requested_review_at.map(|at| at.and_utc().timestamp()),
            });
        let trendable = crate::models::preview_card::trendable(record.trendable, provider.as_ref())
            .unwrap_or(false);
        let requires_review =
            crate::models::preview_card::requires_review(record.trendable, provider.as_ref());
        let trend = record.trend(state.reading()).await?;
        let language = record.language.as_deref().filter(|value| !is_blank(value));
        let language_name = language.map(|value| {
            crate::app::helpers::languages_helper::standard_locale_name(
                Some(value),
                t(&locale, "generic.none"),
            )
        });
        let peaked_on = record
            .max_score_at
            .map(|at| crate::vendor::ruby_datetime::localized_short_date(at.date(), &locale));
        let provider_name = Some(record.provider_name.as_str()).filter(|value| !is_blank(value));

        items.push(item_view::render(&item_view::PreviewCard {
            locale: &locale,
            id: record.id,
            title: &record.title,
            url: crate::app::helpers::formatting_helper::url_for_preview_card(&record.url),
            provider_name,
            language,
            language_name: language_name.as_deref(),
            accounts_over_week: accounts,
            allowed: trend.as_ref().is_some_and(|trend| trend.allowed),
            trendable,
            requires_review,
            decaying: record.is_decaying(now.timestamp(), MAX_SCORE_COOLDOWN_SECONDS),
            peaked_on: peaked_on.as_deref(),
            score: &trend
                .as_ref()
                .map(|trend| crate::vendor::psych::ruby_float_to_s(trend.score))
                .unwrap_or_else(|| "0.0".to_owned()),
            rank: trend
                .as_ref()
                .map(|trend| i64::from(trend.rank))
                .unwrap_or(0),
        }));
    }

    let locale_rows =
        crate::models::preview_card_trend::PreviewCardTrend::locales(state.reading()).await?;
    let locales: Vec<(String, String)> = locale_rows
        .into_iter()
        .flatten()
        .map(|code| {
            (
                crate::app::helpers::languages_helper::standard_locale_name(
                    Some(&code),
                    t(&locale, "generic.none"),
                ),
                code,
            )
        })
        .collect();

    let trending_links = {
        use crate::app::helpers::admin_helpers::filter_helper::{
            filter_link_to, ParamValue, Params,
        };

        let current: Params = params
            .iter()
            .map(|(key, value)| (key.clone(), Some(ParamValue::One(value.clone()))))
            .collect();
        let with_trending = |value: Option<&str>| -> Params {
            [(
                "trending".to_owned(),
                value.map(|value| ParamValue::One(value.to_owned())),
            )]
            .into_iter()
            .collect()
        };
        vec![
            filter_link_to(
                t(&locale, "generic.all"),
                LINKS_PATH,
                &current,
                &with_trending(None),
                None,
            ),
            filter_link_to(
                t(&locale, "admin.trends.only_allowed"),
                LINKS_PATH,
                &current,
                &with_trending(Some("allowed")),
                None,
            ),
        ]
    };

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
        crate::config::routes::with_query(LINKS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let search_url = format!("{}{LINKS_PATH}", web.routes.base());
    let selected_locale =
        crate::app::controllers::concerns::api::pagination::param(&params, "locale")
            .map(str::to_owned);

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        search_url: &search_url,
        batch_path: BATCH_LINKS_PATH,
        providers_path: PROVIDERS_PATH,
        authenticity_token: Some(&token),
        page: &number.to_string(),
        carried: &carried(&params, &FILTER_KEYS),
        locales: &locales,
        selected_locale: selected_locale.as_deref(),
        trending_links: &trending_links,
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
            current_path: LINKS_PATH.to_owned(),
        },
    )
    .await
}
