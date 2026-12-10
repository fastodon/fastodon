use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::http::{self, Endpoint, Timeouts};
use super::{Error, Expires};
use crate::config::paperclip::S3Client;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub region: String,
}

pub fn uri_escape(value: &str) -> String {
    super::azure::cgi_escape(value)
        .replace('+', "%20")
        .replace("%7E", "~")
}

pub fn uri_path_escape(path: &str) -> String {
    path.split('/')
        .map(uri_escape)
        .collect::<Vec<_>>()
        .join("/")
}

fn hex_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    crate::vendor::hex::lower(&hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let pkey = openssl::pkey::PKey::hmac(key).expect("HMAC key");
    let mut signer =
        openssl::sign::Signer::new(openssl::hash::MessageDigest::sha256(), &pkey).expect("signer");
    signer.update(data).expect("HMAC update");
    signer.sign_to_vec().expect("HMAC finish")
}

fn amz_date(timestamp: i64) -> String {
    let stamp = chrono::DateTime::from_timestamp(timestamp, 0).unwrap_or_default();
    stamp.format("%Y%m%dT%H%M%SZ").to_string()
}

fn amz_day(timestamp: i64) -> String {
    let stamp = chrono::DateTime::from_timestamp(timestamp, 0).unwrap_or_default();
    stamp.format("%Y%m%d").to_string()
}

fn signing_key(secret: &str, day: &str, region: &str, service: &str) -> Vec<u8> {
    let mut key = hmac_sha256(format!("AWS4{secret}").as_bytes(), day.as_bytes());
    key = hmac_sha256(&key, region.as_bytes());
    key = hmac_sha256(&key, service.as_bytes());
    hmac_sha256(&key, b"aws4_request")
}

fn canonical_headers(headers: &[(String, String)]) -> (String, String) {
    let mut pairs: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), collapse_whitespace(value)))
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    let block = pairs
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect::<String>();
    let signed = pairs
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    (block, signed)
}

fn collapse_whitespace(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_space = false;
    for character in value.trim().chars() {
        if character.is_whitespace() {
            in_space = true;
            continue;
        }
        if in_space {
            out.push(' ');
            in_space = false;
        }
        out.push(character);
    }
    out
}

pub fn sign_headers(
    credentials: &Credentials,
    method: &str,
    canonical_uri: &str,
    canonical_query: &str,
    headers: &mut Vec<(String, String)>,
    body: &[u8],
    timestamp: i64,
) -> String {
    let date = amz_date(timestamp);
    let day = amz_day(timestamp);
    let payload_hash = hex_sha256(body);

    headers.retain(|(name, _)| {
        !name.eq_ignore_ascii_case("x-amz-date")
            && !name.eq_ignore_ascii_case("x-amz-content-sha256")
    });
    headers.push(("X-Amz-Content-Sha256".to_owned(), payload_hash.clone()));
    headers.push(("X-Amz-Date".to_owned(), date.clone()));

    let (header_block, signed_headers) = canonical_headers(headers);
    let canonical_request = format!(
        "{}\n{canonical_uri}\n{canonical_query}\n{header_block}\n{signed_headers}\n{payload_hash}",
        method.to_uppercase()
    );
    let scope = format!("{day}/{}/s3/aws4_request", credentials.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
        hex_sha256(canonical_request.as_bytes())
    );
    let key = signing_key(
        &credentials.secret_access_key,
        &day,
        &credentials.region,
        "s3",
    );
    let signature = crate::vendor::hex::lower(&hmac_sha256(&key, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        credentials.access_key_id
    );
    headers.push(("Authorization".to_owned(), authorization.clone()));
    authorization
}

pub fn presigned_get(
    credentials: &Credentials,
    endpoint: &str,
    canonical_uri: &str,
    host_header: &str,
    expires_in: i64,
    timestamp: i64,
) -> String {
    let date = amz_date(timestamp);
    let day = amz_day(timestamp);
    let scope = format!("{day}/{}/s3/aws4_request", credentials.region);
    let credential = format!("{}/{scope}", credentials.access_key_id);

    let query = [
        ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_owned()),
        ("X-Amz-Credential", credential),
        ("X-Amz-Date", date.clone()),
        ("X-Amz-Expires", expires_in.to_string()),
        ("X-Amz-SignedHeaders", "host".to_owned()),
    ]
    .into_iter()
    .map(|(name, value)| format!("{}={}", uri_escape(name), uri_escape(&value)))
    .collect::<Vec<_>>()
    .join("&");

    let canonical_request =
        format!("GET\n{canonical_uri}\n{query}\nhost:{host_header}\n\nhost\nUNSIGNED-PAYLOAD");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
        hex_sha256(canonical_request.as_bytes())
    );
    let key = signing_key(
        &credentials.secret_access_key,
        &day,
        &credentials.region,
        "s3",
    );
    let signature = crate::vendor::hex::lower(&hmac_sha256(&key, string_to_sign.as_bytes()));

    format!("{endpoint}{canonical_uri}?{query}&X-Amz-Signature={signature}")
}

pub fn dns_compatible(bucket: &str, ssl: bool) -> bool {
    if bucket.len() >= 64 || bucket.len() < 3 {
        return false;
    }
    let bytes = bucket.as_bytes();
    let alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    if !alnum(bytes[0]) || !alnum(bytes[bucket.len() - 1]) {
        return false;
    }
    if !bytes
        .iter()
        .all(|byte| alnum(*byte) || *byte == b'.' || *byte == b'-')
    {
        return false;
    }
    if looks_like_ipv4(bucket) || bucket.contains("..") {
        return false;
    }
    !(ssl && bucket.contains('.'))
}

fn looks_like_ipv4(bucket: &str) -> bool {
    let bytes = bucket.as_bytes();
    for start in 0..bytes.len() {
        let mut index = start;
        let mut groups = 0;
        while groups < 3 {
            let digits_start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index == digits_start || index >= bytes.len() || bytes[index] != b'.' {
                break;
            }
            index += 1;
            groups += 1;
        }
        if groups == 3 {
            let digits_start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index > digits_start {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct Store {
    pub credentials: Credentials,
    pub bucket: String,
    pub endpoint: String,
    pub path_style: bool,
    pub acl: Option<String>,
    pub cache_control: String,
    pub storage_class: Option<String>,
    pub multipart_threshold: i64,
    pub timeouts: Timeouts,
    pub retry_limit: i64,
    pub checksum_mode: bool,
    pub force_single_request: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedObject {
    pub key: String,
    pub size: i64,
}

impl Store {
    pub fn new(client: &S3Client) -> Result<Self, Error> {
        let bucket = client
            .bucket
            .clone()
            .filter(|bucket| !bucket.is_empty())
            .ok_or(Error::MissingBucket)?;

        let (endpoint, path_style) = match client.endpoint.as_deref() {
            Some(endpoint) => (
                endpoint.trim_end_matches('/').to_owned(),
                client.force_path_style,
            ),
            None => {
                let host = if client.region == "us-east-1" {
                    "s3.amazonaws.com".to_owned()
                } else {
                    format!("s3.{}.amazonaws.com", client.region)
                };
                (format!("https://{host}"), !dns_compatible(&bucket, true))
            }
        };

        let endpoint = if path_style {
            endpoint
        } else {
            match endpoint.split_once("://") {
                Some((scheme, authority)) => format!("{scheme}://{bucket}.{authority}"),
                None => endpoint,
            }
        };

        Ok(Self {
            credentials: Credentials {
                access_key_id: client.access_key_id.clone().unwrap_or_default(),
                secret_access_key: client.secret_access_key.clone().unwrap_or_default(),
                region: client.region.clone(),
            },
            bucket,
            endpoint,
            path_style,
            acl: client.permission.clone(),
            cache_control: "public, max-age=315576000, immutable".to_owned(),
            storage_class: client.storage_class.clone(),
            multipart_threshold: client.multipart_threshold,
            timeouts: Timeouts {
                open_seconds: client.open_timeout.max(0) as u64,
                read_seconds: client.read_timeout.max(0) as u64,
            },
            retry_limit: client.retry_limit,
            checksum_mode: client.checksum_mode,
            force_single_request: client.force_single_request,
        })
    }

    fn canonical_uri(&self, key: &str) -> String {
        let key = key.trim_start_matches('/');
        if self.path_style {
            format!("/{}/{}", uri_escape(&self.bucket), uri_path_escape(key))
        } else {
            format!("/{}", uri_path_escape(key))
        }
    }

    fn endpoint_for(&self, key: &str, query: &str) -> Result<Endpoint, Error> {
        let mut url = format!("{}{}", self.endpoint, self.canonical_uri(key));
        if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        Endpoint::parse(&url).map_err(Error::Http)
    }

    fn send(
        &self,
        method: &str,
        key: &str,
        query: &str,
        extra_headers: &[(String, String)],
        body: &[u8],
    ) -> Result<http::Response, Error> {
        self.send_with_timeouts(method, key, query, extra_headers, body, self.timeouts)
    }

    fn send_with_timeouts(
        &self,
        method: &str,
        key: &str,
        query: &str,
        extra_headers: &[(String, String)],
        body: &[u8],
        timeouts: Timeouts,
    ) -> Result<http::Response, Error> {
        let endpoint = self.endpoint_for(key, query)?;
        let mut attempt = 0i64;
        loop {
            let mut headers = vec![("Host".to_owned(), endpoint.host_header())];
            headers.extend(extra_headers.iter().cloned());
            sign_headers(
                &self.credentials,
                method,
                &self.canonical_uri(key),
                query,
                &mut headers,
                body,
                super::now_seconds(),
            );
            let outcome =
                http::perform(method, &endpoint, &headers, body, timeouts).map_err(Error::Http);
            match outcome {
                Ok(response) if response.is_success() || !is_retryable(response.status) => {
                    return Ok(response);
                }
                other => {
                    if attempt >= self.retry_limit {
                        return other;
                    }
                    attempt += 1;
                }
            }
        }
    }

    pub fn put(&self, key: &str, body: &[u8], content_type: Option<&str>) -> Result<(), Error> {
        if self.multipart_threshold > 0 && body.len() as i64 >= self.multipart_threshold {
            return self.multipart_put(key, body, content_type);
        }
        let response = self.send("PUT", key, "", &self.write_headers(content_type), body)?;
        Self::expect_success(response, "PUT")
    }

    fn write_headers(&self, content_type: Option<&str>) -> Vec<(String, String)> {
        let mut headers = vec![("Cache-Control".to_owned(), self.cache_control.clone())];
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        }
        if let Some(acl) = &self.acl {
            headers.push(("X-Amz-Acl".to_owned(), acl.clone()));
        }
        if let Some(storage_class) = &self.storage_class {
            headers.push(("X-Amz-Storage-Class".to_owned(), storage_class.clone()));
        }
        headers
    }

    fn multipart_put(
        &self,
        key: &str,
        body: &[u8],
        content_type: Option<&str>,
    ) -> Result<(), Error> {
        const MINIMUM_PART: usize = 5 * 1024 * 1024;
        let part_size = MINIMUM_PART.max(body.len().div_ceil(10_000));

        let response = self.send(
            "POST",
            key,
            "uploads=",
            &self.write_headers(content_type),
            &[],
        )?;
        let body_text = String::from_utf8_lossy(&response.body).into_owned();
        if !response.is_success() {
            return Err(Error::Service {
                status: response.status,
                body: format!("POST uploads: {}", body_text.trim()),
            });
        }
        let upload_id = match extract_xml_tag(&body_text, "UploadId") {
            Some(upload_id) => upload_id,
            None => {
                return Err(Error::Service {
                    status: response.status,
                    body: body_text,
                });
            }
        };

        let mut etags: Vec<(usize, String)> = Vec::new();
        for (index, chunk) in body.chunks(part_size).enumerate() {
            let number = index + 1;
            let query = format!("partNumber={number}&uploadId={}", uri_escape(&upload_id));
            let part = match self.send("PUT", key, &query, &[], chunk) {
                Ok(part) if part.is_success() => part,
                other => {
                    let abort = format!("uploadId={}", uri_escape(&upload_id));
                    let _ = self.send("DELETE", key, &abort, &[], &[]);
                    return match other {
                        Ok(part) => Self::expect_success(part, "PUT part"),
                        Err(error) => Err(error),
                    };
                }
            };
            let etag = part.header("etag").unwrap_or_default().to_owned();
            etags.push((number, etag));
        }

        let mut completion = String::from("<CompleteMultipartUpload>");
        for (number, etag) in &etags {
            completion.push_str(&format!(
                "<Part><PartNumber>{number}</PartNumber><ETag>{}</ETag></Part>",
                escape_xml(etag)
            ));
        }
        completion.push_str("</CompleteMultipartUpload>");
        let query = format!("uploadId={}", uri_escape(&upload_id));
        let response = self.send("POST", key, &query, &[], completion.as_bytes())?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if response.is_success() && !text.contains("<Error>") {
            return Ok(());
        }
        Err(Error::Service {
            status: response.status,
            body: text,
        })
    }

    pub fn put_acl(&self, key: &str, acl: &str) -> Result<(), Error> {
        let headers = vec![("X-Amz-Acl".to_owned(), acl.to_owned())];
        let response = self.send("PUT", key, "acl=", &headers, &[])?;
        Self::expect_success(response, "PUT")
    }

    pub fn delete(&self, key: &str) -> Result<(), Error> {
        match self.send("DELETE", key, "", &[], &[]) {
            Ok(response) if response.is_success() || response.status == 404 => Ok(()),
            Ok(response) => Err(Error::Service {
                status: response.status,
                body: format!("DELETE: {}", String::from_utf8_lossy(&response.body).trim()),
            }),
            Err(error) => Err(error),
        }
    }

    pub fn exists(&self, key: &str) -> Result<bool, Error> {
        let response = self.send("HEAD", key, "", &[], &[])?;
        if response.is_success() {
            Ok(true)
        } else if response.status == 404 {
            Ok(false)
        } else {
            Err(Error::Service {
                status: response.status,
                body: format!("HEAD: {}", String::from_utf8_lossy(&response.body).trim()),
            })
        }
    }

    pub fn move_object(&self, source: &str, destination: &str) -> Result<(), Error> {
        let copy_source = format!(
            "/{}/{}",
            uri_escape(&self.bucket),
            uri_path_escape(source.trim_start_matches('/'))
        );
        let mut headers = vec![("X-Amz-Copy-Source".to_owned(), copy_source)];
        if let Some(acl) = &self.acl {
            headers.push(("X-Amz-Acl".to_owned(), acl.clone()));
        }
        let response = self.send("PUT", destination, "", &headers, &[])?;
        let body = String::from_utf8_lossy(&response.body).into_owned();
        if !response.is_success() || body.contains("<Error>") {
            return Err(Error::Service {
                status: response.status,
                body,
            });
        }
        self.delete(source)
    }

    pub fn list_objects(
        &self,
        start_after: Option<&str>,
        prefix: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ListedObject>, Error> {
        let mut parameters = vec![
            ("list-type", "2".to_owned()),
            ("max-keys", limit.min(1_000).to_string()),
        ];
        if let Some(prefix) = prefix.filter(|value| !value.is_empty()) {
            parameters.push(("prefix", prefix.to_owned()));
        }
        if let Some(start_after) = start_after.filter(|value| !value.is_empty()) {
            parameters.push(("start-after", start_after.to_owned()));
        }
        parameters.sort_by(|left, right| left.0.cmp(right.0));
        let query = parameters
            .into_iter()
            .map(|(name, value)| format!("{}={}", uri_escape(name), uri_escape(&value)))
            .collect::<Vec<_>>()
            .join("&");
        let response = self.send("GET", "", &query, &[], &[])?;
        if !response.is_success() {
            return Err(Error::Service {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            });
        }
        let document = String::from_utf8_lossy(&response.body);
        let mut objects = Vec::new();
        let mut remaining = document.as_ref();
        while let Some(start) = remaining.find("<Contents>") {
            remaining = &remaining[start + "<Contents>".len()..];
            let Some(end) = remaining.find("</Contents>") else {
                return Err(Error::Service {
                    status: response.status,
                    body: "malformed S3 object listing".to_owned(),
                });
            };
            let entry = &remaining[..end];
            let key = extract_xml_tag(entry, "Key")
                .map(|key| unescape_xml(&key))
                .ok_or_else(|| Error::Service {
                    status: response.status,
                    body: "S3 object listing omitted a key".to_owned(),
                })?;
            let size = extract_xml_tag(entry, "Size")
                .and_then(|size| size.parse().ok())
                .ok_or_else(|| Error::Service {
                    status: response.status,
                    body: "S3 object listing omitted an object size".to_owned(),
                })?;
            objects.push(ListedObject { key, size });
            remaining = &remaining[end + "</Contents>".len()..];
        }
        Ok(objects)
    }

    pub fn delete_objects(&self, keys: &[String], read_timeout: Duration) -> Result<(), Error> {
        let mut body = String::from("<Delete>");
        for key in keys {
            body.push_str("<Object><Key>");
            body.push_str(&escape_xml(key));
            body.push_str("</Key></Object>");
        }
        body.push_str("<Quiet>true</Quiet></Delete>");
        let body = body.into_bytes();

        let digest = openssl::hash::hash(openssl::hash::MessageDigest::md5(), &body)
            .map_err(|error| Error::Config(error.to_string()))?;
        let headers = vec![
            (
                "Content-MD5".to_owned(),
                crate::vendor::base64::strict_encode64(&digest),
            ),
            ("Content-Type".to_owned(), "application/xml".to_owned()),
        ];

        let timeouts = Timeouts {
            open_seconds: self.timeouts.open_seconds,
            read_seconds: self.timeouts.read_seconds.max(read_timeout.as_secs()),
        };
        let response = self.send_with_timeouts("POST", "", "delete=", &headers, &body, timeouts)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if response.is_success() && !text.contains("<Error>") {
            return Ok(());
        }
        Err(Error::Service {
            status: response.status,
            body: text,
        })
    }

    pub fn copy_to_local_file(&self, key: &str, destination: &Path) -> Result<bool, Error> {
        let mut headers = Vec::new();
        if !self.checksum_mode {
            headers.push(("X-Amz-Checksum-Mode".to_owned(), "DISABLED".to_owned()));
        }
        let response = self.send("GET", key, "", &headers, &[])?;
        if !response.is_success() {
            return Ok(false);
        }
        std::fs::write(destination, &response.body)
            .map_err(|error| Error::Io(error.to_string()))?;
        Ok(true)
    }

    pub fn expiring_url(&self, key: &str, expires: Expires) -> String {
        let now = super::now_seconds();
        let expires_in = match expires {
            Expires::In(seconds) => seconds,
            Expires::At(instant) => instant - now,
        };
        let host_header = Endpoint::parse(&format!("{}/", self.endpoint))
            .map(|endpoint| endpoint.host_header())
            .unwrap_or_default();
        presigned_get(
            &self.credentials,
            &self.endpoint,
            &self.canonical_uri(key),
            &host_header,
            expires_in,
            now,
        )
    }

    fn expect_success(response: http::Response, what: &str) -> Result<(), Error> {
        if response.is_success() {
            Ok(())
        } else {
            Err(Error::Service {
                status: response.status,
                body: format!("{what}: {}", String::from_utf8_lossy(&response.body).trim()),
            })
        }
    }
}

fn is_retryable(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

fn extract_xml_tag(document: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = document.find(&open)? + open.len();
    let end = document[start..].find(&close)? + start;
    Some(document[start..end].to_owned())
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape_xml(value: &str) -> String {
    value
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_escape_matches_cgi_escape_with_the_two_fixups() {
        assert_eq!(uri_escape("a b+c~d(e).png"), "a%20b%2Bc~d%28e%29.png");
        assert_eq!(uri_escape("a/b"), "a%2Fb");
        assert_eq!(uri_path_escape("a/b c"), "a/b%20c");
        assert_eq!(uri_escape("\u{e4}"), "%C3%A4");
    }

    #[test]
    fn dns_compatibility_rejects_dots_over_tls_and_dotted_quads() {
        assert!(dns_compatible("files-example", true));
        assert!(!dns_compatible("files.example", true));
        assert!(dns_compatible("files.example", false));
        assert!(!dns_compatible("10.0.0.1", false));
        assert!(!dns_compatible("a..b", false));
        assert!(!dns_compatible("ab", true));
        assert!(!dns_compatible(&"a".repeat(64), true));
        assert!(!dns_compatible("-abc", true));
    }

    #[test]
    fn header_values_collapse_internal_whitespace() {
        assert_eq!(collapse_whitespace("  a   b\tc \n"), "a b c");
    }
}
