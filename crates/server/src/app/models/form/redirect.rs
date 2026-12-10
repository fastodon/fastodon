use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Redirect {
    pub acct: Option<String>,
    pub current_password: Option<String>,
    pub current_username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    AcctBlank,
    AcctInvalidDomain,
    NotFound(String),
    AlreadyMoved(String),
    MoveToSelf(String),
    CurrentPasswordInvalid,
    CurrentUsernameInvalid,
}

impl Error {
    pub fn attribute(&self) -> &'static str {
        match self {
            Self::CurrentPasswordInvalid => "current_password",
            Self::CurrentUsernameInvalid => "current_username",
            _ => "acct",
        }
    }

    pub fn message(&self, blank: &str, invalid: &str) -> String {
        match self {
            Self::AcctBlank => blank.to_owned(),
            Self::AcctInvalidDomain
            | Self::CurrentPasswordInvalid
            | Self::CurrentUsernameInvalid => invalid.to_owned(),
            Self::NotFound(message) | Self::AlreadyMoved(message) | Self::MoveToSelf(message) => {
                message.clone()
            }
        }
    }
}

pub fn normalize_acct(acct: Option<&str>) -> String {
    let value = acct.unwrap_or_default().trim();
    value.strip_prefix('@').unwrap_or(value).to_owned()
}

pub fn normalize_current_username(value: &str) -> String {
    let trimmed = value.trim();
    trimmed.strip_prefix('@').unwrap_or(trimmed).to_owned()
}

pub struct Messages<'a> {
    pub not_found: &'a str,
    pub already_moved: &'a str,
    pub move_to_self: &'a str,
}

pub fn validate(
    acct: &str,
    account_id: i64,
    account_moved_to: Option<i64>,
    target_account_id: Option<i64>,
    messages: &Messages<'_>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if is_blank(acct) {
        errors.push(Error::AcctBlank);
    }
    if let Some(false) = crate::validators::domain_validator::is_compliant_acct(acct) {
        errors.push(Error::AcctInvalidDomain);
    }
    match target_account_id {
        None => errors.push(Error::NotFound(messages.not_found.to_owned())),
        Some(target) => {
            if account_moved_to == Some(target) {
                errors.push(Error::AlreadyMoved(messages.already_moved.to_owned()));
            }
            if account_id == target {
                errors.push(Error::MoveToSelf(messages.move_to_self.to_owned()));
            }
        }
    }
    errors
}
