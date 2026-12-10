use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_page, finish_redirect, require_not_suspended,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::deletes::show::{self as show_view, Show};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::form::delete_confirmation::DeleteConfirmation;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const DELETE_PATH: &str = "/settings/delete";

const GUARDS: Guards = Guards {
    check_self_destruct: true,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub fn routes() -> Router<AppState> {
    Router::new().route(DELETE_PATH, get(show).delete(destroy))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        render_show(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        params.require("form_delete_confirmation")?;
        let field = |name: &str| {
            params
                .dig(&["form_delete_confirmation", name])
                .and_then(action_controller::to_param_string)
        };
        let confirmation = DeleteConfirmation {
            password: field("password"),
            username: field("username"),
        };

        let passed = challenge_passed(&state, &web, &confirmation).await?;
        let locale = web.locale();

        if !passed {
            web.flash.set(
                "alert",
                serde_json::Value::String(t(&locale, "deletes.challenge_not_passed").to_owned()),
            );
            return Ok(finish_redirect(&mut web, DELETE_PATH));
        }

        destroy_account(&state, &mut web).await?;
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "deletes.success_msg").to_owned()),
        );
        let path = web.routes.new_user_session_path();
        Ok(finish_redirect(&mut web, &path))
    }
    .await;
    web.respond(result)
}

async fn challenge_passed(
    state: &AppState,
    web: &Web,
    confirmation: &DeleteConfirmation,
) -> AppResult<bool> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let Some(username) = confirmation.username.as_deref() else {
        return Ok(false);
    };
    let username = crate::vendor::ruby_string::strip(username);
    let username = username.strip_prefix('@').unwrap_or(username);
    let (account_username, encrypted): (String, String) = sqlx::query_as(
        "SELECT accounts.username, users.encrypted_password FROM users \
         INNER JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
    )
    .bind(current.user.id)
    .fetch_one(state.reading())
    .await?;
    let acct = local_username_and_domain(state, &account_username);
    if !account_username.eq_ignore_ascii_case(username) && !acct.eq_ignore_ascii_case(username) {
        return Ok(false);
    }

    if is_blank(&encrypted) {
        return Ok(true);
    }
    let Some(password) = confirmation.password.as_deref() else {
        return Ok(false);
    };
    Ok(crate::vendor::devise::compare_detached(&encrypted, password, None).await)
}

fn local_username_and_domain(state: &AppState, username: &str) -> String {
    let hosts = state.hosts();
    format!("{username}@{}", hosts.local_domain)
}

async fn destroy_account(state: &AppState, web: &mut Web) -> AppResult<()> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let mut redis = state.redis.clone();
    let mut account =
        crate::models::account::find(state.writing(), current.user.account_id).await?;
    account
        .mark_deleted(state.writing(), &mut redis, chrono::Utc::now().naive_utc())
        .await?;
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::account_deletion(),
        vec![serde_json::json!(current.user.account_id)],
    )
    .await?;
    crate::app::controllers::auth::sessions_controller::sign_out(&mut web.rails_session);
    Ok(())
}

async fn render_show(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let token = web.csrf_token();

    let (username, encrypted): (String, String) = sqlx::query_as(
        "SELECT accounts.username, users.encrypted_password FROM users \
         INNER JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
    )
    .bind(current.user.id)
    .fetch_one(state.reading())
    .await?;
    let mut redis = state.redis.clone();
    let contact_email = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "site_contact_email")
        .await?;

    let body = show_view::render(&Show {
        locale: &locale,
        url: DELETE_PATH,
        authenticity_token: Some(&token),
        warn: current.user.is_confirmed() && current.user.approved,
        with_password: !is_blank(&encrypted),
        username: &username,
        edit_registration_path: &web.routes.edit_user_registration_path(),
        new_confirmation_path: &web.routes.new_user_confirmation_path(),
        site_contact_email: &contact_email,
        privacy_policy_path: web.routes.privacy_policy_path(),
    });
    let title = show_view::page_title(&locale, &local_username_and_domain(state, &username));

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: DELETE_PATH.to_owned(),
        },
    )
    .await
}
