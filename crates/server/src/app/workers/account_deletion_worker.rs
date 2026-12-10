use crate::app::services::delete_account_service::{self, Context, Options};
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::ruby_json::truthy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arguments {
    pub reserve_username: bool,
    pub skip_activitypub: bool,
}

impl Default for Arguments {
    fn default() -> Self {
        Self {
            reserve_username: true,
            skip_activitypub: false,
        }
    }
}

impl Arguments {
    pub fn from_options(options: Option<&serde_json::Value>) -> Self {
        let defaults = Self::default();
        let Some(options) = options.and_then(serde_json::Value::as_object) else {
            return defaults;
        };
        Self {
            reserve_username: options
                .get("reserve_username")
                .map_or(defaults.reserve_username, truthy),
            skip_activitypub: options
                .get("skip_activitypub")
                .map_or(defaults.skip_activitypub, truthy),
        }
    }
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
    arguments: Arguments,
) -> AppResult<()> {
    let mut account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    if !account.decision(false).is_unavailable() {
        return Ok(());
    }

    delete_account_service::call(
        context,
        storage,
        &mut account,
        &Options {
            reserve_email: false,
            reserve_username: arguments.reserve_username,
            skip_activitypub: arguments.skip_activitypub,
            ..Options::default()
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_absent_option_hash_reserves_the_username_and_federates() {
        assert_eq!(
            Arguments::from_options(None),
            Arguments {
                reserve_username: true,
                skip_activitypub: false,
            }
        );
    }

    #[test]
    fn the_two_flags_are_read_out_of_the_hash() {
        let options = json!({ "reserve_username": false, "skip_activitypub": true });
        assert_eq!(
            Arguments::from_options(Some(&options)),
            Arguments {
                reserve_username: false,
                skip_activitypub: true,
            }
        );
    }

    #[test]
    fn only_nil_and_false_are_falsey() {
        let options = json!({ "reserve_username": 0, "skip_activitypub": "" });
        assert_eq!(
            Arguments::from_options(Some(&options)),
            Arguments {
                reserve_username: true,
                skip_activitypub: true,
            }
        );

        let options = json!({ "reserve_username": null });
        assert!(!Arguments::from_options(Some(&options)).reserve_username);
    }
}
