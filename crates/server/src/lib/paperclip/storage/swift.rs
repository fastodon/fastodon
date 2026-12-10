use std::path::Path;

use super::http::{self, Endpoint, Timeouts};
use super::{Error, Expires};
use crate::config::paperclip::SwiftClient;

pub fn escape(value: &str, extra_exclude_chars: &str) -> String {
    let keeps_dash = extra_exclude_chars.is_empty();
    let extra_range: Option<(u8, u8)> = extra_exclude_chars
        .as_bytes()
        .first()
        .map(|last| (b'.', *last));

    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let kept = byte.is_ascii_alphanumeric()
            || byte == b'_'
            || byte == b'.'
            || (keeps_dash && byte == b'-')
            || extra_range.is_some_and(|(low, high)| (low..=high).contains(&byte))
            || extra_exclude_chars
                .bytes()
                .skip(1)
                .any(|extra| extra == byte);
        if kept {
            out.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct Store {
    pub container: String,
    pub fog_host: Option<String>,
    pub temp_url_key: Option<String>,
    pub auth_url: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub project_id: Option<String>,
    pub tenant: Option<String>,
    pub domain_name: String,
    pub region: Option<String>,
    pub timeouts: Timeouts,
    session: std::sync::Arc<std::sync::Mutex<Option<Session>>>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub token: String,
    pub storage_url: String,
    pub expires_at: i64,
}

impl Store {
    pub fn new(client: &SwiftClient) -> Result<Self, Error> {
        let container = client
            .container
            .clone()
            .filter(|container| !container.is_empty())
            .ok_or(Error::MissingContainer)?;
        Ok(Self {
            container,
            fog_host: client.object_url.clone().filter(|host| !host.is_empty()),
            temp_url_key: client.temp_url_key.clone().filter(|key| !key.is_empty()),
            auth_url: client.auth_url.clone(),
            username: client.username.clone(),
            password: client.password.clone(),
            project_id: client.project_id.clone(),
            tenant: client.tenant.clone(),
            domain_name: client.domain_name.clone(),
            region: client.region.clone(),
            timeouts: Timeouts::default(),
            session: std::sync::Arc::new(std::sync::Mutex::new(None)),
        })
    }

    pub fn pin_session(&self, storage_url: &str, token: &str) {
        *self.session.lock().expect("swift session") = Some(Session {
            token: token.to_owned(),
            storage_url: storage_url.trim_end_matches('/').to_owned(),
            expires_at: i64::MAX,
        });
    }

    fn storage_url(&self) -> Result<String, Error> {
        let now = super::now_seconds();
        {
            let cached = self.session.lock().expect("swift session");
            if let Some(session) = cached.as_ref() {
                if session.expires_at > now {
                    return Ok(session.storage_url.clone());
                }
            }
        }
        let session = self.authenticate()?;
        let storage_url = session.storage_url.clone();
        *self.session.lock().expect("swift session") = Some(session);
        Ok(storage_url)
    }

    fn token(&self) -> Result<String, Error> {
        self.storage_url()?;
        let cached = self.session.lock().expect("swift session");
        Ok(cached.as_ref().map(|s| s.token.clone()).unwrap_or_default())
    }

    fn authenticate(&self) -> Result<Session, Error> {
        let auth_url = self
            .auth_url
            .as_deref()
            .filter(|url| !url.is_empty())
            .ok_or_else(|| Error::Config("SWIFT_AUTH_URL is not configured".to_owned()))?;
        let url = format!("{}/auth/tokens", auth_url.trim_end_matches('/'));
        let endpoint = Endpoint::parse(&url).map_err(Error::Http)?;

        let mut scope = serde_json::Map::new();
        if let Some(project_id) = self.project_id.as_deref().filter(|id| !id.is_empty()) {
            scope.insert(
                "project".to_owned(),
                serde_json::json!({ "id": project_id }),
            );
        } else if let Some(tenant) = self.tenant.as_deref().filter(|name| !name.is_empty()) {
            scope.insert(
                "project".to_owned(),
                serde_json::json!({
                    "name": tenant,
                    "domain": { "name": self.domain_name },
                }),
            );
        }

        let body = serde_json::json!({
            "auth": {
                "identity": {
                    "methods": ["password"],
                    "password": {
                        "user": {
                            "name": self.username.clone().unwrap_or_default(),
                            "domain": { "name": self.domain_name },
                            "password": self.password.clone().unwrap_or_default(),
                        }
                    }
                },
                "scope": serde_json::Value::Object(scope),
            }
        })
        .to_string();

        let headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        let response = http::perform("POST", &endpoint, &headers, body.as_bytes(), self.timeouts)
            .map_err(Error::Http)?;
        if !response.is_success() {
            return Err(Error::Service {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            });
        }
        let token = response
            .header("x-subject-token")
            .ok_or_else(|| Error::Config("Keystone returned no X-Subject-Token".to_owned()))?
            .to_owned();
        let document: serde_json::Value = serde_json::from_slice(&response.body)
            .map_err(|error| Error::Config(format!("Keystone response is not JSON: {error}")))?;
        let storage_url = self
            .object_store_endpoint(&document)
            .ok_or_else(|| Error::Config("no object-store endpoint in the catalog".to_owned()))?;

        Ok(Session {
            token,
            storage_url,
            expires_at: super::now_seconds() + 60,
        })
    }

    fn object_store_endpoint(&self, document: &serde_json::Value) -> Option<String> {
        let catalog = document.get("token")?.get("catalog")?.as_array()?;
        let service = catalog
            .iter()
            .find(|entry| entry.get("type").and_then(|t| t.as_str()) == Some("object-store"))?;
        let endpoints = service.get("endpoints")?.as_array()?;
        endpoints
            .iter()
            .find(|endpoint| {
                endpoint.get("interface").and_then(|i| i.as_str()) == Some("public")
                    && self.region.as_deref().is_none_or(|region| {
                        endpoint.get("region").and_then(|r| r.as_str()) == Some(region)
                    })
            })
            .and_then(|endpoint| endpoint.get("url"))
            .and_then(|url| url.as_str())
            .map(|url| url.trim_end_matches('/').to_owned())
    }

    pub fn public_url(&self, key: &str) -> Result<String, Error> {
        match self.fog_host.as_deref() {
            Some(fog_host) => Ok(format!("{}/{key}", dynamic_fog_host(fog_host, key))),
            None => {
                let storage_url = self.storage_url()?;
                Ok(format!(
                    "{storage_url}/{}/{}",
                    escape(&self.container, ""),
                    escape(key, "/")
                ))
            }
        }
    }

    pub fn expiring_url(&self, key: &str, expires: Expires) -> Result<String, Error> {
        let expires_at = match expires {
            Expires::At(instant) => instant,
            Expires::In(seconds) => super::now_seconds() + seconds,
        };
        let temp_url_key = self
            .temp_url_key
            .as_deref()
            .ok_or_else(|| Error::Config("SWIFT_TEMP_URL_KEY is not configured".to_owned()))?;
        let storage_url = self.storage_url()?;
        let endpoint = Endpoint::parse(&storage_url).map_err(Error::Http)?;

        let unescaped = format!(
            "{}/{}/{key}",
            endpoint.target.trim_end_matches('/'),
            escape(&self.container, "")
        );
        let escaped = format!(
            "{}/{}/{}",
            endpoint.target.trim_end_matches('/'),
            escape(&self.container, ""),
            escape(key, "/")
        );
        let string_to_sign = format!("GET\n{expires_at}\n{unescaped}");
        let signature = hmac_sha1_hex(temp_url_key.as_bytes(), string_to_sign.as_bytes());

        let scheme = if endpoint.tls { "https" } else { "http" };
        let url = format!(
            "{scheme}://{}:{}{escaped}?temp_url_sig={signature}&temp_url_expires={expires_at}",
            endpoint.host, endpoint.port
        );

        Ok(match self.fog_host.as_deref() {
            Some(fog_host) => url.replacen(
                &format!("{}:{}", endpoint.host, endpoint.port),
                dynamic_fog_host(fog_host, key)
                    .split_once("://")
                    .map_or(fog_host, |(_, authority)| authority),
                1,
            ),
            None => url,
        })
    }

    fn object_endpoint(&self, key: &str) -> Result<Endpoint, Error> {
        let storage_url = self.storage_url()?;
        Endpoint::parse(&format!(
            "{storage_url}/{}/{}",
            escape(&self.container, ""),
            escape(key, "/")
        ))
        .map_err(Error::Http)
    }

    pub fn put(&self, key: &str, body: &[u8], content_type: Option<&str>) -> Result<(), Error> {
        let endpoint = self.object_endpoint(key)?;
        let mut headers = vec![
            ("X-Auth-Token".to_owned(), self.token()?),
            (
                "Cache-Control".to_owned(),
                "public, max-age=315576000, immutable".to_owned(),
            ),
        ];
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        }
        let response =
            http::perform("PUT", &endpoint, &headers, body, self.timeouts).map_err(Error::Http)?;
        if response.is_success() {
            Ok(())
        } else {
            Err(Error::Service {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            })
        }
    }

    pub fn delete(&self, key: &str) -> Result<(), Error> {
        let endpoint = self.object_endpoint(key)?;
        let headers = vec![("X-Auth-Token".to_owned(), self.token()?)];
        let response = http::perform("DELETE", &endpoint, &headers, &[], self.timeouts)
            .map_err(Error::Http)?;
        if response.is_success() || response.status == 404 {
            Ok(())
        } else {
            Err(Error::Service {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            })
        }
    }

    pub fn copy_to_local_file(&self, key: &str, destination: &Path) -> Result<bool, Error> {
        let endpoint = self.object_endpoint(key)?;
        let headers = vec![("X-Auth-Token".to_owned(), self.token()?)];
        let response =
            http::perform("GET", &endpoint, &headers, &[], self.timeouts).map_err(Error::Http)?;
        if !response.is_success() {
            return Ok(false);
        }
        std::fs::write(destination, &response.body)
            .map_err(|error| Error::Io(error.to_string()))?;
        Ok(true)
    }
}

pub fn dynamic_fog_host(fog_host: &str, key: &str) -> String {
    if !fog_host.contains("%d") {
        return fog_host.to_owned();
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    fog_host.replacen("%d", &(hash % 4).to_string(), 1)
}

fn hmac_sha1_hex(key: &[u8], data: &[u8]) -> String {
    let pkey = openssl::pkey::PKey::hmac(key).expect("HMAC key");
    let mut signer =
        openssl::sign::Signer::new(openssl::hash::MessageDigest::sha1(), &pkey).expect("signer");
    signer.update(data).expect("HMAC update");
    crate::vendor::hex::lower(&signer.sign_to_vec().expect("HMAC finish"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_keeps_the_dash_only_without_extra_characters() {
        assert_eq!(escape("x.y-z_0", ""), "x.y-z_0");
        assert_eq!(escape("x.y-z_0", "/"), "x.y%2Dz_0");
        assert_eq!(escape("a/b", ""), "a%2Fb");
        assert_eq!(escape("a/b", "/"), "a/b");
        assert_eq!(escape("a b", "/"), "a%20b");
        assert_eq!(escape("\u{1F600}", ""), "%F0%9F%98%80");
    }

    #[test]
    fn a_percent_d_host_shards_stably() {
        let first = dynamic_fog_host("https://cdn%d.example", "a/b/c");
        let second = dynamic_fog_host("https://cdn%d.example", "a/b/c");
        assert_eq!(first, second);
        assert!(first.starts_with("https://cdn"));
        assert_eq!(
            dynamic_fog_host("https://cdn.example", "a/b/c"),
            "https://cdn.example"
        );
    }
}
