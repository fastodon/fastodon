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
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::trends::statuses::{
    index as index_view, status as item_view, FILTER_KEYS,
};
use crate::app::views::admin_page::{self, AdminPage};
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
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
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
            return Ok(finish_redirect(&mut web, &redirect));
        }

        let form = StatusBatch {
            status_ids: ids_from(&params, "trends_status_batch", "status_ids"),
            action: action_from_button(
                &params,
                &["approve", "approve_accounts", "reject", "reject_accounts"],
            ),
            current_account_id: Some(account_id),
        };

        let mut redis = state.redis.clone();
        form.save(state.writing(), &mut redis, |_| Ok(()), |_| Ok(()))
            .await?;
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
        let ordered_ids = crate::models::status::ordered_media_attachments(
            &media_rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            record.ordered_media_attachment_ids.as_deref(),
        );
        let media: Vec<item_view::Media<'_>> = ordered_ids
            .iter()
            .filter_map(|id| media_rows.iter().find(|row| row.id == *id))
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

    let locale_rows = crate::models::status_trend::StatusTrend::locales(state.reading()).await?;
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
                STATUSES_PATH,
                &current,
                &with_trending(None),
                None,
            ),
            filter_link_to(
                t(&locale, "admin.trends.only_allowed"),
                STATUSES_PATH,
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
        crate::config::routes::with_query(STATUSES_PATH, &pairs)
    });

    let token = web.csrf_token();
    let search_url = format!("{}{STATUSES_PATH}", web.routes.base());
    let selected_locale =
        crate::app::controllers::concerns::api::pagination::param(&params, "locale")
            .map(str::to_owned);

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        search_url: &search_url,
        batch_path: BATCH_STATUSES_PATH,
        authenticity_token: Some(&token),
        page: &number.to_string(),
        carried: &carried(&params, &FILTER_KEYS),
        locales: &locales,
        selected_locale: selected_locale.as_deref(),
        locales_disabled: locales.is_empty(),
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
            current_path: STATUSES_PATH.to_owned(),
        },
    )
    .await
}
