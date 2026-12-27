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
use crate::app::controllers::admin::trends::tags_controller::{
    action_from_button, carried, ordered, redirect_with, slice, with_trending_default,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::trends::statuses::{
    index as index_view, status as item_view, FILTER_KEYS,
};
use crate::app::views::admin_page;
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::trends::status_batch::StatusBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const STATUSES_PATH: &str = "/admin/trends/statuses";

pub const BATCH_STATUSES_PATH: &str = "/admin/trends/statuses/batch";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(STATUSES_PATH, get(index))
        .route(BATCH_STATUSES_PATH, post(batch))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::admin_status::review)?;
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
        let account_id = authorize(&web, crate::policies::admin_status::review)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();
        let filters = slice(&ordered(&query), &FILTER_KEYS);
        let redirect = redirect_with(STATUSES_PATH, &filters);

        if params.require("trends_status_batch").is_err() {
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.trends.statuses.no_status_selected").to_owned()),
            );
            return Ok(web.redirect_to(&redirect));
        }

        let form = StatusBatch {
            status_ids: params
                .dig_ids(&["trends_status_batch", "status_ids"])
                .unwrap_or_default(),
            action: action_from_button(
                &params,
                &["approve", "approve_accounts", "reject", "reject_accounts"],
            ),
            current_account_id: Some(account_id),
        };

        let mut redis = state.redis.clone();
        form.save(state.writing(), &mut redis, |_| Ok(()), |_| Ok(()))
            .await?;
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

    let records = crate::models::trends::status_filter::results(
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
    let runtime = state.runtime.clone();
    let routes = crate::config::Routes::from_hosts(&state.hosts());
    let trendable_by_default = runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?
    .preferred;

    let mut items = Vec::new();
    let page: Vec<_> = records
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .collect();
    let account_ids: Vec<i64> = page.iter().map(|record| record.account_id).collect();
    let accounts = crate::models::account::find_many(state.reading(), &account_ids).await?;
    for (record, account) in page.into_iter().zip(accounts) {
        let account_link =
            crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                state.reading(),
                Some(&account),
                None,
                &runtime.renderer.paperclip,
            )
            .await?
            .unwrap_or_default();

        let preview =
            crate::app::helpers::admin_helpers::trends::statuses_helper::one_line_preview(
                state.reading(),
                &mut redis,
                &runtime.renderer,
                record,
                autoplay,
            )
            .await?;

        let media_rows = crate::models::media_attachment::MediaAttachmentRow::for_status(
            state.reading(),
            record.id,
        )
        .await?;
        let media: Vec<item_view::Media<'_>> = crate::models::media_attachment::ordered(
            &media_rows,
            record.ordered_media_attachment_ids.as_deref(),
        )
        .into_iter()
        .map(|row| item_view::Media {
            description: row.description.as_deref(),
            file_name: row.file_file_name.as_deref().unwrap_or_default(),
        })
        .collect();

        let reference = crate::app::lib::activitypub_tag_manager::StatusRef {
            id: record.id,
            account: crate::app::lib::inline_renderer::account_ref(&account),
            local: record.decision().is_local(),
            reblog: record.reblog_of_id.is_some(),
            object_type: if record.in_reply_to_id.is_some() {
                crate::app::lib::activitypub_tag_manager::ObjectType::Comment
            } else {
                crate::app::lib::activitypub_tag_manager::ObjectType::Note
            },
            uri: record.uri.clone(),
            url: record.url.clone(),
            conversation: None,
        };
        let public_url = crate::app::lib::activitypub_tag_manager::Uris::new(routes.clone())
            .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
                reference,
            ))
            .unwrap_or_default();

        let trend =
            crate::models::status_trend::StatusTrend::find_by_status(state.reading(), record.id)
                .await?;
        let stats =
            crate::models::status_stat::StatusStat::find_by_status(state.reading(), record.id)
                .await?;
        let interactions = stats
            .as_ref()
            .map(|stats| stats.reblogs_count() + stats.favourites_count())
            .unwrap_or(0);
        let friendly = crate::app::helpers::application_helper::friendly_number_to_human(
            interactions,
            &locale,
        )
        .unwrap_or_else(|| interactions.to_string());
        let language = record.language.as_deref().filter(|value| !is_blank(value));
        let language_name = language.map(|value| {
            crate::app::helpers::languages_helper::standard_locale_name(
                Some(value),
                t(&locale, "generic.none"),
            )
        });
        let trendable = record
            .trendable
            .unwrap_or_else(|| account.is_trendable(trendable_by_default));
        let requires_review = record.trendable.is_none() && account.reviewed_at.is_none();

        items.push(item_view::render(&item_view::Status {
            locale: &locale,
            assets: &state.web.assets,
            id: record.id,
            account_link: &account_link,
            public_url: &public_url,
            preview: &preview,
            media: &media,
            interactions,
            friendly_interactions: &friendly,
            account_domain: account.domain.as_deref(),
            language,
            language_name: language_name.as_deref(),
            trendable,
            account_discoverable: account.discoverable.unwrap_or(false),
            allowed: trend.as_ref().is_some_and(|trend| trend.allowed),
            requires_review,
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

    let parts = super::index_parts(
        state,
        web,
        &locale,
        STATUSES_PATH,
        &params,
        &filters,
        crate::models::status_trend::StatusTrend::locales(state.reading()).await?,
        number,
        total_pages,
    );

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        search_url: &parts.search_url,
        batch_path: BATCH_STATUSES_PATH,
        authenticity_token: Some(&parts.token),
        page: &number.to_string(),
        carried: &carried(&params, &FILTER_KEYS),
        locales: &parts.locales,
        selected_locale: parts.selected_locale.as_deref(),
        trending_links: &parts.trending_links,
        assets: &state.web.assets,
        items: &items,
        nothing_here: &parts.nothing_here,
        pagination: &parts.pagination,
    });
    let title = index_view::page_title(&locale);

    admin_page::render_plain(state, web, &locale, &title, &body, STATUSES_PATH).await
}
