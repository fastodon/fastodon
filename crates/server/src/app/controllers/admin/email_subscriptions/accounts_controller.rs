use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::email_subscriptions_controller::{
    account_path, authorize, ROLES_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::email_subscriptions::accounts::show::{
    self as show_view, Notice, Show, Subscriber,
};
use crate::app::views::admin::email_subscriptions::status;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t_with;
use crate::error::{AppError, AppResult};
use crate::models::email_subscription::EmailSubscription;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const PER_PAGE: i64 = 40;

pub fn enable_path(id: i64) -> String {
    format!("/admin/email_subscriptions/accounts/{id}/enable")
}

pub fn disable_path(id: i64) -> String {
    format!("/admin/email_subscriptions/accounts/{id}/disable")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/email_subscriptions/accounts/{id}", get(show))
        .route(
            "/admin/email_subscriptions/accounts/{id}/enable",
            axum::routing::post(enable),
        )
        .route(
            "/admin/email_subscriptions/accounts/{id}/disable",
            axum::routing::post(disable),
        )
}

fn require_enabled(state: &AppState) -> AppResult<()> {
    if crate::config::email_subscriptions::enabled(&state.env) {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_enabled(&state)?;
        authorize(&web, crate::policies::email_subscription::show)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_show(&state, &mut web, id, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn enable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, true).await
}

pub async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, false).await
}

async fn toggle(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    id: String,
    value: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_enabled(&state)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let policy = if value {
            crate::policies::email_subscription::enable
        } else {
            crate::policies::email_subscription::disable
        };
        authorize(&web, policy)?;

        let user_id: Option<i64> = crate::models::user::id_for_account(state.reading(), id).await?;
        let Some(user_id) = user_id else {
            return Err(AppError::NotFound);
        };

        let mut settings = match crate::models::user_settings::UserSettings::load_for_user(
            state.reading(),
            user_id,
        )
        .await
        {
            Ok(settings) => settings,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        if let Err(error) = settings.set(
            "email_subscriptions",
            crate::models::user_settings::Value::Bool(value),
        ) {
            return Err(AppError::Internal(format!("{error:?}")));
        }
        if let Err(error) = settings
            .save_for_user(state.writing(), &mut state.redis.clone(), user_id)
            .await
        {
            return Err(AppError::Internal(error.to_string()));
        }
        Ok(finish_redirect(&mut web, &account_path(id)))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), account_id).await?;

    let can_manage: bool = sqlx::query_scalar(
        "SELECT COALESCE((SELECT (r.permissions & $2) != 0 FROM users u \
         LEFT JOIN user_roles r ON r.id = u.role_id WHERE u.account_id = $1), false)",
    )
    .bind(account_id)
    .bind(crate::models::user_role::Privilege::ManageEmailSubscriptions.bit())
    .fetch_one(state.reading())
    .await?;
    let enabled: bool = sqlx::query_scalar(
        "SELECT COALESCE((SELECT (settings ->> 'email_subscriptions')::boolean \
         FROM users WHERE account_id = $1), false)",
    )
    .bind(account_id)
    .fetch_one(state.reading())
    .await?;

    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM email_subscriptions WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(state.reading())
            .await?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE);

    let records = sqlx::query_as::<_, EmailSubscription>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM email_subscriptions WHERE account_id = $1 ORDER BY id LIMIT $2 OFFSET $3",
        crate::models::email_subscription::COLUMNS
    )))
    .bind(account_id)
    .bind(PER_PAGE)
    .bind(offset)
    .fetch_all(state.reading())
    .await?;

    let display_name = if is_blank(&account.display_name) {
        account.username.clone()
    } else {
        account.display_name.clone()
    };

    let last_status_at: Option<chrono::NaiveDateTime> =
        sqlx::query_scalar("SELECT last_status_at FROM account_stats WHERE account_id = $1")
            .bind(account_id)
            .fetch_optional(state.reading())
            .await?
            .flatten();

    let mut prepared = Vec::with_capacity(records.len());
    for record in &records {
        let confirm = t_with(
            &locale,
            "admin.email_subscriptions.accounts.show.confirm_remove_subscriber",
            &[("email", &record.email), ("name", &display_name)],
        );
        let link = action_view::link_to(
            Some(&Content::safe(
                crate::app::helpers::application_helper::material_symbol(
                    &state.web.assets,
                    "delete",
                ),
            )),
            &format!("/admin/email_subscriptions/{}", record.id),
            &[
                ("data-method".to_owned(), AttrValue::str("delete")),
                ("data-confirm".to_owned(), AttrValue::Str(confirm)),
                (
                    "class".to_owned(),
                    AttrValue::str("table-icon-link table-icon-link--danger"),
                ),
            ],
        );
        prepared.push((
            record.email.clone(),
            crate::vendor::ruby_datetime::localized_datetime(record.created_at, &locale),
            link,
        ));
    }
    let subscribers: Vec<Subscriber<'_>> = prepared
        .iter()
        .map(|(email, created_at_label, delete_link)| Subscriber {
            email,
            created_at_label,
            delete_link,
        })
        .collect();

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(&account_path(account_id), &pairs)
    });

    let notice = if !enabled {
        Notice::Disabled
    } else if !can_manage {
        Notice::NoAccess
    } else {
        Notice::Consent
    };
    let enable = (can_manage && !enabled).then(|| enable_path(account_id));
    let disable = (can_manage && enabled).then(|| disable_path(account_id));

    let last_email =
        last_status_at.map(|at| crate::vendor::ruby_datetime::localized_datetime(at, &locale));

    let view = Show {
        locale: &locale,
        display_name: &display_name,
        acct: &account.pretty_acct(),
        account_path: &crate::config::Routes::admin_account_path(account_id),
        enable_path: enable.as_deref(),
        disable_path: disable.as_deref(),
        status: &status::render(&locale, can_manage, enabled),
        subscribers_count: total,
        last_email: last_email.as_deref(),
        notice,
        assets: &state.web.assets,
        roles_path: ROLES_PATH,
        subscribers: &subscribers,
        pagination: &pagination,
    };

    let body = show_view::render(&view);
    let title = show_view::page_title(&locale, &display_name);
    let heading = show_view::heading(&view);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: account_path(account_id),
        },
    )
    .await
}
