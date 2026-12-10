use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::{self, MediaKind};
use crate::models::concerns::attachmentable::Storage;
use crate::models::concerns::remotable::{Error, Fetch};
use crate::models::domain_block;

pub async fn perform(
    pool: &PgPool,
    storage: &Storage<'_>,
    account_id: i64,
    kind: MediaKind,
    fetch: Fetch<'_>,
) -> AppResult<()> {
    let mut account = match account::find(pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    if account.decision(false).is_suspended() {
        return Ok(());
    }

    if domain_block::rule_for_db(pool, account.domain.as_deref())
        .await?
        .is_some_and(|rule| rule.reject_media)
    {
        return Ok(());
    }

    let (remote_url, file_name, limit) = match kind {
        MediaKind::Avatar => (
            account.avatar_remote_url.clone(),
            account.avatar_file_name.clone(),
            account::AVATAR_LIMIT as usize,
        ),
        MediaKind::Header => (
            Some(account.header_remote_url.clone()),
            account.header_file_name.clone(),
            account::HEADER_LIMIT as usize,
        ),
    };

    if crate::vendor::ruby_string::is_nil_or_blank(remote_url.as_deref())
        || !crate::vendor::ruby_string::is_nil_or_blank(file_name.as_deref())
    {
        return Ok(());
    }

    let assignment =
        account::assign_remote_media(&mut account, kind, remote_url.as_deref(), limit, fetch).await;

    if let Some(error) = assignment.raised {
        return redownload_error(error);
    }

    account::save_full_with_optional_media(pool, &mut account).await?;

    if let Some(staged) = assignment.staged {
        let _ = account::write_staged_media(&account, &staged, storage).await;
    }

    Ok(())
}

fn redownload_error(error: Error) -> AppResult<()> {
    match error {
        Error::UnexpectedStatus(code)
            if crate::app::helpers::json_ld_helper::response_error_unsalvageable(code) =>
        {
            Ok(())
        }
        error => Err(AppError::Internal(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_responses_stop_retrying_while_temporary_failures_continue() {
        assert!(redownload_error(Error::UnexpectedStatus(404)).is_ok());
        assert!(redownload_error(Error::UnexpectedStatus(501)).is_ok());
        assert!(redownload_error(Error::UnexpectedStatus(401)).is_err());
        assert!(redownload_error(Error::UnexpectedStatus(500)).is_err());
        assert!(redownload_error(Error::Request("failed".to_owned())).is_err());
    }
}
