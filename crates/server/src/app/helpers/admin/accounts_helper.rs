use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::vendor::action_view::{self, Content};

pub async fn admin_accounts_moderation_options<F>(
    pool: &PgPool,
    locale: &str,
    translate: F,
) -> AppResult<Vec<(String, &'static str)>>
where
    F: FnMut(&str) -> String,
{
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE approved = FALSE")
        .fetch_one(pool)
        .await?;
    let count = crate::vendor::number_helper::number_with_delimiter_for_locale(count, locale)
        .ok_or_else(|| AppError::Internal(format!("unsupported locale: {locale}")))?;
    Ok(moderation_options(&count, translate))
}

fn moderation_options<F>(pending_user_count: &str, mut translate: F) -> Vec<(String, &'static str)>
where
    F: FnMut(&str) -> String,
{
    let translated =
        |translate: &mut F, status| translate(&format!("admin.accounts.moderation.{status}"));
    let pending = action_view::safe_join(
        &[
            Content::text(translated(&mut translate, "pending")),
            Content::text(format!("({pending_user_count})")),
        ],
        " ",
    );
    vec![
        (translated(&mut translate, "active"), "active"),
        (translated(&mut translate, "silenced"), "silenced"),
        (translated(&mut translate, "disabled"), "disabled"),
        (translated(&mut translate, "suspended"), "suspended"),
        (pending, "pending"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moderation_options_follow_the_rails_order_and_safe_join() {
        let options = moderation_options("12,345", |key| {
            if key.ends_with("pending") {
                "Pending & review".to_owned()
            } else {
                key.rsplit('.').next().unwrap().to_owned()
            }
        });
        assert_eq!(
            options,
            vec![
                ("active".to_owned(), "active"),
                ("silenced".to_owned(), "silenced"),
                ("disabled".to_owned(), "disabled"),
                ("suspended".to_owned(), "suspended"),
                ("Pending &amp; review (12,345)".to_owned(), "pending"),
            ]
        );
    }
}
