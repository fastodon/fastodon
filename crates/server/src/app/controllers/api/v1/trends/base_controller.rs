use axum::http::HeaderMap;

use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::error::AppResult;
use crate::models::trends::query::Query;
use crate::AppState;

pub fn content_locale(state: &AppState) -> String {
    crate::app::controllers::concerns::localized::content_locale(
        &crate::app::controllers::concerns::localized::current_locale(&state.env),
    )
}

pub async fn enabled(state: &AppState) -> AppResult<bool> {
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trends")
        .await
}

pub fn query(state: &AppState, account_id: Option<i64>, offset: i64, limit: i64) -> Query {
    let mut query = Query::default()
        .allowed()
        .in_locale([content_locale(state)])
        .offset(offset)
        .limit(limit);
    if let Some(account_id) = account_id {
        query = query.filtered_for(account_id);
    }
    query
}

pub fn pagination_headers(
    base_url: &str,
    params: &Params,
    offset: i64,
    limit: i64,
    returned: usize,
) -> HeaderMap {
    let carried = params.carried();

    let next = (returned as i64 == limit).then(|| {
        let mut next = carried.clone();
        next.push(("offset".to_owned(), (offset + limit).to_string()));
        pagination::url_with(base_url, &next)
    });

    let prev = (offset > limit).then(|| {
        let mut prev = carried.clone();
        prev.push(("offset".to_owned(), (offset - limit).to_string()));
        pagination::url_with(base_url, &prev)
    });

    pagination::headers(next.as_deref(), prev.as_deref())
}

pub fn admin_query(offset: i64, limit: i64) -> Query {
    Query::default().offset(offset).limit(limit)
}

pub async fn manage_taxonomies(
    state: &AppState,
    user: &crate::auth::OptionalCurrentUser,
) -> AppResult<bool> {
    let Some(current) = user.resource_owner() else {
        return Ok(false);
    };
    let pundit = crate::app::controllers::concerns::authorization::PunditUser::load(
        state.reading(),
        Some(current.account_id),
        Some(current.user_id),
        current.user.role_id,
    )
    .await?;
    Ok(pundit.permits(crate::policies::tag::review))
}
