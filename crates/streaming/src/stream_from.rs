use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::channels::StreamOptions;
use crate::database::Database;
use crate::filters;
use crate::queries;
use crate::subscriptions::Listener;

pub type Transmit = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Clone, Default)]
pub struct FilterCache(Arc<Mutex<FilterCacheState>>);

#[derive(Default)]
struct FilterCacheState {
    filters: Option<Arc<filters::CachedFilters>>,
    generation: u64,
}

pub fn invalidate_filter_cache(cache: &FilterCache) {
    if let Ok(mut state) = cache.0.lock() {
        state.filters = None;
        state.generation = state.generation.wrapping_add(1);
    }
}

fn encode_payload(payload: &Value) -> std::borrow::Cow<'_, str> {
    match payload {
        Value::String(payload) => std::borrow::Cow::Borrowed(payload),
        other => std::borrow::Cow::Owned(other.to_string()),
    }
}

#[derive(Debug, Clone)]
pub struct Viewer {
    pub account_id: Option<i64>,
    pub chosen_languages: Option<Vec<String>>,
}

pub fn build_listener_with_cache(
    pool: Database,
    viewer: Viewer,
    options: StreamOptions,
    transmit: Transmit,
    filter_cache: FilterCache,
) -> Listener {
    Arc::new(move |message: &Value| {
        let (Some(event), Some(payload)) = (message.get("event"), message.get("payload")) else {
            return;
        };
        if !crate::subscriptions::js_truthy(event) || !crate::subscriptions::js_truthy(payload) {
            return;
        }
        let Some(event) = event.as_str() else {
            return;
        };

        let needs_filtering =
            options.needs_filtering && matches!(event, "update" | "status.update");

        if !needs_filtering {
            transmit(event, &encode_payload(payload));
            return;
        }

        if filters::filtered_by_feed_settings(payload, options.filter_local, options.filter_remote)
        {
            return;
        }

        if filters::filtered_by_language(payload, viewer.chosen_languages.as_deref()) {
            return;
        }

        let Some(account_id) = viewer.account_id else {
            transmit(event, &encode_payload(payload));
            return;
        };

        let pool = pool.clone();
        let transmit = Arc::clone(&transmit);
        let event = event.to_string();
        let payload = payload.clone();
        let filter_cache = filter_cache.clone();

        tokio::spawn(async move {
            match apply_database_filters(&pool, account_id, payload, &filter_cache).await {
                Ok(Some(filtered)) => transmit(&event, &encode_payload(&filtered)),
                Ok(None) => {}
                Err(err) => {
                    tracing::error!(error = %err, "Error filtering streamed status");
                }
            }
        });
    })
}

async fn apply_database_filters(
    pool: &Database,
    account_id: i64,
    payload: Value,
    filter_cache: &FilterCache,
) -> Result<Option<Value>, String> {
    let (status_account_id, target_account_ids) = parse_account_ids(&payload)?;
    let mut conn = pool
        .acquire()
        .await
        .map_err(|err| err.detail().to_string())?;

    if !target_account_ids.is_empty()
        && queries::is_blocked_or_muted(
            &mut *conn,
            account_id,
            status_account_id,
            &target_account_ids,
        )
        .await
        .map_err(|err| err.to_string())?
    {
        return Ok(None);
    }

    if let Some(domain) = filters::account_domain(&payload) {
        if queries::is_domain_blocked(&mut *conn, account_id, &domain)
            .await
            .map_err(|err| err.to_string())?
        {
            return Ok(None);
        }
    }

    if payload.get("filtered").is_some() {
        return Ok(Some(payload));
    }

    let (cached, generation) = {
        let state = filter_cache
            .0
            .lock()
            .map_err(|_| "Custom filter cache lock poisoned".to_owned())?;
        (state.filters.as_ref().map(Arc::clone), state.generation)
    };

    let cached = match cached {
        Some(cached) => cached,
        None => {
            let rows = queries::custom_filters(&mut *conn, account_id)
                .await
                .map_err(|err| err.to_string())?;
            let loaded = Arc::new(filters::build_cached_filters(&rows));

            let mut state = filter_cache
                .0
                .lock()
                .map_err(|_| "Custom filter cache lock poisoned".to_owned())?;
            if state.generation == generation {
                Arc::clone(state.filters.get_or_insert_with(|| Arc::clone(&loaded)))
            } else {
                loaded
            }
        }
    };

    let results = filters::apply_filters(&cached, &payload, chrono::Utc::now().naive_utc());

    Ok(Some(filters::payload_with_filter_results(
        payload, &results,
    )))
}

fn parse_account_ids(payload: &Value) -> Result<(i64, Vec<i64>), String> {
    let target_account_ids: Vec<i64> = filters::target_account_ids(payload)
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| format!("Invalid account id in Redis payload: {id}"))
        })
        .collect::<Result<_, _>>()?;

    let status_account_id = payload
        .pointer("/account/id")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing account id in Redis payload".to_owned())?
        .parse()
        .map_err(|_| "Invalid status account id in Redis payload".to_owned())?;
    Ok((status_account_id, target_account_ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    type Captured = Arc<Mutex<Vec<(String, String)>>>;

    fn build_listener(
        pool: Database,
        viewer: Viewer,
        options: StreamOptions,
        transmit: Transmit,
    ) -> Listener {
        build_listener_with_cache(pool, viewer, options, transmit, FilterCache::default())
    }

    fn collector() -> (Transmit, Captured) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handle = Arc::clone(&seen);
        let transmit: Transmit = Arc::new(move |event: &str, payload: &str| {
            handle
                .lock()
                .unwrap()
                .push((event.to_string(), payload.to_owned()));
        });
        (transmit, seen)
    }

    fn offline_pool() -> Database {
        // No idle timeout or lifetime, so the pool starts no task and needs no runtime.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_lazy("postgresql://127.0.0.1:1/none")
            .expect("pool builds");
        Database::new(pool)
    }

    fn viewer() -> Viewer {
        Viewer {
            account_id: None,
            chosen_languages: None,
        }
    }

    fn local_status() -> Value {
        json!({
            "id": "1",
            "language": "en",
            "account": { "id": "9", "username": "alice", "acct": "alice" },
            "mentions": [],
        })
    }

    #[test]
    fn passes_through_when_filtering_is_off() {
        let (transmit, seen) = collector();
        let listener = build_listener(offline_pool(), viewer(), StreamOptions::default(), transmit);

        listener(&json!({ "event": "update", "payload": local_status() }));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn non_update_events_are_never_filtered() {
        let (transmit, seen) = collector();
        let listener = build_listener(
            offline_pool(),
            viewer(),
            StreamOptions {
                needs_filtering: true,
                filter_local: true,
                filter_remote: true,
            },
            transmit,
        );

        listener(&json!({ "event": "delete", "payload": "12345" }));

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0], ("delete".to_string(), "12345".to_string()));
    }

    #[test]
    fn messages_without_event_or_payload_are_dropped() {
        let (transmit, seen) = collector();
        let listener = build_listener(offline_pool(), viewer(), StreamOptions::default(), transmit);

        listener(&json!({ "event": "update" }));
        listener(&json!({ "payload": local_status() }));
        listener(&json!({}));
        listener(&json!({ "event": "", "payload": local_status() }));
        listener(&json!({ "event": "update", "payload": null }));
        listener(&json!({ "event": "update", "payload": false }));
        listener(&json!({ "event": "update", "payload": 0 }));
        listener(&json!({ "event": "update", "payload": "" }));

        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn feed_settings_suppress_before_any_query() {
        let (transmit, seen) = collector();
        let listener = build_listener(
            offline_pool(),
            viewer(),
            StreamOptions {
                needs_filtering: true,
                filter_local: true,
                filter_remote: false,
            },
            transmit,
        );

        listener(&json!({ "event": "update", "payload": local_status() }));
        assert!(
            seen.lock().unwrap().is_empty(),
            "local status should be filtered"
        );
    }

    #[test]
    fn language_filtering_suppresses_before_any_query() {
        let (transmit, seen) = collector();
        let listener = build_listener(
            offline_pool(),
            Viewer {
                account_id: None,
                chosen_languages: Some(vec!["de".to_string()]),
            },
            StreamOptions {
                needs_filtering: true,
                ..Default::default()
            },
            transmit,
        );

        listener(&json!({ "event": "update", "payload": local_status() }));
        assert!(
            seen.lock().unwrap().is_empty(),
            "en status should be filtered"
        );
    }

    #[test]
    fn anonymous_streams_skip_the_block_checks() {
        let (transmit, seen) = collector();
        let listener = build_listener(
            offline_pool(),
            Viewer {
                account_id: None,
                chosen_languages: Some(vec!["en".to_string()]),
            },
            StreamOptions {
                needs_filtering: true,
                ..Default::default()
            },
            transmit,
        );

        listener(&json!({ "event": "update", "payload": local_status() }));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn object_payloads_are_json_encoded() {
        assert_eq!(encode_payload(&json!({ "id": "1" })), r#"{"id":"1"}"#);
        assert_eq!(encode_payload(&json!("12345")), "12345");
    }

    #[test]
    fn malformed_account_ids_fail_closed_before_database_access() {
        let mut payload = local_status();
        payload["account"]["id"] = json!("not-an-id");
        assert!(parse_account_ids(&payload).is_err());

        let mut payload = local_status();
        payload["mentions"] = json!([{ "id": "not-an-id" }]);
        assert!(parse_account_ids(&payload).is_err());
    }

    #[test]
    fn filters_changed_clears_the_request_local_cache() {
        let cache = FilterCache::default();
        {
            let mut state = cache.0.lock().unwrap();
            state.filters = Some(Arc::new(filters::build_cached_filters(&[])));
        }

        invalidate_filter_cache(&cache);

        let state = cache.0.lock().unwrap();
        assert!(state.filters.is_none());
        assert_eq!(state.generation, 1);
    }
}
