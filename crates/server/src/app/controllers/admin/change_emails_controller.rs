use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_html, finish_redirect, finish_response, user_for_account,
    user_record, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::change_emails::show::{self as show_view, Show};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn change_email_path(account_id: i64) -> String {
    format!("/admin/accounts/{account_id}/change_email")
}

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/accounts/{account_id}/change_email",
        get(show).patch(update).put(update),
    )
}

struct Target {
    user_id: i64,
    username: String,
    email: String,
    unconfirmed_email: Option<String>,
}

async fn load(state: &AppState, web: &Web, account_id: i64) -> AppResult<Option<Target>> {
    let target = match user_for_account(state.reading(), account_id).await {
        Ok(target) => target,
        Err(AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let record = user_record(state.reading(), &target).await?;
    let current = current_user(web)?;
    if !crate::policies::user::change_email(&current.actor(), &record.as_record()) {
        return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
    }

    let row: (String, Option<String>, String, Option<String>) = sqlx::query_as(
        "SELECT users.email, users.unconfirmed_email, accounts.username, accounts.domain \
         FROM users JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
    )
    .bind(target.id)
    .fetch_one(state.reading())
    .await?;

    if row.3.is_some_and(|domain| !domain.is_empty()) {
        return Ok(None);
    }

    Ok(Some(Target {
        user_id: target.id,
        username: row.2,
        email: row.0,
        unconfirmed_email: row.1,
    }))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let target = match load(&state, &web, account_id).await? {
            Some(target) => target,
            None => {
                return Ok(finish_redirect(
                    &mut web,
                    &crate::config::Routes::admin_account_path(account_id),
                ))
            }
        };
        let rendered = render_show(&state, &mut web, account_id, &target, &[]).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = account_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let target = match load(&state, &web, account_id).await? {
            Some(target) => target,
            None => {
                return Ok(finish_redirect(
                    &mut web,
                    &crate::config::Routes::admin_account_path(account_id),
                ))
            }
        };

        let new_email = match params
            .dig(&["user", "unconfirmed_email"])
            .and_then(crate::vendor::action_controller::to_param_string)
        {
            Some(value) => value,
            None => {
                return Ok(finish_error(
                    &mut web,
                    crate::vendor::action_controller::parameter_missing("unconfirmed_email"),
                ));
            }
        };

        if new_email != target.email {
            if let Err(error) = sqlx::query(
                "UPDATE users SET unconfirmed_email = $2, confirmation_token = NULL, \
                 updated_at = now() WHERE id = $1",
            )
            .bind(target.user_id)
            .bind(&new_email)
            .execute(state.writing())
            .await
            {
                return Err(AppError::Db(error));
            }

            let account_acct = target.username.clone();
            log_action(
                state.writing(),
                web.current
                    .as_ref()
                    .map(|current| current.user.account_id)
                    .unwrap_or_default(),
                "change_email",
                LogTarget {
                    target_type: Some("User".to_owned()),
                    target_id: Some(target.user_id),
                    human_identifier: Some(account_acct),
                    route_param: Some(account_id.to_string()),
                    permalink: None,
                },
            )
            .await?;

            let locale = web.locale();
            let mut redis = state.redis.clone();
            let confirmation =
                crate::models::concerns::user::confirmation::load(state.writing(), target.user_id)
                    .await;
            match confirmation? {
                Some(confirmation_state) => {
                    crate::models::concerns::user::confirmation::send_confirmation_instructions(
                        state.writing(),
                        &mut redis,
                        &confirmation_state,
                        &locale,
                        chrono::Utc::now(),
                    )
                    .await?;
                }
                None => return Err(AppError::NotFound),
            }
        }

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.accounts.change_email.changed_msg").to_owned()),
        );
        Ok(finish_redirect(
            &mut web,
            &crate::config::Routes::admin_account_path(account_id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    account_id: i64,
    target: &Target,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let body = show_view::render(&Show {
        locale: &locale,
        url: &change_email_path(account_id),
        authenticity_token: Some(&token),
        user_id: target.user_id,
        email: &target.email,
        unconfirmed_email: target.unconfirmed_email.as_deref(),
        unconfirmed_email_errors: errors,
    });
    let title = show_view::page_title(&locale, &target.username);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: crate::config::Routes::admin_account_path(account_id),
        },
    )
    .await
}
