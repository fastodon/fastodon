use crate::vendor::ruby_string::is_blank;
use std::path::PathBuf;

use serde_json::Value;

use crate::config::env::{self, Env, RailsEnv};
use crate::support::paperclip::storage::http;

pub const REQUEST_STRATEGY: &str = "mastodon";
pub const BASE_ROOT_STRATEGY: &str = "base";
pub const PRODUCTION_ROOT_STRATEGY: &str = "bypass_with_warning";
pub const JOURNAL: bool = false;
pub const USE_AFTER_COMMIT_CALLBACKS: bool = false;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Elasticsearch {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<String>,
    pub api_key: Option<String>,
    pub prefix: Option<String>,
    pub ca_file: Option<PathBuf>,
    pub preset: crate::app::chewy::Preset,
    pub number_of_replicas: i64,
    pub root_strategy: &'static str,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Http(#[from] http::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("Elasticsearch returned HTTP {status}: {body}")]
    Status { status: u16, body: String },
    #[error("Elasticsearch request task failed: {0}")]
    Join(String),
    #[error("Elasticsearch response has no hits array")]
    MissingHits,
    #[error("Elasticsearch scroll response has no scroll identifier")]
    MissingScroll,
    #[error("Elasticsearch bulk request failed: {0}")]
    Bulk(Value),
}

impl Error {
    pub fn is_connection_failed(&self) -> bool {
        matches!(
            self,
            Self::Http(http::Error::NoAddress(_) | http::Error::Connect(_))
        )
    }
}

impl Elasticsearch {
    pub fn resolve(env: &Env, rails_env: RailsEnv) -> Self {
        let preset = env::presence(env, "ES_PRESET");
        Self {
            enabled: enabled(env),
            host: env::fetch(env, "ES_HOST", "localhost").to_owned(),
            port: env::get(env, "ES_PORT")
                .and_then(|port| port.parse().ok())
                .unwrap_or(9200),
            user: env::presence(env, "ES_USER").map(str::to_owned),
            password: env::presence(env, "ES_PASS").map(str::to_owned),
            api_key: env::presence(env, "ES_API_KEY").map(str::to_owned),
            prefix: env::get(env, "ES_PREFIX").map(str::to_owned),
            ca_file: env::presence(env, "ES_CA_FILE").map(PathBuf::from),
            preset: crate::app::chewy::Preset::resolve(preset),
            number_of_replicas: if preset.is_none() || preset == Some("single_node_cluster") {
                0
            } else {
                1
            },
            root_strategy: if rails_env.is_production() {
                PRODUCTION_ROOT_STRATEGY
            } else {
                BASE_ROOT_STRATEGY
            },
        }
    }

    pub fn from_process() -> Self {
        let env = env::process();
        Self::resolve(env, RailsEnv::from_env(env))
    }

    pub fn url(&self, path: &str) -> String {
        if self.host.contains("://") {
            format!("{}:{}{path}", self.host, self.port)
        } else {
            format!("http://{}:{}{path}", self.host, self.port)
        }
    }

    pub fn index_name(&self, base: &str) -> String {
        match self.prefix.as_deref().filter(|prefix| !is_blank(prefix)) {
            Some(prefix) => format!("{prefix}_{base}"),
            None => base.to_owned(),
        }
    }

    fn specifications_index_name(&self) -> String {
        self.index_name("chewy_specifications")
    }

    fn headers(&self, content_type: Option<&str>) -> Vec<(String, String)> {
        let mut headers = vec![("Accept".to_owned(), "application/json".to_owned())];
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_owned(), content_type.to_owned()));
        }
        // `Elasticsearch::Client#api_key` sends the key and drops `user` and `password`.
        if let Some(api_key) = &self.api_key {
            headers.push(("Authorization".to_owned(), format!("ApiKey {api_key}")));
        } else if let Some(user) = &self.user {
            let password = self.password.as_deref().unwrap_or_default();
            let credentials =
                crate::vendor::base64::strict_encode64(format!("{user}:{password}").as_bytes());
            headers.push(("Authorization".to_owned(), format!("Basic {credentials}")));
        }
        headers
    }

    fn request_bytes(
        &self,
        method: &str,
        path: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Result<Value, Error> {
        let endpoint = http::Endpoint::parse(&self.url(path))?;
        let response = http::perform_with_ca(
            method,
            &endpoint,
            &self.headers(content_type),
            body,
            http::Timeouts::default(),
            self.ca_file.as_deref(),
        )?;
        if !response.is_success() {
            return Err(Error::Status {
                status: response.status,
                body: String::from_utf8_lossy(&response.body).into_owned(),
            });
        }
        Ok(serde_json::from_slice(&response.body)?)
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, Error> {
        let encoded = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        self.request_bytes(method, path, body.map(|_| "application/json"), &encoded)
    }

    pub async fn info(&self) -> Option<Value> {
        if !self.enabled {
            return None;
        }
        self.system_info().await.ok()
    }

    pub async fn system_info(&self) -> Result<Value, Error> {
        let config = self.clone();
        tokio::task::spawn_blocking(move || config.request("GET", "/", None))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn cluster_health(&self) -> Result<Value, Error> {
        let config = self.clone();
        tokio::task::spawn_blocking(move || config.request("GET", "/_cluster/health", None))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn index_mapping(
        &self,
        index: crate::app::chewy::Index,
    ) -> Result<Option<Value>, Error> {
        let config = self.clone();
        let name = self.index_name(index.base_name());
        tokio::task::spawn_blocking(move || {
            let response = match config.request("GET", &format!("/{name}/_mapping"), None) {
                Ok(response) => response,
                Err(Error::Status { status: 404, .. }) => return Ok(None),
                Err(error) => return Err(error),
            };
            Ok(response
                .get(&name)
                .and_then(|index| index.get("mappings"))
                .cloned())
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn specifications_replicas(&self) -> Result<Option<i64>, Error> {
        let config = self.clone();
        let name = self.specifications_index_name();
        tokio::task::spawn_blocking(move || {
            let response = match config.request("GET", &format!("/{name}/_settings"), None) {
                Ok(response) => response,
                Err(Error::Status { status: 404, .. }) => return Ok(None),
                Err(error) => return Err(error),
            };
            Ok(response
                .get(&name)
                .and_then(|index| index.get("settings"))
                .and_then(|settings| settings.get("index"))
                .and_then(|index| index.get("number_of_replicas"))
                .and_then(|value| {
                    value
                        .as_i64()
                        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
                }))
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn store_size(&self) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        let config = self.clone();
        let stats = tokio::task::spawn_blocking(move || config.request("GET", "/_stats", None))
            .await
            .ok()?
            .ok()?;
        Some(
            stats
                .get("indices")?
                .as_object()?
                .values()
                .filter_map(|index| {
                    index
                        .get("primaries")?
                        .get("store")?
                        .get("size_in_bytes")?
                        .as_i64()
                })
                .sum(),
        )
    }

    pub async fn search_ids(&self, index: &str, body: &Value) -> Result<Vec<i64>, Error> {
        let response = self.search(index, body).await?;
        let hits = response
            .get("hits")
            .and_then(|hits| hits.get("hits"))
            .and_then(Value::as_array)
            .ok_or(Error::MissingHits)?;
        Ok(hits
            .iter()
            .map(|hit| {
                hit.get("_id")
                    .and_then(|id| {
                        id.as_str()
                            .and_then(|id| id.parse().ok())
                            .or_else(|| id.as_i64())
                    })
                    .unwrap_or(0)
            })
            .collect())
    }

    pub async fn search_string_ids(&self, index: &str, body: &Value) -> Result<Vec<String>, Error> {
        let response = self.search(index, body).await?;
        let hits = response
            .get("hits")
            .and_then(|hits| hits.get("hits"))
            .and_then(Value::as_array)
            .ok_or(Error::MissingHits)?;
        Ok(hits
            .iter()
            .filter_map(|hit| hit.get("_id").and_then(Value::as_str).map(str::to_owned))
            .collect())
    }

    pub async fn search(&self, index: &str, body: &Value) -> Result<Value, Error> {
        let config = self.clone();
        let path = format!("/{index}/_search");
        let body = body.clone();
        tokio::task::spawn_blocking(move || config.request("POST", &path, Some(&body)))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn create_index(&self, index: crate::app::chewy::Index) -> Result<Value, Error> {
        let config = self.clone();
        let path = format!("/{}", self.index_name(index.base_name()));
        let body = index.specification(self.preset);
        tokio::task::spawn_blocking(move || config.request("PUT", &path, Some(&body)))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn purge_index(&self, index: crate::app::chewy::Index) -> Result<Value, Error> {
        let config = self.clone();
        let name = self.index_name(index.base_name());
        let body = index.specification(self.preset);
        tokio::task::spawn_blocking(move || {
            match config.request("DELETE", &format!("/{name}"), None) {
                Ok(_) | Err(Error::Status { status: 404, .. }) => {}
                Err(error) => return Err(error),
            }
            config.request("PUT", &format!("/{name}"), Some(&body))
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn specification_changed(
        &self,
        index: crate::app::chewy::Index,
    ) -> Result<bool, Error> {
        let config = self.clone();
        let stash = self.specifications_index_name();
        let id = index.base_name().to_owned();
        let current = index.specification(self.preset);
        tokio::task::spawn_blocking(move || {
            let body = serde_json::json!({
                "query": { "ids": { "values": [id] } },
                "size": 1,
            });
            let response = match config.request("POST", &format!("/{stash}/_search"), Some(&body)) {
                Ok(response) => response,
                Err(Error::Status { status: 404, .. }) => return Ok(true),
                Err(error) => return Err(error),
            };
            let encoded = response
                .get("hits")
                .and_then(|hits| hits.get("hits"))
                .and_then(Value::as_array)
                .and_then(|hits| hits.first())
                .and_then(|hit| hit.get("_source"))
                .and_then(|source| source.get("specification"))
                .and_then(Value::as_str);
            let Some(encoded) = encoded else {
                return Ok(true);
            };
            let locked: Value = serde_json::from_slice(&crate::vendor::base64::decode64(encoded))?;
            Ok(current != locked)
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn lock_specification(&self, index: crate::app::chewy::Index) -> Result<(), Error> {
        let config = self.clone();
        let stash = self.specifications_index_name();
        let id = index.base_name().to_owned();
        let current = index.specification(self.preset);
        tokio::task::spawn_blocking(move || {
            let stash_body = serde_json::json!({
                "settings": {
                    "index": { "number_of_replicas": config.number_of_replicas },
                },
                "mappings": {
                    "properties": { "specification": { "type": "binary" } },
                },
            });
            match config.request("PUT", &format!("/{stash}"), Some(&stash_body)) {
                Ok(_) => {}
                Err(Error::Status { status: 400, body })
                    if body.contains("resource_already_exists_exception") => {}
                Err(error) => return Err(error),
            }
            let specification =
                crate::vendor::base64::strict_encode64(serde_json::to_string(&current)?.as_bytes());
            let body = serde_json::json!({ "specification": specification });
            config.request(
                "PUT",
                &format!("/{stash}/_doc/{id}?refresh=true"),
                Some(&body),
            )?;
            Ok(())
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn reset_specifications(&self) -> Result<(), Error> {
        let config = self.clone();
        let stash = self.specifications_index_name();
        tokio::task::spawn_blocking(move || {
            match config.request("DELETE", &format!("/{stash}"), None) {
                Ok(_) | Err(Error::Status { status: 404, .. }) => Ok(()),
                Err(error) => Err(error),
            }
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn update_specification(&self, index: crate::app::chewy::Index) -> Result<(), Error> {
        let config = self.clone();
        let name = self.index_name(index.base_name());
        let settings = index.settings(self.preset);
        let analysis = serde_json::json!({
            "settings": { "analysis": settings["settings"]["analysis"] },
        });
        let mappings = index.mappings();
        tokio::task::spawn_blocking(move || {
            config.request("POST", &format!("/{name}/_close"), None)?;
            config.request("PUT", &format!("/{name}/_settings"), Some(&analysis))?;
            config.request("PUT", &format!("/{name}/_mapping"), Some(&mappings))?;
            config.request("POST", &format!("/{name}/_open"), None)?;
            Ok(())
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn delete_by_query(
        &self,
        index: crate::app::chewy::Index,
        query: &Value,
    ) -> Result<Value, Error> {
        let config = self.clone();
        let path = format!("/{}/_delete_by_query", self.index_name(index.base_name()));
        let body = serde_json::json!({ "query": query });
        tokio::task::spawn_blocking(move || config.request("POST", &path, Some(&body)))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn set_refresh_interval(
        &self,
        index: crate::app::chewy::Index,
        refresh_interval: Value,
    ) -> Result<Value, Error> {
        let config = self.clone();
        let path = format!("/{}/_settings", self.index_name(index.base_name()));
        let body = serde_json::json!({ "index": { "refresh_interval": refresh_interval } });
        tokio::task::spawn_blocking(move || config.request("PUT", &path, Some(&body)))
            .await
            .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn scroll_ids(
        &self,
        index: crate::app::chewy::Index,
        batch_size: usize,
    ) -> Result<Vec<Vec<String>>, Error> {
        let config = self.clone();
        let name = self.index_name(index.base_name());
        tokio::task::spawn_blocking(move || {
            let body = serde_json::json!({
                "size": batch_size,
                "sort": ["_doc"],
                "_source": false,
                "query": { "match_all": {} },
            });
            let mut response =
                config.request("POST", &format!("/{name}/_search?scroll=1m"), Some(&body))?;
            let mut scroll_id = response
                .get("_scroll_id")
                .and_then(Value::as_str)
                .ok_or(Error::MissingScroll)?
                .to_owned();
            let result: Result<_, Error> = (|| {
                let mut batches = Vec::new();
                loop {
                    let hits = response
                        .get("hits")
                        .and_then(|hits| hits.get("hits"))
                        .and_then(Value::as_array)
                        .ok_or(Error::MissingHits)?;
                    if hits.is_empty() {
                        break;
                    }
                    batches.push(
                        hits.iter()
                            .filter_map(|hit| {
                                hit.get("_id").and_then(Value::as_str).map(str::to_owned)
                            })
                            .collect(),
                    );
                    response = config.request(
                        "POST",
                        "/_search/scroll",
                        Some(&serde_json::json!({ "scroll": "1m", "scroll_id": scroll_id })),
                    )?;
                    scroll_id = response
                        .get("_scroll_id")
                        .and_then(Value::as_str)
                        .ok_or(Error::MissingScroll)?
                        .to_owned();
                }
                Ok(batches)
            })();
            let cleared = config.request(
                "DELETE",
                "/_search/scroll",
                Some(&serde_json::json!({ "scroll_id": [scroll_id] })),
            );
            let batches = result?;
            cleared?;
            Ok(batches)
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))?
    }

    pub async fn bulk(&self, operations: &[Value]) -> Result<Value, Error> {
        let mut body = Vec::new();
        for operation in operations {
            serde_json::to_writer(&mut body, operation)?;
            body.push(b'\n');
        }
        let config = self.clone();
        let response = tokio::task::spawn_blocking(move || {
            config.request_bytes("POST", "/_bulk", Some("application/x-ndjson"), &body)
        })
        .await
        .map_err(|error| Error::Join(error.to_string()))??;
        if response.get("errors").and_then(Value::as_bool) == Some(true) {
            return Err(Error::Bulk(response));
        }
        Ok(response)
    }
}

pub fn enabled(env: &Env) -> bool {
    env::is_true(env, "ES_ENABLED")
}

pub fn enabled_from_process() -> bool {
    enabled(env::process())
}
