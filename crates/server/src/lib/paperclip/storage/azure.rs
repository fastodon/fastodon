use std::path::Path;

use super::http::{self, Endpoint, Timeouts};
use super::{Error, Expires};
use crate::config::paperclip::AzureClient;

pub const API_VERSION: &str = "2024-05-04";

pub const GLOBAL_SUFFIX: &str = "core.windows.net";

pub fn cgi_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => crate::vendor::hex::push_percent_upper(&mut out, byte),
        }
    }
    out
}

pub fn escape_path(path: &str) -> String {
    cgi_escape(path)
        .replace("%2F", "/")
        .replace("%5C", "/")
        .replace('+', "%20")
}

fn form_encode(name: &str, value: &str) -> String {
    format!("{}={}", cgi_escape(name), cgi_escape(value))
}

fn hmac_sha256_base64(key: &[u8], data: &[u8]) -> String {
    let pkey = openssl::pkey::PKey::hmac(key).expect("HMAC key");
    let mut signer =
        openssl::sign::Signer::new(openssl::hash::MessageDigest::sha256(), &pkey).expect("signer");
    signer.update(data).expect("HMAC update");
    crate::vendor::base64::strict_encode64(&signer.sign_to_vec().expect("HMAC finish"))
}

#[derive(Debug, Clone)]
pub struct Store {
    pub account_name: String,
    pub access_key: String,
    pub container: String,
    pub host: String,
    pub timeouts: Timeouts,
}

impl Store {
    pub fn new(client: &AzureClient) -> Result<Self, Error> {
        let container = client
            .container
            .clone()
            .filter(|container| !container.is_empty())
            .ok_or(Error::MissingContainer)?;
        let account_name = client.account_name.clone().unwrap_or_default();
        Ok(Self {
            host: format!("https://{account_name}.blob.{GLOBAL_SUFFIX}"),
            account_name,
            access_key: client.access_key.clone().unwrap_or_default(),
            container,
            timeouts: Timeouts::default(),
        })
    }

    fn decoded_key(&self) -> Vec<u8> {
        crate::vendor::base64::decode64(&self.access_key)
    }

    pub fn generate_uri(&self, key: &str) -> String {
        format!(
            "{}/{}",
            self.host,
            escape_path(&format!(
                "{}/{}",
                self.container,
                key.trim_start_matches('/')
            ))
        )
    }

    pub fn signed_uri(&self, key: &str, permissions: &str, expiry: &str) -> String {
        let uri = self.generate_uri(key);
        let path = uri.strip_prefix(&self.host).unwrap_or(&uri).to_owned();
        let canonical_resource = format!(
            "/blob/{}{}",
            self.account_name,
            crate::vendor::rack::unescape_path(&path)
        );

        let to_sign = [
            permissions,
            "",
            expiry,
            &canonical_resource,
            "",
            "",
            "",
            API_VERSION,
            "b",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
        ]
        .join("\n");
        let signature = hmac_sha256_base64(&self.decoded_key(), to_sign.as_bytes());

        let query = [
            form_encode("sp", permissions),
            form_encode("sv", API_VERSION),
            form_encode("se", expiry),
            form_encode("sr", "b"),
            form_encode("sig", &signature),
        ]
        .join("&");
        format!("{uri}?{query}")
    }

    pub fn expiring_url(&self, key: &str, expires: Expires) -> String {
        let expiry_at = match expires {
            Expires::In(seconds) => super::now_seconds() + seconds,
            Expires::At(instant) => instant,
        };
        let expiry = crate::vendor::ruby_datetime::naive_time_iso8601(
            chrono::DateTime::from_timestamp(expiry_at, 0)
                .unwrap_or_default()
                .naive_utc(),
        );
        self.signed_uri(key, "r", &expiry)
    }

    pub fn authorization_header(
        &self,
        verb: &str,
        key: &str,
        headers: &[(String, String)],
    ) -> String {
        let get = |name: &str| {
            headers
                .iter()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
                .unwrap_or_default()
        };
        let content_length = get("Content-Length");
        let content_length = if content_length.trim_start_matches(['+', '-']).trim_start() == "0"
            || content_length.is_empty()
            || content_length.parse::<i64>().unwrap_or(0) == 0
        {
            ""
        } else {
            content_length
        };

        let mut canonical_headers: Vec<(String, String)> = headers
            .iter()
            .filter(|(name, _)| name.to_ascii_lowercase().starts_with("x-ms-"))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
            .collect();
        canonical_headers.sort_by(|left, right| left.0.cmp(&right.0));
        let canonical_headers = canonical_headers
            .into_iter()
            .map(|(name, value)| format!("{name}:{value}"))
            .collect::<Vec<_>>()
            .join("\n");

        let uri = self.generate_uri(key);
        let path = uri.strip_prefix(&self.host).unwrap_or(&uri);
        let canonical_resource = format!("/{}{}", self.account_name, path);

        let to_sign = [
            verb,
            get("Content-Encoding"),
            get("Content-Language"),
            content_length,
            get("Content-MD5"),
            get("Content-Type"),
            get("Date"),
            get("If-Modified-Since"),
            get("If-Match"),
            get("If-None-Match"),
            get("If-Unmodified-Since"),
            get("Range"),
            &canonical_headers,
            &canonical_resource,
        ]
        .join("\n");

        format!(
            "SharedKey {}:{}",
            self.account_name,
            hmac_sha256_base64(&self.decoded_key(), to_sign.as_bytes())
        )
    }

    fn send(
        &self,
        verb: &str,
        key: &str,
        mut headers: Vec<(String, String)>,
        body: &[u8],
    ) -> Result<http::Response, Error> {
        let endpoint = Endpoint::parse(&self.generate_uri(key)).map_err(Error::Http)?;
        headers.push(("x-ms-version".to_owned(), API_VERSION.to_owned()));
        headers.push((
            "x-ms-date".to_owned(),
            httpdate::fmt_http_date(std::time::SystemTime::now()),
        ));
        headers.push(("Content-Length".to_owned(), body.len().to_string()));
        let authorization = self.authorization_header(verb, key, &headers);
        headers.push(("Authorization".to_owned(), authorization));
        http::perform(verb, &endpoint, &headers, body, self.timeouts).map_err(Error::Http)
    }

    pub fn put(&self, key: &str, body: &[u8], content_type: Option<&str>) -> Result<(), Error> {
        const SIXTY_FOUR_MEGABYTES: usize = 64 * 1024 * 1024;
        const FOUR_MEGABYTES: usize = 4 * 1024 * 1024;
        const DEFAULT_BLOCK_SIZE: usize = 128 * 1024 * 1024;

        let block_size = if body.len() >= SIXTY_FOUR_MEGABYTES {
            FOUR_MEGABYTES
        } else {
            DEFAULT_BLOCK_SIZE
        };
        if body.len() > block_size {
            return self.put_multiple(key, body, content_type, block_size);
        }

        let mut headers = vec![("x-ms-blob-type".to_owned(), "BlockBlob".to_owned())];
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        }
        let response = self.send("PUT", key, headers, body)?;
        Self::expect_success(response)
    }

    fn put_multiple(
        &self,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
        block_size: usize,
    ) -> Result<(), Error> {
        let mut block_ids = Vec::new();
        for (index, chunk) in body.chunks(block_size).enumerate() {
            let block_id = crate::vendor::base64::strict_encode64(format!("{index:06}").as_bytes());
            let endpoint = Endpoint::parse(&format!(
                "{}?comp=block&blockid={}",
                self.generate_uri(key),
                cgi_escape(&block_id)
            ))
            .map_err(Error::Http)?;
            let mut headers = vec![
                ("x-ms-version".to_owned(), API_VERSION.to_owned()),
                (
                    "x-ms-date".to_owned(),
                    httpdate::fmt_http_date(std::time::SystemTime::now()),
                ),
                ("Content-Length".to_owned(), chunk.len().to_string()),
            ];
            let authorization = self.authorization_for_query(
                "PUT",
                key,
                &[("blockid", block_id.as_str()), ("comp", "block")],
                &headers,
            );
            headers.push(("Authorization".to_owned(), authorization));
            let response = http::perform("PUT", &endpoint, &headers, chunk, self.timeouts)
                .map_err(Error::Http)?;
            Self::expect_success(response)?;
            block_ids.push(block_id);
        }

        let mut list = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><BlockList>");
        for block_id in &block_ids {
            list.push_str(&format!("<Uncommitted>{block_id}</Uncommitted>"));
        }
        list.push_str("</BlockList>");

        let endpoint = Endpoint::parse(&format!("{}?comp=blocklist", self.generate_uri(key)))
            .map_err(Error::Http)?;
        let mut headers = vec![
            ("x-ms-version".to_owned(), API_VERSION.to_owned()),
            (
                "x-ms-date".to_owned(),
                httpdate::fmt_http_date(std::time::SystemTime::now()),
            ),
            ("Content-Length".to_owned(), list.len().to_string()),
        ];
        if let Some(content_type) = content_type {
            headers.push(("x-ms-blob-content-type".to_owned(), content_type.to_owned()));
        }
        let authorization =
            self.authorization_for_query("PUT", key, &[("comp", "blocklist")], &headers);
        headers.push(("Authorization".to_owned(), authorization));
        let response = http::perform("PUT", &endpoint, &headers, list.as_bytes(), self.timeouts)
            .map_err(Error::Http)?;
        Self::expect_success(response)
    }

    fn authorization_for_query(
        &self,
        verb: &str,
        key: &str,
        query: &[(&str, &str)],
        headers: &[(String, String)],
    ) -> String {
        let uri = self.generate_uri(key);
        let path = uri.strip_prefix(&self.host).unwrap_or(&uri);
        let mut parameters: Vec<(String, String)> = query
            .iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_owned()))
            .collect();
        parameters.sort();
        let canonical_resource = std::iter::once(format!("/{}{}", self.account_name, path))
            .chain(
                parameters
                    .into_iter()
                    .map(|(name, value)| format!("{name}:{value}")),
            )
            .collect::<Vec<_>>()
            .join("\n");
        self.authorization_with_resource(verb, headers, &canonical_resource)
    }

    fn authorization_with_resource(
        &self,
        verb: &str,
        headers: &[(String, String)],
        canonical_resource: &str,
    ) -> String {
        let get = |name: &str| {
            headers
                .iter()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
                .unwrap_or_default()
        };
        let content_length = get("Content-Length");
        let content_length = if content_length.parse::<i64>().unwrap_or(0) == 0 {
            ""
        } else {
            content_length
        };
        let mut canonical_headers: Vec<(String, String)> = headers
            .iter()
            .filter(|(name, _)| name.to_ascii_lowercase().starts_with("x-ms-"))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
            .collect();
        canonical_headers.sort_by(|left, right| left.0.cmp(&right.0));
        let canonical_headers = canonical_headers
            .into_iter()
            .map(|(name, value)| format!("{name}:{value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let to_sign = [
            verb,
            get("Content-Encoding"),
            get("Content-Language"),
            content_length,
            get("Content-MD5"),
            get("Content-Type"),
            get("Date"),
            get("If-Modified-Since"),
            get("If-Match"),
            get("If-None-Match"),
            get("If-Unmodified-Since"),
            get("Range"),
            &canonical_headers,
            canonical_resource,
        ]
        .join("\n");
        format!(
            "SharedKey {}:{}",
            self.account_name,
            hmac_sha256_base64(&self.decoded_key(), to_sign.as_bytes())
        )
    }

    pub fn delete(&self, key: &str) -> Result<(), Error> {
        let response = self.send("DELETE", key, Vec::new(), &[])?;
        if response.is_success() || response.status == 404 {
            Ok(())
        } else {
            Self::expect_success(response)
        }
    }

    pub fn copy_to_local_file(&self, key: &str, destination: &Path) -> Result<bool, Error> {
        let response = self.send("GET", key, Vec::new(), &[])?;
        if !response.is_success() {
            return Ok(false);
        }
        std::fs::write(destination, &response.body)
            .map_err(|error| Error::Io(error.to_string()))?;
        Ok(true)
    }

    fn expect_success(response: http::Response) -> Result<(), Error> {
        if response.is_success() {
            Ok(())
        } else {
            Err(Error::Service {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgi_escape_keeps_the_unreserved_set_and_plus_encodes_space() {
        assert_eq!(cgi_escape("a b+c~d(e).png"), "a+b%2Bc~d%28e%29.png");
        assert_eq!(cgi_escape("*"), "%2A");
    }

    #[test]
    fn generate_uri_turns_backslashes_into_separators() {
        assert_eq!(escape_path("a\\b/c d"), "a/b/c%20d");
    }

    #[test]
    fn unescape_restores_the_decoded_path() {
        assert_eq!(
            crate::vendor::rack::unescape_path("/media/a%20b%2Bc.png"),
            "/media/a b+c.png"
        );
    }
}
