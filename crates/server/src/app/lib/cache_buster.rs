use crate::app::lib::request::{self, Environment, PreparedRequest};
use crate::app::lib::request_pool::{RequestPool, RequestPoolError};
use crate::config::cache_buster::CacheBusterConfig;
use crate::vendor::addressable_uri::{self, Uri};

pub const DEFAULT_HTTP_METHOD: &str = "GET";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Uri(addressable_uri::Error),
    Site,
    Timeout,
    Request(request::Error),
}

impl From<RequestPoolError> for Error {
    fn from(error: RequestPoolError) -> Self {
        match error {
            RequestPoolError::Timeout => Error::Timeout,
            RequestPoolError::Request(error) => Error::Request(error),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheBuster {
    secret_header: Option<String>,
    secret: Option<String>,
    http_method: String,
}

impl CacheBuster {
    pub fn new(config: &CacheBusterConfig) -> Self {
        Self {
            secret_header: config.secret_header.clone(),
            secret: config.secret.clone(),
            http_method: config
                .http_method
                .clone()
                .unwrap_or_else(|| DEFAULT_HTTP_METHOD.to_owned()),
        }
    }

    pub fn bust(
        &self,
        pool: &RequestPool,
        environment: &Environment,
        date: &str,
        url: &str,
    ) -> Result<u16, Error> {
        let site = Uri::parse_str(url)
            .map_err(Error::Uri)?
            .normalized_site()
            .ok_or(Error::Site)?;

        let code = pool.with(&site, |client| {
            let request = self.build_request(url, date, environment)?;
            request.perform_with(client, None, |response| response.code)
        })?;
        Ok(code)
    }

    fn build_request(
        &self,
        url: &str,
        date: &str,
        environment: &Environment,
    ) -> Result<PreparedRequest, request::Error> {
        let mut request = PreparedRequest::new(
            &self.http_method.to_lowercase(),
            url,
            date,
            None,
            environment,
        )?;
        if let (Some(header), Some(secret)) = (
            self.secret_header.as_deref().filter(|it| !it.is_empty()),
            self.secret.as_deref().filter(|it| !it.is_empty()),
        ) {
            request.add_headers(header, secret);
        }
        Ok(request)
    }
}
