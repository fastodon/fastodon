use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::browser_detection::{self, Detection};

pub const AUTHENTICATION_METHODS: [&str; 5] =
    ["password", "otp", "webauthn", "sign_in_token", "omniauth"];
pub const COLUMNS: &str = "id, authentication_method, created_at, failure_reason, ip::text AS ip, \
                           provider, success, user_agent, user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LoginActivity {
    pub id: i64,
    pub authentication_method: Option<String>,
    pub created_at: Option<NaiveDateTime>,
    pub failure_reason: Option<String>,
    pub ip: Option<String>,
    pub provider: Option<String>,
    pub success: Option<bool>,
    pub user_agent: Option<String>,
    pub user_id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewLoginActivity {
    pub authentication_method: Option<String>,
    pub failure_reason: Option<String>,
    pub ip: Option<String>,
    pub provider: Option<String>,
    pub success: Option<bool>,
    pub user_agent: Option<String>,
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    AuthenticationMethodInvalid,
    UserMissing,
}

pub const MODEL_NAME: &str = "login_activity";

impl crate::app::lib::validation_error_formatter::ToEntry for ValidationError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AuthenticationMethodInvalid => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "authentication_method",
                    "inclusion",
                )
            }
            Self::UserMissing => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "user", "required",
            ),
        }
    }
}

pub fn validation_errors(
    authentication_method: Option<&str>,
    user_id: Option<i64>,
    user_exists: bool,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if !authentication_method.is_some_and(|method| AUTHENTICATION_METHODS.contains(&method)) {
        errors.push(ValidationError::AuthenticationMethodInvalid);
    }
    if user_id.is_none() || !user_exists {
        errors.push(ValidationError::UserMissing);
    }
    errors
}

fn validation_error(errors: &[ValidationError]) -> Option<AppError> {
    crate::app::lib::validation_error_formatter::validation_if_any(errors)
}

impl LoginActivity {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM login_activities WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub fn detection(&self) -> Result<Detection, browser_detection::Error> {
        Detection::new(self.user_agent.as_deref())
    }

    pub fn browser(&self) -> Result<&'static str, browser_detection::Error> {
        Ok(self.detection()?.browser())
    }

    pub fn platform(&self) -> Result<&'static str, browser_detection::Error> {
        Ok(self.detection()?.platform())
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM login_activities WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

impl NewLoginActivity {
    pub async fn create(self, pool: &PgPool) -> AppResult<LoginActivity> {
        let user_exists = match self.user_id {
            Some(user_id) => {
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
                    .bind(user_id)
                    .fetch_one(pool)
                    .await?
            }
            None => false,
        };
        let errors = validation_errors(
            self.authentication_method.as_deref(),
            self.user_id,
            user_exists,
        );
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }
        let user_agent = browser_detection::normalize_user_agent(self.user_agent.as_deref());
        Ok(
            sqlx::query_as::<_, LoginActivity>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO login_activities \
             (authentication_method, failure_reason, ip, provider, success, user_agent, user_id, \
              created_at) \
             VALUES ($1, $2, $3::inet, $4, $5, $6, $7, (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
            )))
            .bind(self.authentication_method.as_deref())
            .bind(self.failure_reason.as_deref())
            .bind(self.ip.as_deref().filter(|value| !is_blank(value)))
            .bind(self.provider.as_deref())
            .bind(self.success)
            .bind(user_agent)
            .bind(self.user_id)
            .fetch_one(pool)
            .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_validation_and_browser_concern_match_the_model() {
        for method in AUTHENTICATION_METHODS {
            assert!(validation_errors(Some(method), Some(1), true).is_empty());
        }
        assert_eq!(
            validation_errors(None, None, false),
            [
                ValidationError::AuthenticationMethodInvalid,
                ValidationError::UserMissing
            ]
        );
        assert_eq!(
            validation_errors(Some("magic"), Some(1), true),
            [ValidationError::AuthenticationMethodInvalid]
        );

        let activity = LoginActivity {
            id: 1,
            authentication_method: Some("password".to_owned()),
            created_at: None,
            failure_reason: None,
            ip: None,
            provider: None,
            success: Some(true),
            user_agent: Some("Mozilla/5.0 (Macintosh) Safari/605.1.15".to_owned()),
            user_id: 2,
        };
        assert_eq!(activity.browser().unwrap(), "safari");
        assert_eq!(activity.platform().unwrap(), "mac");
        assert_eq!(browser_detection::normalize_user_agent(None), "");
    }
}
