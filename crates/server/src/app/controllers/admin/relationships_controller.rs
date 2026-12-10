use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::relationships::index as index_view;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const BATCH_ACCOUNTS_PATH: &str = "/admin/accounts/batch";

pub const PER_PAGE: i64 = 40;

pub fn relationships_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/relationships")
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/accounts/{account_id}/relationships", get(index))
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
        authorize(&web, crate::policies::account::show)?;
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, account_id, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    use crate::models::record_filters::relationship::KEYS;

    let locale = web.locale();
    let target = crate::models::account::find(state.reading(), account_id).await?;

    let mut params: Vec<(String, String)> = query
        .iter()
        .filter(|(key, _)| KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    params.sort_by(|left, right| left.0.cmp(&right.0));

    let ids = crate::models::record_filters::relationship::execute(
        state.reading(),
        account_id,
        &params,
        chrono::Utc::now(),
    )
    .await
    .map_err(|error| match error {
        crate::models::record_filters::FilterExecutionError::Database(error) => AppError::Db(error),
        other => AppError::InvalidParameter(other.to_string()),
    })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = ids.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let now = chrono::Utc::now().naive_utc();
    let ip_query = query.get("ip").map(String::as_str).unwrap_or("");
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?;

    let mut items = Vec::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let row = crate::app::controllers::admin::account_row::load(
            state, &locale, &routes, *id, ip_query, now, autoplay,
        )
        .await?;
        items.push(row.render(&locale, true));
    }

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = params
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
    let path = relationships_path(account_id);
    let link = |label: &str, key: &str, value: Option<&str>| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params = [(
            key.to_owned(),
            value.map(|value| {
                crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(value.to_owned())
            }),
        )]
        .into_iter()
        .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            label,
            &path,
            &current_params,
            &more,
            None,
        )
    };

    let relationship_links = vec![
        link(t(&locale, "relationships.following"), "relationship", None),
        link(
            t(&locale, "relationships.followers"),
            "relationship",
            Some("followed_by"),
        ),
        link(
            t(&locale, "relationships.mutual"),
            "relationship",
            Some("mutual"),
        ),
        link(
            t(&locale, "relationships.invited"),
            "relationship",
            Some("invited"),
        ),
    ];
    let location_links = vec![
        link(
            t(&locale, "admin.accounts.moderation.all"),
            "location",
            None,
        ),
        link(
            t(&locale, "admin.accounts.location.local"),
            "location",
            Some("local"),
        ),
        link(
            t(&locale, "admin.accounts.location.remote"),
            "location",
            Some("remote"),
        ),
    ];

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let params_for_page = params.clone();
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params_for_page
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(&path, &pairs)
    });

    let token = web.csrf_token();

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        batch_path: BATCH_ACCOUNTS_PATH,
        authenticity_token: Some(&token),
        relationship_links: &relationship_links,
        location_links: &location_links,
        back_path: &crate::config::Routes::admin_account_path(account_id),
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale, &target.pretty_acct());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: "/admin/accounts".to_owned(),
        },
    )
    .await
}
