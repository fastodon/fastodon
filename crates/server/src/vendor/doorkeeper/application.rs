use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::application_extension;
use crate::error::{AppError, AppResult};
use crate::vendor::doorkeeper::{self, RedirectUriError};

pub const COLUMNS: &str = "id, confidential, created_at, name, owner_id, owner_type, \
                           redirect_uri, scopes, secret, superapp, uid, updated_at, website";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Application {
    pub id: i64,
    pub confidential: bool,
    pub created_at: Option<NaiveDateTime>,
    pub name: String,
    pub owner_id: Option<i64>,
    pub owner_type: Option<String>,
    pub redirect_uri: String,
    pub scopes: String,
    pub secret: String,
    pub superapp: bool,
    pub uid: String,
    pub updated_at: Option<NaiveDateTime>,
    pub website: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewApplication {
    pub name: String,
    pub redirect_uri: String,
    pub scopes: String,
    pub website: Option<String>,
    pub owner_id: Option<i64>,
    pub owner_type: Option<String>,
    pub confidential: bool,
    pub superapp: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NameBlank,
    Extension(application_extension::ValidationError),
    RedirectUri(RedirectUriError),
    ScopesNotMatchConfigured,
}

pub const MODEL_NAME: &str = "doorkeeper/application";

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::NameBlank => "name",
            Self::Extension(error) => error.attribute(),
            Self::RedirectUri(_) => "redirect_uri",
            Self::ScopesNotMatchConfigured => "scopes",
        }
    }

    pub fn entry(&self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::NameBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "name", "blank")
            }
            Self::Extension(error) => match error.kind() {
                "too_long" => crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    error.attribute(),
                    "too_long",
                )
                .counting(extension_limit(error.attribute())),
                kind => crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    error.attribute(),
                    kind,
                ),
            },
            Self::RedirectUri(error) => error.entry(),
            Self::ScopesNotMatchConfigured => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "scopes",
                    "not_match_configured",
                )
            }
        }
    }

    pub fn message(&self) -> String {
        self.entry()
            .full_message(&crate::app::lib::validation_error_formatter::current_locale())
    }
}

fn extension_limit(attribute: &str) -> i64 {
    let limit = match attribute {
        "name" => application_extension::APP_NAME_LIMIT,
        "redirect_uri" => application_extension::APP_REDIRECT_URI_LIMIT,
        _ => application_extension::APP_WEBSITE_LIMIT,
    };
    limit as i64
}

pub fn validate(new: &NewApplication) -> Vec<Error> {
    let mut errors = Vec::new();

    if is_blank(&new.name) {
        errors.push(Error::NameBlank);
    }

    for error in doorkeeper::validate_redirect_uri(&new.redirect_uri) {
        errors.push(Error::RedirectUri(error));
    }

    if !is_blank(&new.scopes) && !doorkeeper::scopes_match_configured(&new.scopes) {
        errors.push(Error::ScopesNotMatchConfigured);
    }

    for error in
        application_extension::validate(&new.name, &new.redirect_uri, new.website.as_deref())
    {
        errors.push(Error::Extension(error));
    }

    errors
}

pub fn validation_error(errors: &[Error]) -> Option<AppError> {
    let first = errors.first()?;
    Some(crate::app::lib::validation_error_formatter::validation(&[
        first.entry(),
    ]))
}

/// `application&.name`.
pub async fn name_of(pool: &PgPool, id: Option<i64>) -> AppResult<Option<String>> {
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT name FROM oauth_applications WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

impl Application {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "oauth_applications", COLUMNS, id).await
    }

    pub async fn find_by_id(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        crate::models::application_record::find_by_id(pool, "oauth_applications", COLUMNS, id).await
    }

    pub async fn create(pool: &PgPool, new: &NewApplication) -> AppResult<Self> {
        let new = &NewApplication {
            scopes: doorkeeper::scopes_from_string(&new.scopes).join(" "),
            ..new.clone()
        };
        let errors = validate(new);
        if let Some(error) = validation_error(&errors) {
            return Err(error);
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO oauth_applications \
             (name, redirect_uri, scopes, website, owner_id, owner_type, confidential, \
              superapp, uid, secret, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, \
                     (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(&new.name)
        .bind(&new.redirect_uri)
        .bind(&new.scopes)
        .bind(&new.website)
        .bind(new.owner_id)
        .bind(&new.owner_type)
        .bind(new.confidential)
        .bind(new.superapp)
        .bind(doorkeeper::unique_token())
        .bind(doorkeeper::unique_token())
        .fetch_one(pool)
        .await?)
    }

    pub fn scope_list(&self) -> Vec<String> {
        doorkeeper::scopes_from_string(&self.scopes)
    }

    pub fn redirect_uris(&self) -> Vec<String> {
        application_extension::redirect_uris(&self.redirect_uri)
    }

    pub fn confirmation_redirect_uri(&self) -> Option<String> {
        application_extension::confirmation_redirect_uri(&self.redirect_uri)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(name: &str, redirect_uri: &str, scopes: &str) -> NewApplication {
        NewApplication {
            name: name.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
            scopes: scopes.to_owned(),
            confidential: true,
            ..NewApplication::default()
        }
    }

    #[test]
    fn a_valid_application_reports_no_errors() {
        assert!(validate(&new("Test app", "urn:ietf:wg:oauth:2.0:oob", "read write")).is_empty());
    }

    #[test]
    fn each_failure_carries_the_rails_full_message() {
        assert_eq!(
            validation_error(&validate(&new("", "urn:ietf:wg:oauth:2.0:oob", "read")))
                .unwrap()
                .to_string(),
            "Validation failed: Application name can't be blank"
        );
        assert_eq!(
            validate(&new("app", "", "read"))[0].message(),
            "Redirect URI can't be blank"
        );
        assert_eq!(
            validate(&new("app", "urn:ietf:wg:oauth:2.0:oob", "read bogus"))[0].message(),
            "Scopes doesn't match those configured on the server."
        );
        assert_eq!(
            validate(&new(
                &"a".repeat(application_extension::APP_NAME_LIMIT + 1),
                "urn:ietf:wg:oauth:2.0:oob",
                "read"
            ))
            .last()
            .unwrap()
            .message(),
            "Application name is too long (maximum is 60 characters)"
        );
    }

    #[test]
    fn a_blank_scope_string_skips_the_configured_check() {
        assert!(validate(&new("app", "urn:ietf:wg:oauth:2.0:oob", "")).is_empty());
    }
}
