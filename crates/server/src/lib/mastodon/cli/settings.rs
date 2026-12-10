use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::vendor::psych::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationsMode {
    Open,
    Approved,
    None,
}

impl RegistrationsMode {
    fn value(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Approved => "approved",
            Self::None => "none",
        }
    }
}

pub async fn registrations(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings_prefix: &str,
    mode: RegistrationsMode,
    require_reason: Option<bool>,
) -> AppResult<()> {
    for (key, value) in assignments(mode, require_reason) {
        crate::models::setting::write(pool, redis, settings_prefix, key, &value).await?;
    }
    Ok(())
}

fn assignments(
    mode: RegistrationsMode,
    require_reason: Option<bool>,
) -> Vec<(&'static str, Value)> {
    let mut values = vec![("registrations_mode", Value::Str(mode.value().to_owned()))];
    if let Some(require_reason) = require_reason {
        values.push(("require_invite_text", Value::Bool(require_reason)));
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_commands_write_only_the_ruby_assignments() {
        assert_eq!(
            assignments(RegistrationsMode::Open, None),
            vec![("registrations_mode", Value::Str("open".to_owned()))]
        );
        assert_eq!(
            assignments(RegistrationsMode::Approved, Some(true)),
            vec![
                ("registrations_mode", Value::Str("approved".to_owned())),
                ("require_invite_text", Value::Bool(true)),
            ]
        );
        assert_eq!(
            assignments(RegistrationsMode::None, None),
            vec![("registrations_mode", Value::Str("none".to_owned()))]
        );
    }
}
