use crate::app::controllers::application_controller::{CurrentUser, Web};
use crate::app::views::auth::registrations::account_warning::{self, AccountWarning, AppealState};
use crate::app::views::auth::registrations::status::{self, Standing, Status};
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const SETTINGS_MIGRATION_PATH: &str = "/settings/migration";

pub const DISPUTES_STRIKES_PATH: &str = "/disputes/strikes";

pub async fn render(
    state: &AppState,
    web: &Web,
    locale: &str,
    current: &CurrentUser,
) -> AppResult<String> {
    let row: (bool, bool, Option<i64>, bool) = sqlx::query_as(
        "SELECT a.suspended_at IS NOT NULL, a.silenced_at IS NOT NULL, a.moved_to_account_id, \
         u.disabled FROM accounts a JOIN users u ON u.account_id = a.id WHERE u.id = $1",
    )
    .bind(current.user.id)
    .fetch_one(state.reading())
    .await?;
    let (suspended, silenced, moved_to_account_id, disabled) = row;

    let moved_to_acct = match moved_to_account_id {
        Some(id) => crate::models::account::find_by_id(state.reading(), id)
            .await?
            .map(|account| account.pretty_acct()),
        None => None,
    };

    let standing = if suspended {
        Standing::Suspended
    } else if disabled {
        Standing::Disabled
    } else if silenced {
        Standing::Silenced
    } else {
        Standing::Functional
    };

    let strikes = crate::models::account_warning::AccountWarning::recent(
        state.reading(),
        current.user.account_id,
    )
    .await?;

    let mut warnings = Vec::with_capacity(strikes.len());
    for strike in &strikes {
        warnings.push(warning_entry(state, web, locale, strike).await?);
    }

    let has_strikes: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_warnings WHERE target_account_id = $1)",
    )
    .bind(current.user.account_id)
    .fetch_one(state.reading())
    .await?;

    let link = |href: &str, key: &str| {
        action_view::link_to(
            Some(&Content::text(t(locale, key))),
            href,
            &[] as &[(String, AttrValue)],
        )
    };

    Ok(status::render(&Status {
        locale,
        confirmed: current.user.is_confirmed(),
        approved: current.user.approved,
        moved_to_acct: moved_to_acct.as_deref(),
        standing,
        confirmation_link: &link(
            &web.routes.new_user_confirmation_path(),
            "auth.didnt_get_confirmation",
        ),
        cancel_migration_link: &link(SETTINGS_MIGRATION_PATH, "migrations.cancel"),
        view_strikes_link: &link(DISPUTES_STRIKES_PATH, "auth.status.view_strikes"),
        has_strikes,
        warnings: &warnings,
    }))
}

pub async fn warning_entry(
    state: &AppState,
    web: &Web,
    locale: &str,
    strike: &crate::models::account_warning::AccountWarning,
) -> AppResult<String> {
    let appeal: Option<(Option<chrono::NaiveDateTime>, Option<chrono::NaiveDateTime>)> =
        sqlx::query_as(
            "SELECT approved_at, rejected_at FROM appeals WHERE account_warning_id = $1",
        )
        .bind(strike.id)
        .fetch_optional(state.reading())
        .await?;
    let state_of_appeal = match appeal {
        None => AppealState::None,
        Some((approved, rejected)) => {
            if approved.is_some() {
                AppealState::Approved
            } else if rejected.is_some() {
                AppealState::Rejected
            } else {
                AppealState::Pending
            }
        }
    };
    Ok(account_warning::render(&AccountWarning {
        locale,
        path: &web.routes.disputes_strike_path(strike.id),
        action: strike
            .action()
            .map(crate::models::account_warning::Action::name)
            .unwrap_or_default(),
        overruled: strike.overruled_at.is_some(),
        appeal: state_of_appeal,
        created_at: strike.created_at,
        assets: &state.web.assets,
    }))
}
