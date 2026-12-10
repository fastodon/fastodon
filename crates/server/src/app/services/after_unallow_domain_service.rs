use crate::app::services::delete_account_service::{self, Context};
use crate::error::AppResult;
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::ruby_string::is_blank;

pub async fn call(context: &mut Context<'_>, storage: &Storage<'_>, domain: &str) -> AppResult<()> {
    if is_blank(domain) {
        return Ok(());
    }

    for batch in remote_account_ids(context, domain).await?.chunks(1_000) {
        for mut found in account::find_by_ids(context.pool, batch).await? {
            delete_account_service::call(
                context,
                storage,
                &mut found,
                &delete_account_service::Options {
                    reserve_username: false,
                    ..delete_account_service::Options::default()
                },
            )
            .await?;
        }
    }

    Ok(())
}

pub async fn remote_account_ids(context: &Context<'_>, domain: &str) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM accounts WHERE domain IS NOT NULL AND domain = $1 ORDER BY id ASC",
    )
    .bind(domain)
    .fetch_all(context.pool)
    .await?)
}
