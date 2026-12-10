use crate::vendor::active_model::truthy;
use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{
    query_pairs, Params, DEFAULT_ACCOUNTS_LIMIT,
};
use crate::app::services::activitypub_context;
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::{app::serializers::ap_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/accounts/search", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;

    let pairs = query_pairs(raw.as_deref());
    let value =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let account = account::find(state.reading(), user.account_id).await?;
    let options = crate::app::services::account_search_service::Options {
        limit: params.limit(DEFAULT_ACCOUNTS_LIMIT, None),
        offset: value("offset")
            .map(crate::vendor::ruby_coerce::to_i)
            .unwrap_or(0),
        resolve: truthy(value("resolve")),
        following: truthy(value("following")),
        use_searchable_text: false,
        query_fasp: false,
    };

    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
    let store = runtime.storage_backend()?;
    let storage = Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };

    let ids = crate::app::services::account_search_service::call(
        &mut context,
        &storage,
        value("q").unwrap_or_default(),
        Some(&account),
        &options,
    )
    .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents = Vec::with_capacity(ids.len());
    for row in account::find_by_ids(state.reading(), &ids).await? {
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            Some(user.account_id),
        )
        .await?;
        documents.push(ap_serializer::render_rest(&doc));
    }

    Ok(Json(Value::Array(documents)))
}
