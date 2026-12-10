use crate::vendor::active_model::truthy;
use axum::extract::{RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{query_pairs, Params};
use crate::app::controllers::concerns::async_refreshes_concern;
use crate::app::services::activitypub_context;
use crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier;
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const RESULTS_LIMIT: i64 = 20;

pub const ASYNC_REFRESH_RETRY_SECONDS: i64 = 3;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/search", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:search"])?;

    let pairs = query_pairs(raw.as_deref());
    let value =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let query = value("q")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| crate::vendor::action_controller::parameter_missing("q"))?;

    let signed_in = user.resource_owner().is_some();
    if !signed_in {
        if value("offset").is_some_and(|value| !value.is_empty()) {
            return Err(AppError::Unauthorized(
                "Search queries pagination is not supported without authentication".to_owned(),
            ));
        }
        if truthy(value("resolve")) {
            return Err(AppError::Unauthorized(
                "Search queries that resolve remote resources are not supported without authentication"
                    .to_owned(),
            ));
        }
    }

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let mut redis = state.redis.clone();
    let mut query_fasp = false;
    let mut async_refresh = None;

    let features = crate::support::mastodon::feature::enabled_features(
        state.runtime.config.experimental_features.as_deref(),
    );
    if crate::support::mastodon::feature::feature_enabled("fasp", &features)
        && headers
            .get(async_refreshes_concern::ASYNC_REFRESH_ID_HEADER)
            .is_none_or(|value| value.is_empty())
    {
        let key = crate::app::workers::fasp::account_search_worker::redis_key(query);
        if !crate::models::async_refresh::AsyncRefresh::new(&mut redis, &key)
            .await?
            .is_running()
        {
            async_refresh = Some(
                crate::models::async_refresh::AsyncRefresh::create(&mut redis, &key, true).await?,
            );
            query_fasp = true;
        }
    }

    let account = match user.resource_owner() {
        Some(user) => Some(crate::models::account::find(state.writing(), user.account_id).await?),
        None => None,
    };

    let options = crate::app::services::search_service::Options {
        kind: value("type").map(str::to_owned),
        limit: params.limit(RESULTS_LIMIT, None),
        offset: value("offset")
            .map(crate::vendor::ruby_coerce::to_i)
            .unwrap_or(0),
        resolve: truthy(value("resolve")),
        following: truthy(value("following")),
        query_fasp,
        account_id: value("account_id").map(crate::vendor::ruby_coerce::to_i),
        min_id: value("min_id").map(crate::vendor::ruby_coerce::to_i),
        max_id: value("max_id").map(crate::vendor::ruby_coerce::to_i),
        exclude_unreviewed: truthy(value("exclude_unreviewed")),
    };

    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut context_redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut context_redis, &loader, &date, now);
    let verifier = DatabaseActorVerifier {
        pool: state.writing(),
        uris: &runtime.renderer.ctx.uris,
        tag_manager: &runtime.renderer.tag_manager,
        ostatus: &runtime.renderer.ctx.ostatus,
        loader: &loader,
        now,
    };
    let store = runtime.storage_backend()?;
    let storage = Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };
    let draft = match &account {
        Some(account) => context.account_key_signer(account.id).await?,
        None => None,
    };
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();

    let results = crate::app::services::search_service::call(
        &verifier,
        &mut context,
        &storage,
        Some(query),
        account.as_ref(),
        &options,
        signer,
    )
    .await?;

    let document = render(&state, &results, account.as_ref().map(|row| row.id), now).await?;
    let mut response = Json(document).into_response();

    if let Some(refresh) = &async_refresh {
        let secret = crate::config::env::get(&state.env, "SECRET_KEY_BASE").unwrap_or_default();
        async_refreshes_concern::add_async_refresh_header(
            &mut response,
            refresh,
            secret,
            ASYNC_REFRESH_RETRY_SECONDS,
        )?;
    }

    Ok(response)
}

async fn render(
    state: &AppState,
    results: &crate::app::services::search_service::Results,
    viewer_account_id: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    let pool = state.reading();

    let mut accounts = Vec::new();
    for row in crate::models::account::find_by_ids(pool, &results.accounts).await? {
        accounts.push(
            crate::app::lib::inline_renderer::account_doc(
                pool,
                &mut redis,
                renderer,
                &row,
                viewer_account_id,
            )
            .await?,
        );
    }

    // `REST::SearchSerializer` renders its statuses for the signed-in user: their
    // `favourited`, `filtered` and `quote_approval.current_user` among the rest.
    let viewer = viewer_account_id.map(|id| crate::app::lib::inline_renderer::Viewer::new(id, now));
    let mut statuses = Vec::new();
    for row in crate::models::status::StatusRow::find_by_ids(pool, &results.statuses).await? {
        statuses.push(
            crate::app::lib::inline_renderer::status_doc_for(
                pool,
                &mut redis,
                renderer,
                &row,
                false,
                viewer.as_ref(),
                now,
            )
            .await?,
        );
    }

    let mut hashtags = Vec::new();
    for id in &results.hashtags {
        if let Some(doc) = crate::app::lib::inline_renderer::tag_doc(
            pool,
            &mut redis,
            renderer,
            *id,
            viewer_account_id,
            now,
        )
        .await?
        {
            hashtags.push(doc);
        }
    }

    let mut collections = Vec::new();
    for id in &results.collections {
        if let Some(doc) =
            crate::app::lib::inline_renderer::collection_doc(pool, renderer, *id, viewer_account_id)
                .await?
        {
            collections.push(doc);
        }
    }

    Ok(ap_serializer::render_rest(&rest_serializer::search(
        &crate::models::search::Search::new(accounts, statuses, hashtags, collections),
    )))
}
