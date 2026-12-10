use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers::concerns::bulk_mailing_concern;
use crate::app::workers::user_mail_delivery::Action;
use crate::error::{AppError, AppResult};
use crate::models::terms_of_service::TermsOfService;

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    terms_of_service_id: i64,
    default_locale: &str,
) -> AppResult<()> {
    let terms = match TermsOfService::find(pool, terms_of_service_id).await {
        Ok(terms) => terms,
        Err(AppError::NotFound) | Err(AppError::Db(sqlx::Error::RowNotFound)) => return Ok(()),
        Err(error) => return Err(error),
    };

    let interstitial_ids = terms.scope_for_interstitial(pool).await?;
    if !interstitial_ids.is_empty() {
        sqlx::query("UPDATE users SET require_tos_interstitial = TRUE WHERE id = ANY($1)")
            .bind(&interstitial_ids)
            .execute(pool)
            .await?;
    }

    let user_ids = terms.scope_for_notification(pool).await?;

    bulk_mailing_concern::push_bulk_mailer(
        pool,
        redis,
        &user_ids,
        |_| Action::TermsOfServiceChanged {
            terms_of_service_id,
        },
        default_locale,
    )
    .await
}
