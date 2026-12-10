use sqlx::PgPool;

use crate::app::helpers::admin_helpers::settings_helper::Translations;
use crate::error::{AppError, AppResult};
use crate::models::account_warning::Action;
use crate::models::appeal::Appeal;
use crate::vendor::action_view::{self, AttrValue, Content};

pub async fn strike_action_label(
    pool: &PgPool,
    appeal: &Appeal,
    translations: &Translations,
) -> AppResult<String> {
    let row: Option<(i32, String, String)> = sqlx::query_as(
        "SELECT warning.action, author.username, target.username \
         FROM account_warnings warning \
         JOIN accounts author ON author.id = warning.account_id \
         JOIN accounts target ON target.id = $2 \
         WHERE warning.id = $1",
    )
    .bind(appeal.account_warning_id)
    .bind(appeal.account_id)
    .fetch_optional(pool)
    .await?;
    let (action, author, target) = row.ok_or(AppError::NotFound)?;
    let action = Action::from_i32(action)
        .ok_or_else(|| AppError::Internal(format!("unknown account warning action: {action}")))?;
    Ok(render_label(
        &translations.text(&["admin", "strikes", "actions", action.name()]),
        &author,
        &target,
    ))
}

/// The `admin.strikes.actions` `template` with the strike's author and the appeal's account; the
/// interpolated text is `html_safe`, not escaped again.
pub fn render_label(template: &str, author: &str, target: &str) -> String {
    let span = |class: &str, value: &str| {
        action_view::content_tag(
            "span",
            Some(&Content::text(value)),
            &[("class".to_owned(), AttrValue::str(class))],
        )
    };
    crate::vendor::i18n::interpolate(
        template,
        &[
            ("name", span("username", author)),
            ("target", span("target", target)),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strike_action_label_matches_the_upstream_helper_spec() {
        assert_eq!(Action::Suspend.name(), "suspend");
        assert_eq!(
            render_label("%{name} suspended %{target}'s account", "Adam", "Becky"),
            "<span class=\"username\">Adam</span> suspended <span class=\"target\">Becky</span>'s account"
        );
        assert_eq!(
            render_label("%{name} warned %{target}", "<Adam>", "B&cky"),
            "<span class=\"username\">&lt;Adam&gt;</span> warned <span class=\"target\">B&amp;cky</span>"
        );
    }
}
