use std::collections::HashMap;

use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::settings::base_controller::{begin_page, finish_page};
use crate::app::helpers::admin_helpers::settings_helper::{self, Translations};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::login_activities::index::{self as index_view, Index};
use crate::app::views::settings::login_activities::login_activity::{
    self as item_view, LoginActivity as LoginActivityItem,
};
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const LOGIN_ACTIVITIES_PATH: &str = "/settings/login_activities";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new().route("/settings/login_activities", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let guards = Guards {
        check_self_destruct: false,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: false,
    };
    let mut web = match begin_page(&state, peer, &headers, guards).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM login_activities WHERE user_id = $1")
        .bind(current.user.id)
        .fetch_one(state.reading())
        .await?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE);

    let rows = sqlx::query_as::<_, crate::models::login_activity::LoginActivity>(
        sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM login_activities WHERE user_id = $1 ORDER BY id DESC LIMIT $2 OFFSET $3",
        crate::models::login_activity::COLUMNS
    )),
    )
    .bind(current.user.id)
    .bind(PER_PAGE)
    .bind(offset)
    .fetch_all(state.reading())
    .await?;

    let translations = Translations::load_detached(&state.web.rails_root, &locale).await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        let title = settings_helper::login_activity_title(
            settings_helper::LoginActivity {
                success: row.success.unwrap_or(false),
                authentication_method: row.authentication_method.as_deref().unwrap_or_default(),
                provider: row.provider.as_deref(),
                ip: row.ip.as_deref().unwrap_or_default(),
                user_agent: row.user_agent.as_deref().unwrap_or_default(),
            },
            &translations,
        )?;
        items.push(item_view::render(&LoginActivityItem {
            locale: &locale,
            success: row.success.unwrap_or(false),
            title: &title,
            created_at: row.created_at.unwrap_or_default(),
            assets: &state.web.assets,
        }));
    }

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(LOGIN_ACTIVITIES_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        items: &items,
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
            current_path: LOGIN_ACTIVITIES_PATH.to_owned(),
        },
    )
    .await
}
