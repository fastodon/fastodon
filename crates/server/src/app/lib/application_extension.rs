use sqlx::PgPool;

pub const APP_NAME_LIMIT: usize = 60;
pub const APP_REDIRECT_URI_LIMIT: usize = 2_000;
pub const APP_WEBSITE_LIMIT: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationError {
    NameTooLong,
    RedirectUriTooLong,
    WebsiteInvalid,
    WebsiteTooLong,
}

impl ValidationError {
    pub fn attribute(self) -> &'static str {
        match self {
            Self::NameTooLong => "name",
            Self::RedirectUriTooLong => "redirect_uri",
            Self::WebsiteInvalid | Self::WebsiteTooLong => "website",
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::NameTooLong | Self::RedirectUriTooLong | Self::WebsiteTooLong => "too_long",
            Self::WebsiteInvalid => "invalid",
        }
    }
}

pub fn validate(name: &str, redirect_uri: &str, website: Option<&str>) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    if name.chars().count() > APP_NAME_LIMIT {
        errors.push(ValidationError::NameTooLong);
    }
    if redirect_uri.chars().count() > APP_REDIRECT_URI_LIMIT {
        errors.push(ValidationError::RedirectUriTooLong);
    }

    if let Some(website) = website.filter(|value| !value.trim().is_empty()) {
        if !crate::validators::url::is_compliant(website) {
            errors.push(ValidationError::WebsiteInvalid);
        }
        if website.chars().count() > APP_WEBSITE_LIMIT {
            errors.push(ValidationError::WebsiteTooLong);
        }
    }
    errors
}

#[derive(Debug, thiserror::Error)]
pub enum PersistenceError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
}

pub async fn created_user_ids(pool: &PgPool, application_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM users WHERE created_by_application_id = $1 ORDER BY id")
        .bind(application_id)
        .fetch_all(pool)
        .await
}

pub async fn close_streaming_sessions(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    application_id: i64,
    resource_owner_id: Option<i64>,
) -> Result<Vec<i64>, PersistenceError> {
    let token_ids: Vec<i64> = match resource_owner_id {
        Some(resource_owner_id) => {
            sqlx::query_scalar(
                "SELECT id FROM oauth_access_tokens
             WHERE application_id = $1 AND resource_owner_id = $2 ORDER BY id",
            )
            .bind(application_id)
            .bind(resource_owner_id)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_scalar(
                "SELECT id FROM oauth_access_tokens WHERE application_id = $1 ORDER BY id",
            )
            .bind(application_id)
            .fetch_all(pool)
            .await?
        }
    };

    crate::app::lib::access_token_extension::publish_kills(redis, &token_ids).await?;
    Ok(token_ids)
}

pub async fn destroy(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    application_id: i64,
) -> Result<(), PersistenceError> {
    close_streaming_sessions(pool, redis, application_id, None).await?;
    sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(application_id)
        .execute(pool)
        .await?;
    Ok(())
}

const ASCII_WHITESPACE: [char; 6] = [' ', '\t', '\n', '\u{b}', '\u{c}', '\r'];

use crate::vendor::ruby_string::strip as ruby_strip;

pub fn confirmation_redirect_uri(redirect_uri: &str) -> Option<String> {
    if redirect_uri.is_empty() {
        return None;
    }
    let first_line = match redirect_uri.find('\n') {
        Some(index) => &redirect_uri[..=index],
        None => redirect_uri,
    };
    Some(ruby_strip(first_line).to_owned())
}

pub fn redirect_uris(redirect_uri: &str) -> Vec<String> {
    redirect_uri
        .split(ASCII_WHITESPACE)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_takes_first_stripped_line() {
        assert_eq!(
            confirmation_redirect_uri("https://a.example\nhttps://b.example").as_deref(),
            Some("https://a.example")
        );
        assert_eq!(
            confirmation_redirect_uri("  https://a.example  ").as_deref(),
            Some("https://a.example")
        );
        assert_eq!(
            confirmation_redirect_uri("\nhttps://b").as_deref(),
            Some("")
        );
    }

    #[test]
    fn blank_redirect_uri_is_none_not_a_crash() {
        assert_eq!(confirmation_redirect_uri(""), None);
    }

    #[test]
    fn redirect_uris_awk_split() {
        assert_eq!(
            redirect_uris("https://a.example\nhttps://b.example"),
            ["https://a.example", "https://b.example"]
        );
        assert_eq!(
            redirect_uris("  https://a.example   https://b.example  "),
            ["https://a.example", "https://b.example"]
        );
        assert_eq!(redirect_uris(""), Vec::<String>::new());
        assert_eq!(redirect_uris("a\u{a0}b"), ["a\u{a0}b"]);
    }
}
