use axum::http::HeaderMap;
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination;
use crate::error::AppResult;
use crate::AppState;

pub async fn render_statuses(
    state: &AppState,
    ids: &[i64],
    account_id: Option<i64>,
) -> AppResult<Vec<Value>> {
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();

    if let Some(account_id) = account_id {
        return crate::app::lib::status_cache_hydrator::render_many(
            state.reading(),
            &mut redis,
            renderer,
            ids,
            account_id,
            now,
        )
        .await;
    }

    let mut documents = Vec::with_capacity(ids.len());
    for id in ids {
        documents.push(
            crate::app::lib::inline_renderer::render_status_at(
                state.reading(),
                &mut redis,
                renderer,
                *id,
                now,
            )
            .await?,
        );
    }
    Ok(documents)
}

pub fn pagination_headers(base_url: &str, carried: &[(String, String)], ids: &[i64]) -> HeaderMap {
    if ids.is_empty() {
        return HeaderMap::new();
    }

    let mut next = carried.to_vec();
    next.push((
        "max_id".to_owned(),
        ids.last().expect("non-empty").to_string(),
    ));

    let mut prev = carried.to_vec();
    prev.push((
        "min_id".to_owned(),
        ids.first().expect("non-empty").to_string(),
    ));

    pagination::headers(
        Some(&pagination::url_with(base_url, &next)),
        Some(&pagination::url_with(base_url, &prev)),
    )
}
