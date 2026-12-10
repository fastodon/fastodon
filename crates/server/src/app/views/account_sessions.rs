use crate::app::controllers::application_controller::CurrentUser;
use crate::app::views::auth::registrations::session::{self, Session};
use crate::app::views::auth::registrations::sessions::{self as sessions_view, Sessions};
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const SETTINGS_LOGIN_ACTIVITIES_PATH: &str = "/settings/login_activities";

pub fn settings_session_path(id: i64) -> String {
    format!("/settings/sessions/{id}")
}

pub async fn render(state: &AppState, locale: &str, current: &CurrentUser) -> AppResult<String> {
    let rows: Vec<crate::models::session_activation::SessionActivation> = sqlx::query_as(
        "SELECT id, access_token_id, created_at, host(ip) AS ip, session_id, updated_at, \
         user_agent, user_id, web_push_subscription_id FROM session_activations \
         WHERE user_id = $1 ORDER BY updated_at DESC",
    )
    .bind(current.user.id)
    .fetch_all(state.reading())
    .await?;

    let suspended: bool =
        sqlx::query_scalar("SELECT a.suspended_at IS NOT NULL FROM accounts a WHERE a.id = $1")
            .bind(current.user.account_id)
            .fetch_one(state.reading())
            .await?;

    let mut rendered = Vec::with_capacity(rows.len());
    for row in &rows {
        let detection = row.detection().ok();
        let device = detection
            .as_ref()
            .map(|detection| crate::app::helpers::settings_helper::session_device_icon(detection))
            .unwrap_or("desktop_mac");
        let is_current = row.session_id == current.session.session_id;
        let revoke = (!is_current && !suspended).then(|| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(locale, "sessions.revoke"),
                &settings_session_path(row.id),
                &[("method", "delete")],
            )
        });
        rendered.push(session::render(&Session {
            locale,
            user_agent: &row.user_agent,
            assets: &state.web.assets,
            device,
            browser: row.browser().unwrap_or_default(),
            platform: row.platform().unwrap_or_default(),
            ip: row.ip.as_deref().unwrap_or_default(),
            updated_at: row.updated_at,
            current: is_current,
            revoke_link: revoke.as_deref(),
        }));
    }

    let login_activities_link = action_view::link_to(
        Some(&Content::text(t(
            locale,
            "sessions.view_authentication_history",
        ))),
        SETTINGS_LOGIN_ACTIVITIES_PATH,
        &[] as &[(String, AttrValue)],
    );

    Ok(sessions_view::render(&Sessions {
        locale,
        login_activities_link: &login_activities_link,
        rows: &rendered,
    }))
}
