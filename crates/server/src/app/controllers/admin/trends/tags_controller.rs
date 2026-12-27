use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page, finish_response};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::trends::tags::{index as index_view, tag as item_view, FILTER_KEYS};
use crate::app::views::admin_page;
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::trends::tag_batch::TagBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const TAGS_PATH: &str = "/admin/trends/tags";

pub const BATCH_TAGS_PATH: &str = "/admin/trends/tags/batch";

pub const PER_PAGE: i64 = 40;

pub const MAX_SCORE_COOLDOWN_SECONDS: i64 = 172_800;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/trends/tags", get(index))
        .route("/admin/trends/tags/batch", post(batch))
}

pub(crate) fn ordered(query: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = query
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    pairs
}

/// The links and statuses filters, `trending` defaulting to `all`.
pub(super) fn with_trending_default(filters: &[(String, String)]) -> HashMap<String, String> {
    let mut lookup: HashMap<String, String> = filters.iter().cloned().collect();
    lookup
        .entry("trending".to_owned())
        .or_insert_with(|| "all".to_owned());
    lookup
}

pub(super) fn slice(params: &[(String, String)], keys: &[&str]) -> Vec<(String, String)> {
    params
        .iter()
        .filter(|(key, _)| key == "page" || keys.contains(&key.as_str()))
        .cloned()
        .collect()
}

pub(super) fn carried(params: &[(String, String)], keys: &[&str]) -> Vec<(String, String)> {
    params
        .iter()
        .filter(|(key, value)| keys.contains(&key.as_str()) && !is_blank(value))
        .cloned()
        .collect()
}

pub(super) fn action_from_button(params: &Parameters, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find(|name| params.get(name).is_some())
        .map(|name| (*name).to_owned())
}

pub(super) fn redirect_with(path: &str, filters: &[(String, String)]) -> String {
    crate::config::routes::with_query(
        path,
        &filters
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect::<Vec<_>>(),
    )
}

pub(super) fn review_links(
    locale: &str,
    path: &str,
    query: &HashMap<String, String>,
    pending: i64,
) -> Vec<String> {
    use crate::app::helpers::admin_helpers::filter_helper::{filter_link_to, ParamValue, Params};

    let current: Params = ordered(query)
        .into_iter()
        .map(|(key, value)| (key, Some(ParamValue::One(value))))
        .collect();
    let with_status = |status: Option<&str>| -> Params {
        [(
            "status".to_owned(),
            status.map(|value| ParamValue::One(value.to_owned())),
        )]
        .into_iter()
        .collect()
    };

    vec![
        filter_link_to(
            t(locale, "generic.all"),
            path,
            &current,
            &with_status(None),
            None,
        ),
        filter_link_to(
            t(locale, "admin.trends.approved"),
            path,
            &current,
            &with_status(Some("approved")),
            None,
        ),
        filter_link_to(
            t(locale, "admin.trends.rejected"),
            path,
            &current,
            &with_status(Some("rejected")),
            None,
        ),
        filter_link_to(
            &crate::app::views::admin::trends::pending_label(locale, pending),
            path,
            &current,
            &with_status(Some("pending_review")),
            None,
        ),
    ]
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::tag::review)?;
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
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let account_id = authorize(&web, crate::policies::tag::review)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();
        let filters = slice(&ordered(&query), &FILTER_KEYS);
        let redirect = redirect_with(TAGS_PATH, &filters);

        if params.require("trends_tag_batch").is_err() {
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.trends.tags.no_tag_selected").to_owned()),
            );
            return Ok(web.redirect_to(&redirect));
        }

        let form = TagBatch {
            tag_ids: params
                .dig_ids(&["trends_tag_batch", "tag_ids"])
                .unwrap_or_default(),
            action: action_from_button(&params, &["approve", "reject"]),
            current_account_id: Some(account_id),
        };

        form.save(state.writing(), |_| Ok(())).await?;
        Ok(web.redirect_to(&redirect))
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
    let records = crate::models::trends::tag_filter::results(state.reading(), &lookup)
        .await
        .map_err(|error| AppError::InvalidParameter(error.to_string()))?;

    let pending: HashMap<String, String> =
        [("status".to_owned(), "pending_review".to_owned())].into();
    let pending_count = crate::models::trends::tag_filter::results(state.reading(), &pending)
        .await
        .map_err(|error| AppError::InvalidParameter(error.to_string()))?
        .len() as i64;

    let number = crate::vendor::kaminari::page_number(
        crate::app::controllers::concerns::api::pagination::param(&params, "page"),
    );
    let total = records.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(number, PER_PAGE) as usize;

    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let trendable_by_default = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;

    let mut items = Vec::new();
    for record in records.iter().skip(offset).take(PER_PAGE as usize) {
        let history = record.history();
        let mut accounts = 0;
        for day in history.days(now) {
            accounts += day.accounts(&mut redis).await?;
        }
        let trend = record.trend(state.reading()).await?;
        let trendable = record.is_trendable(trendable_by_default);
        let peaked_on = record
            .max_score_at
            .map(|at| crate::vendor::ruby_datetime::localized_short_date(at.date(), &locale));

        items.push(item_view::render(&item_view::Tag {
            locale: &locale,
            id: record.id,
            formatted_name: &record.formatted_name(),
            admin_path: &format!("/admin/tags/{}", record.id),
            public_path: &format!("/tags/{}", record.to_param()),
            accounts_over_week: accounts,
            trendable,
            requires_review: record.decision_requires_review(),
            decaying: record.is_decaying(now.timestamp(), MAX_SCORE_COOLDOWN_SECONDS),
            peaked_on: peaked_on.as_deref(),
            score: &trend
                .as_ref()
                .map(|trend| crate::vendor::psych::ruby_float_to_s(trend.score))
                .unwrap_or_else(|| "0".to_owned()),
            rank: trend
                .as_ref()
                .map(|trend| i64::from(trend.rank))
                .unwrap_or(0),
        }));
    }

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let filters_for_page = filters.clone();
    let pagination = page::paginate(state, &locale, number, total_pages, &|page| {
        crate::app::views::page::page_url(
            TAGS_PATH,
            crate::app::views::page::carry(&filters_for_page),
            page,
        )
    });

    let token = web.csrf_token();
    let links = review_links(&locale, TAGS_PATH, query, pending_count);

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        batch_path: BATCH_TAGS_PATH,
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

    admin_page::render_plain(state, web, &locale, &title, &body, TAGS_PATH).await
}
