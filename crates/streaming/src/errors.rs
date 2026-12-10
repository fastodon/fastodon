use std::fmt;

pub const UNEXPECTED_ERROR_MESSAGE: &str = "An unexpected error occurred";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamingError {
    Request(String),
    Authentication(String),
    Internal(String),
}

impl StreamingError {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Request(_) => "RequestError",
            Self::Authentication(_) => "AuthenticationError",
            Self::Internal(_) => "InternalError",
        }
    }

    pub fn status(&self) -> u16 {
        match self {
            Self::Request(_) => 400,
            Self::Authentication(_) => 401,
            Self::Internal(_) => 500,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Request(message) | Self::Authentication(message) => message,
            Self::Internal(_) => UNEXPECTED_ERROR_MESSAGE,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Request(message) | Self::Authentication(message) | Self::Internal(message) => {
                message
            }
        }
    }
}

impl fmt::Display for StreamingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for StreamingError {}

pub fn extract_status_and_message(err: Option<&StreamingError>) -> (u16, String) {
    match err {
        Some(err) => (err.status(), err.message().to_string()),
        None => (500, UNEXPECTED_ERROR_MESSAGE.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_error_is_400() {
        let err = StreamingError::Request("Invalid stream type".to_string());
        assert_eq!(err.status(), 400);
        assert_eq!(err.name(), "RequestError");
        assert_eq!(
            extract_status_and_message(Some(&err)),
            (400, "Invalid stream type".to_string())
        );
    }

    #[test]
    fn authentication_error_is_401() {
        let err = StreamingError::Authentication("Invalid access token".to_string());
        assert_eq!(err.status(), 401);
        assert_eq!(err.name(), "AuthenticationError");
        assert_eq!(
            extract_status_and_message(Some(&err)),
            (401, "Invalid access token".to_string())
        );
    }

    #[test]
    fn internal_errors_are_500_and_do_not_leak_their_detail() {
        let err = StreamingError::Internal("connection refused to db:5432".to_string());
        assert_eq!(err.status(), 500);
        assert_eq!(err.message(), UNEXPECTED_ERROR_MESSAGE);
        assert_eq!(err.detail(), "connection refused to db:5432");
        assert_eq!(
            extract_status_and_message(Some(&err)),
            (500, UNEXPECTED_ERROR_MESSAGE.to_string())
        );
    }

    #[test]
    fn unknown_errors_do_not_leak_their_message() {
        assert_eq!(
            extract_status_and_message(None),
            (500, UNEXPECTED_ERROR_MESSAGE.to_string())
        );
    }
}
