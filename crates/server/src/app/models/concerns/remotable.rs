use crate::app::lib::request::{self, Environment, PreparedRequest, Signer};
use crate::support::paperclip::io_adapters::{self, ResponseWithLimit, Staged};
use crate::vendor::addressable_uri::Uri;
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("remote attachment returned HTTP {0}")]
    UnexpectedStatus(u16),
    #[error("remote request failed: {0}")]
    Request(String),
    #[error("{0}")]
    Validation(String),
}

impl Error {
    fn re_raisable(&self) -> bool {
        matches!(self, Error::UnexpectedStatus(_) | Error::Request(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    BlankUrl,
    InvalidUri,
    UnsupportedScheme,
    BlankHost,
}

#[derive(Debug)]
pub enum Outcome {
    Skipped(Skip),
    Downloaded(Box<Staged>),
    Rescued(Error),
    Raised(Error),
}

impl Outcome {
    pub fn clears_existing(&self) -> bool {
        matches!(self, Outcome::Rescued(_) | Outcome::Raised(_))
    }

    pub fn staged(&self) -> Option<&Staged> {
        match self {
            Outcome::Downloaded(staged) => Some(staged),
            _ => None,
        }
    }

    pub fn raised(self) -> Option<Error> {
        match self {
            Outcome::Raised(error) => Some(error),
            _ => None,
        }
    }
}

pub struct Fetch<'a> {
    pub date: &'a str,
    pub environment: &'a Environment,
    pub signer: Option<Signer<'a>>,
}

pub async fn download(
    url: Option<&str>,
    limit: usize,
    suppress_errors: bool,
    fetch: Fetch<'_>,
) -> Outcome {
    let Some(url) = url.filter(|url| !is_blank(url)) else {
        return Outcome::Skipped(Skip::BlankUrl);
    };
    let Ok(parsed) = Uri::parse_str(url).and_then(|uri| uri.normalize()) else {
        return Outcome::Skipped(Skip::InvalidUri);
    };
    if !matches!(parsed.scheme(), Some("http") | Some("https")) {
        return Outcome::Skipped(Skip::UnsupportedScheme);
    }
    if parsed.host().is_none_or(is_blank) {
        return Outcome::Skipped(Skip::BlankHost);
    }

    let url = url.to_owned();
    let date = fetch.date.to_owned();
    let environment = fetch.environment.clone();
    let signer = fetch.signer.cloned();
    let performed = crate::app::lib::request::detached(move || {
        perform(&url, limit, &date, &environment, signer.as_ref())
    })
    .await;
    match performed {
        Ok(staged) => Outcome::Downloaded(Box::new(staged)),
        Err(error) if error.re_raisable() && !suppress_errors => Outcome::Raised(error),
        Err(error) => Outcome::Rescued(error),
    }
}

fn classify(error: request::Error) -> Error {
    match error {
        request::Error::HiddenServiceBlocked => {
            Error::Validation("Instance does not support hidden service connections".to_owned())
        }
        request::Error::PrivateNetworkAddress(host) => {
            Error::Validation(format!("Private network address for {host}"))
        }
        request::Error::ContentLengthExceeded {
            content_length,
            limit,
        } => Error::Validation(format!(
            "Content-Length {content_length} exceeds limit of {limit}"
        )),
        request::Error::BodySizeExceeded { limit } => {
            Error::Validation(format!("Body size exceeds limit of {limit}"))
        }
        request::Error::Uri(inner) => Error::Validation(format!("{inner:?}")),
        other => Error::Request(format!("{other:?}")),
    }
}

fn perform(
    url: &str,
    limit: usize,
    date: &str,
    environment: &Environment,
    signer: Option<Signer<'_>>,
) -> Result<Staged, Error> {
    let request = PreparedRequest::new("get", url, date, None, environment).map_err(classify)?;
    let mut response = request.perform(signer).map_err(classify)?;

    if !(200..300).contains(&response.code) {
        return Err(Error::UnexpectedStatus(response.code));
    }

    let content_length = response.content_length();
    let content_disposition = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-disposition"))
        .map(|(_, value)| value.clone());
    let uri_path = Uri::parse_str(&response.url)
        .ok()
        .map(|uri| uri.path().to_owned())
        .unwrap_or_default();

    let body = match response.body_with_limit(limit) {
        Ok(body) => body,
        Err(error) => return Err(classify(error)),
    };

    io_adapters::stage(&io_adapters::Assigned::Response(ResponseWithLimit {
        body: &body,
        limit,
        content_disposition: content_disposition.as_deref(),
        uri_path: &uri_path,
        content_length,
    }))
    .map_err(|error| Error::Validation(error.to_string()))
}

pub fn should_download(
    current_remote_url: Option<&str>,
    assigned_url: Option<&str>,
    file_name: Option<&str>,
) -> bool {
    !(current_remote_url == assigned_url && file_name.is_some_and(|name| !is_blank(name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::request::Transport;

    fn environment() -> Environment {
        Environment {
            user_agent: "Mastodon/test".to_owned(),
            transport: Transport::default(),
            exceptions: Vec::new(),
        }
    }

    async fn skip(url: Option<&str>) -> Option<Skip> {
        match download(
            url,
            100,
            true,
            Fetch {
                date: "Wed, 21 Oct 2015 07:28:00 GMT",
                environment: &environment(),
                signer: None,
            },
        )
        .await
        {
            Outcome::Skipped(skip) => Some(skip),
            other => panic!("expected a skip, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_gate_refuses_before_any_request_is_made() {
        assert_eq!(skip(None).await, Some(Skip::BlankUrl));
        assert_eq!(skip(Some("")).await, Some(Skip::BlankUrl));
        assert_eq!(skip(Some("   ")).await, Some(Skip::BlankUrl));
        assert_eq!(
            skip(Some("ftp://example.com/x.png")).await,
            Some(Skip::UnsupportedScheme)
        );
        assert_eq!(
            skip(Some("data:image/png;base64,AAAA")).await,
            Some(Skip::UnsupportedScheme)
        );
        assert_eq!(
            skip(Some("/relative.png")).await,
            Some(Skip::UnsupportedScheme)
        );
        assert_eq!(skip(Some("https:///x.png")).await, Some(Skip::BlankHost));
    }

    #[test]
    fn a_skip_never_clears_but_a_failure_does() {
        assert!(!Outcome::Skipped(Skip::BlankUrl).clears_existing());
        assert!(Outcome::Rescued(Error::UnexpectedStatus(404)).clears_existing());
        assert!(Outcome::Raised(Error::UnexpectedStatus(404)).clears_existing());
    }

    #[test]
    fn only_the_first_rescue_clause_re_raises() {
        assert!(Error::UnexpectedStatus(500).re_raisable());
        assert!(Error::Request("boom".into()).re_raisable());
        assert!(!Error::Validation("Body size exceeds limit of 10".into()).re_raisable());
    }

    #[test]
    fn assignment_only_short_circuits_with_an_existing_file() {
        assert!(!should_download(Some("x"), Some("x"), Some("a.png")));
        assert!(should_download(Some("x"), Some("x"), None));
        assert!(should_download(Some("x"), Some("x"), Some("  ")));
        assert!(should_download(Some("x"), Some("y"), Some("a.png")));
    }
}
