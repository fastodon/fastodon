use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response, TargetRecord, TargetUser,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::users::roles::show::{self as show_view, Show};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::user_role::UserRoleRow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const ADMIN_ROLES_PATH: &str = "/admin/roles";

pub fn user_role_path(user_id: i64) -> String {
    format!("/admin/users/{user_id}/role")
}

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/admin/users/{user_id}/role",
        get(show).patch(update).put(update),
    )
}

struct Target {
    user: TargetUser,
    record: TargetRecord,
    username: String,
    role_id: Option<i64>,
}

async fn load(state: &AppState, user_id: i64) -> AppResult<Target> {
    let row: Option<(i64, Option<i64>, String, bool, bool)> = sqlx::query_as(
        "SELECT users.account_id, users.role_id, accounts.username, \
         users.confirmed_at IS NOT NULL, users.approved \
         FROM users JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
    )
    .bind(user_id)
    .fetch_optional(state.reading())
    .await?;
    let (account_id, role_id, username, confirmed, approved) = row.ok_or(AppError::NotFound)?;

    let user = TargetUser {
        id: user_id,
        account_id,
        account_acct: username.clone(),
        role_id,
        confirmed,
        approved,
    };
    let record =
        crate::app::controllers::admin::base_controller::user_record(state.reading(), &user)
            .await?;

    Ok(Target {
        user,
        record,
        username,
        role_id,
    })
}

fn authorize(web: &Web, target: &Target) -> AppResult<i64> {
    crate::app::controllers::admin::base_controller::authorize(web, |actor| {
        crate::policies::user::change_role(actor, &target.record.as_record())
    })
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let user_id = user_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let target = load(&state, user_id).await?;
        authorize(&web, &target)?;
        render_show(&state, &mut web, &target, target.role_id).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let user_id = user_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let target = load(&state, user_id).await?;
        let account_id = authorize(&web, &target)?;

        params.require("user")?;
        let requested = params
            .dig(&["user", "role_id"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .filter(|value| !is_blank(value))
            .map(|value| crate::vendor::ruby_coerce::to_i(&value))
            .filter(|id| *id != crate::models::user_role::EVERYONE_ROLE_ID);

        let current_role = web
            .current
            .as_ref()
            .map(|current| current.role.clone())
            .unwrap_or_default();

        let permitted = match requested {
            None => true,
            Some(id) => match UserRoleRow::find(state.reading(), id).await {
                Ok(row) => {
                    let role = row.as_role();
                    !crate::models::user::role_elevation_invalid(
                        true,
                        Some(&role),
                        Some(&current_role),
                    )
                }
                Err(AppError::NotFound) => false,
                Err(error) => return Err(error),
            },
        };

        if !permitted {
            let rendered = render_show(&state, &mut web, &target, requested).await;
            return Ok(finish_page(&mut web, rendered));
        }

        if let Err(error) =
            sqlx::query("UPDATE users SET role_id = $2, updated_at = now() WHERE id = $1")
                .bind(user_id)
                .bind(requested)
                .execute(state.writing())
                .await
        {
            return Err(AppError::Db(error));
        }

        log_action(
            state.writing(),
            account_id,
            "change_role",
            LogTarget {
                target_type: Some("User".to_owned()),
                target_id: Some(user_id),
                human_identifier: Some(target.user.account_acct.clone()),
                route_param: Some(target.user.account_id.to_string()),
                permalink: None,
            },
        )
        .await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.accounts.change_role.changed_msg").to_owned()),
        );
        Ok(finish_redirect(
            &mut web,
            &crate::config::Routes::admin_account_path(target.user.account_id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    target: &Target,
    role_id: Option<i64>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let assignable = UserRoleRow::assignable(state.reading()).await?;
    let roles: Vec<(String, String)> = assignable
        .into_iter()
        .map(|role| (role.name.clone(), role.id.to_string()))
        .collect();

    let token = web.csrf_token();
    let body = show_view::render(&Show {
        locale: &locale,
        url: &user_role_path(target.user.id),
        authenticity_token: Some(&token),
        user_id: target.user.id,
        role_id,
        roles: &roles,
        admin_roles_path: ADMIN_ROLES_PATH,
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
            current_path: crate::config::Routes::admin_account_path(target.user.account_id),
        },
    )
    .await
}
