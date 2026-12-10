use axum::http::HeaderMap;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::public_feed::{Access, Audience, Options, Viewer};
use crate::AppState;

pub struct Gate {
    pub local_setting: Access,
    pub remote_setting: Access,
    pub current: Option<CurrentUser>,
    pub viewer: Option<Viewer>,
    pub excluded_account_ids: Vec<i64>,
    pub excluded_domains: Vec<String>,
    pub chosen_languages: Vec<String>,
}

impl Gate {
    pub fn account_id(&self) -> Option<i64> {
        self.current.as_ref().map(|user| user.account_id)
    }

    pub fn audience(&self) -> Audience<'_> {
        Audience {
            local_setting: self.local_setting,
            remote_setting: self.remote_setting,
            viewer: self.viewer,
            excluded_account_ids: &self.excluded_account_ids,
            excluded_domains: &self.excluded_domains,
            chosen_languages: &self.chosen_languages,
        }
    }
}

pub fn requires_auth(options: Options, local_setting: Access, remote_setting: Access) -> bool {
    if options.local {
        local_setting != Access::Public
    } else if options.remote {
        remote_setting != Access::Public
    } else {
        local_setting != Access::Public || remote_setting != Access::Public
    }
}

pub async fn resolve(
    state: &AppState,
    headers: &HeaderMap,
    user: Option<CurrentUser>,
    options: Options,
    local_var: &str,
    remote_var: &str,
) -> AppResult<Gate> {
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    let local_setting = Access::from_setting(
        &settings
            .read_string(state.reading(), &mut redis, local_var)
            .await?,
    );
    let remote_setting = Access::from_setting(
        &settings
            .read_string(state.reading(), &mut redis, remote_var)
            .await?,
    );

    let auth_required = requires_auth(options, local_setting, remote_setting);
    let current = match user {
        Some(user) => Some(user),
        None if auth_required => Some(CurrentUser::authenticate(headers, state).await.map_err(
            |error| match error {
                AppError::Unauthorized(message) => AppError::Validation(message),
                other => other,
            },
        )?),
        None => None,
    };
    if auth_required {
        if let Some(current) = current.as_ref() {
            current.require_user()?;
        }
    }

    let mut gate = Gate {
        local_setting,
        remote_setting,
        current,
        viewer: None,
        excluded_account_ids: Vec::new(),
        excluded_domains: Vec::new(),
        chosen_languages: Vec::new(),
    };

    if let Some(current) = gate.current.as_ref() {
        let account = crate::models::account::find(state.reading(), current.account_id).await?;
        gate.excluded_account_ids = account
            .excluded_from_timeline_account_ids(state.reading(), &mut redis)
            .await?;
        gate.excluded_domains = account
            .excluded_from_timeline_domains(state.reading(), &mut redis)
            .await?;
        gate.chosen_languages = sqlx::query_scalar::<_, Option<Vec<String>>>(
            "SELECT chosen_languages FROM users WHERE id = $1",
        )
        .bind(current.user_id)
        .fetch_optional(state.reading())
        .await?
        .flatten()
        .unwrap_or_default();
        gate.viewer = Some(Viewer {
            functional: current.functional(),
            can_view_feeds: can_view_feeds(state, current.user_id).await?,
        });
    }

    Ok(gate)
}

pub async fn can_view_feeds(state: &AppState, user_id: i64) -> AppResult<bool> {
    let role_id: Option<i64> = sqlx::query_scalar("SELECT role_id FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(state.reading())
        .await?
        .flatten();

    let everyone = crate::models::user_role::UserRoleRow::everyone(state.reading())
        .await?
        .as_role();
    let role = match role_id {
        Some(role_id) => crate::models::user_role::UserRoleRow::find(state.reading(), role_id)
            .await?
            .as_role(),
        None => everyone.clone(),
    };
    Ok(role.can(
        &[crate::models::user_role::Privilege::ViewFeeds],
        everyone.permissions,
    ))
}
