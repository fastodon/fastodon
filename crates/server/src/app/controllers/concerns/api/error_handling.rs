use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::app::lib::validation_error_formatter::ValidationError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("record not found")]
    NotFound,

    #[error("{0}")]
    NotFoundWithMessage(String),

    #[error("{0}")]
    Unauthorized(String),

    #[error("{0}")]
    Forbidden(String),

    #[error("{}", crate::app::lib::validation_error_formatter::record_invalid_message(&crate::app::lib::validation_error_formatter::current_locale(), .0))]
    Validation(String),

    #[error("detailed validation error")]
    DetailedValidation(ValidationError),

    #[error("{}", .0.error(&crate::app::lib::validation_error_formatter::current_locale()))]
    RecordInvalid(ValidationError),

    #[error("{0}")]
    RawValidation(String),

    #[error(transparent)]
    Db(#[from] sqlx::Error),

    #[error(transparent)]
    Redis(#[from] redis::RedisError),

    #[error("invalid URI")]
    InvalidUri,

    #[error("{0}")]
    HostValidation(String),

    #[error("This action is not allowed")]
    NotPermitted,

    #[error("Invalid date supplied")]
    InvalidDate,

    #[error("Remote data could not be fetched")]
    RemoteDataUnfetchable,

    #[error("Remote SSL certificate could not be verified")]
    RemoteSslUnverified,

    #[error("There was a temporary problem serving your request, please try again")]
    TemporaryProblem,

    #[error("{0}")]
    InvalidParameter(String),

    #[error("Post would be sent to unexpected accounts")]
    UnexpectedMentions(Vec<i64>),

    #[error("Too many requests")]
    RateLimitExceeded,

    #[error(transparent)]
    Serialization(#[from] serde_json::Error),

    #[error("{0}")]
    Internal(String),

    #[error("{}", crate::vendor::rack::http_status_message(422))]
    InvalidAuthenticityToken,

    #[error("{}", crate::vendor::rack::http_status_message(406))]
    NotAcceptable,

    #[error("{}", crate::vendor::rack::http_status_message(*.0))]
    Status(u16),

    #[error("{0}")]
    ServiceUnavailable(String),

    #[error("{}", translation_error_message(crate::config::i18n::FALLBACK_LOCALE, *.0))]
    TranslationUnavailable(TranslationErrorKey),
}

impl From<crate::models::user_settings::PersistenceError> for AppError {
    fn from(error: crate::models::user_settings::PersistenceError) -> Self {
        match error {
            crate::models::user_settings::PersistenceError::Database(error) => Self::Db(error),
            crate::models::user_settings::PersistenceError::UserNotFound(_) => Self::NotFound,
            error => Self::Internal(error.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationErrorKey {
    QuotaExceeded,
    TooManyRequests,
}

impl TranslationErrorKey {
    pub fn key(self) -> &'static str {
        match self {
            Self::QuotaExceeded => "translation.errors.quota_exceeded",
            Self::TooManyRequests => "translation.errors.too_many_requests",
        }
    }
}

pub fn translation_error_message(locale: &str, key: TranslationErrorKey) -> &'static str {
    crate::app::controllers::controllers_i18n::t(locale, key.key())
}

impl AppError {
    pub fn localized(self, locale: &str) -> Self {
        match self {
            Self::TranslationUnavailable(key) => {
                Self::ServiceUnavailable(translation_error_message(locale, key).to_owned())
            }
            other => other,
        }
    }
}

impl From<crate::app::lib::delivery_failure_tracker::Error> for AppError {
    fn from(error: crate::app::lib::delivery_failure_tracker::Error) -> Self {
        use crate::app::lib::delivery_failure_tracker::Error;
        match error {
            Error::Database(error) => AppError::Db(error),
            Error::Redis(error) => AppError::Redis(error),
            Error::Application(error) => error,
            other => AppError::Internal(other.to_string()),
        }
    }
}

impl From<crate::app::lib::attachment_batch::Error> for AppError {
    fn from(error: crate::app::lib::attachment_batch::Error) -> Self {
        AppError::Internal(error.to_string())
    }
}

impl From<crate::app::lib::translation_service::Error> for AppError {
    fn from(error: crate::app::lib::translation_service::Error) -> Self {
        use crate::app::lib::translation_service::Error;
        match error {
            Error::NotConfigured => Self::Status(404),
            Error::QuotaExceeded => {
                Self::TranslationUnavailable(TranslationErrorKey::QuotaExceeded)
            }
            Error::TooManyRequests => {
                Self::TranslationUnavailable(TranslationErrorKey::TooManyRequests)
            }
            Error::UnexpectedResponse => Self::Status(503),
            other => Self::Internal(other.to_string()),
        }
    }
}

impl From<crate::vendor::addressable_uri::Error> for AppError {
    fn from(_: crate::vendor::addressable_uri::Error) -> Self {
        Self::InvalidUri
    }
}

impl From<crate::app::lib::request::Error> for AppError {
    fn from(error: crate::app::lib::request::Error) -> Self {
        match error {
            host_error @ crate::app::lib::request::Error::HiddenServiceBlocked
            | host_error @ crate::app::lib::request::Error::PrivateNetworkAddress(_) => {
                Self::HostValidation(host_error.message())
            }
            other => Self::Internal(other.message()),
        }
    }
}

impl From<crate::app::helpers::json_ld_helper::FetchError> for AppError {
    fn from(error: crate::app::helpers::json_ld_helper::FetchError) -> Self {
        match error {
            crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(code) => {
                Self::Internal(format!("unexpected response: HTTP {code}"))
            }
            crate::app::helpers::json_ld_helper::FetchError::Request(error) => error.into(),
        }
    }
}

impl From<crate::support::paperclip::storage::Error> for AppError {
    fn from(error: crate::support::paperclip::storage::Error) -> Self {
        match error {
            crate::support::paperclip::storage::Error::Http(_) => Self::TemporaryProblem,
            other => Self::Internal(other.to_string()),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if let AppError::DetailedValidation(error) = self {
            let locale = crate::app::lib::validation_error_formatter::current_locale();
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(error.as_json(&locale)),
            )
                .into_response();
        }

        let (status, message) = match self {
            AppError::NotFound => (StatusCode::NOT_FOUND, "Record not found".to_owned()),
            AppError::NotFoundWithMessage(message) => (StatusCode::NOT_FOUND, message),
            AppError::Unauthorized(message) => (StatusCode::UNAUTHORIZED, message),
            AppError::Forbidden(message) => (StatusCode::FORBIDDEN, message),
            AppError::Validation(message) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                crate::app::lib::validation_error_formatter::record_invalid_message(
                    &crate::app::lib::validation_error_formatter::current_locale(),
                    &message,
                ),
            ),
            AppError::RecordInvalid(error) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                error.error(&crate::app::lib::validation_error_formatter::current_locale()),
            ),
            AppError::RawValidation(message) => (StatusCode::UNPROCESSABLE_ENTITY, message),
            AppError::NotPermitted => (
                StatusCode::FORBIDDEN,
                "This action is not allowed".to_owned(),
            ),
            AppError::InvalidDate => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Invalid date supplied".to_owned(),
            ),
            AppError::RemoteDataUnfetchable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Remote data could not be fetched".to_owned(),
            ),
            AppError::RemoteSslUnverified => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Remote SSL certificate could not be verified".to_owned(),
            ),
            AppError::TemporaryProblem => (
                StatusCode::SERVICE_UNAVAILABLE,
                "There was a temporary problem serving your request, please try again".to_owned(),
            ),
            AppError::InvalidParameter(message) => (StatusCode::BAD_REQUEST, message),
            AppError::UnexpectedMentions(_) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Post would be sent to unexpected accounts".to_owned(),
            ),
            AppError::RateLimitExceeded => (
                StatusCode::TOO_MANY_REQUESTS,
                crate::app::controllers::controllers_i18n::t(
                    &crate::app::controllers::concerns::localized::current_locale_from_process(),
                    "errors.429",
                )
                .to_owned(),
            ),
            AppError::DetailedValidation(_) => unreachable!("handled above"),
            AppError::Db(sqlx::Error::RowNotFound) => {
                (StatusCode::NOT_FOUND, "Record not found".to_owned())
            }
            AppError::Db(ref error) if is_unique_violation(error) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Duplicate record".to_owned(),
            ),
            AppError::Db(error) => {
                tracing::error!(%error, "database error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::Redis(error) => {
                tracing::error!(%error, "redis error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::InvalidUri => {
                tracing::error!("unrescued invalid URI");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::HostValidation(error) => {
                tracing::error!(%error, "unrescued host validation error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::Serialization(error) => {
                tracing::error!(%error, "serialization error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::Internal(error) => {
                tracing::error!(%error, "internal application error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_owned(),
                )
            }
            AppError::InvalidAuthenticityToken => (
                StatusCode::UNPROCESSABLE_ENTITY,
                crate::vendor::rack::http_status_message(422).to_owned(),
            ),
            AppError::NotAcceptable => (
                StatusCode::NOT_ACCEPTABLE,
                crate::vendor::rack::http_status_message(406).to_owned(),
            ),
            AppError::Status(code) => (
                StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                crate::vendor::rack::http_status_message(code).to_owned(),
            ),
            AppError::ServiceUnavailable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            AppError::TranslationUnavailable(key) => (
                StatusCode::SERVICE_UNAVAILABLE,
                translation_error_message(crate::config::i18n::FALLBACK_LOCALE, key).to_owned(),
            ),
        };

        crate::app::controllers::concerns::api::error_handling::json_error(status, message)
    }
}

impl From<ValidationError> for AppError {
    fn from(error: ValidationError) -> Self {
        Self::DetailedValidation(error)
    }
}

pub const UNIQUE_VIOLATION: &str = "23505";

/// `render json: { error: message }, status:`.
pub fn json_error(status: StatusCode, message: impl serde::Serialize) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

pub fn is_unique_violation(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => database.code().as_deref() == Some(UNIQUE_VIOLATION),
        _ => false,
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::validation_error_formatter::Entry;

    #[tokio::test]
    async fn detailed_validation_is_wired_to_the_422_http_body() {
        let error = ValidationError::record_invalid(
            "user",
            &[Entry::new("account", "username", "blank").nested("user", "account")],
        )
        .with_aliases(vec![("account.username".to_owned(), "username".to_owned())]);

        let response = AppError::from(error).into_response();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({
                "error": "Validation failed: Username can't be blank",
                "details": {
                    "username": [{
                        "error": "ERR_BLANK",
                        "description": "can't be blank"
                    }]
                }
            })
        );
    }
}
