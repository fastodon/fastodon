use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options, Resolved};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::concerns::cache_concern;
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const SUPPORTED_COLLECTIONS: [&str; 2] = ["featured", "tags"];

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn actor_collection_id(segment: &str) -> Option<&str> {
    let id = segment.strip_suffix(".json").unwrap_or(segment);
    SUPPORTED_COLLECTIONS.contains(&id).then_some(id)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/collections/{id}",
            get(show_by_username),
        )
        .route(
            "/ap/users/{account_id}/collections/{id}",
            get(show_by_account_id),
        )
}

async fn show_by_username(
    State(state): State<AppState>,
    Path((username, id)): Path<(String, String)>,
    env: RequestEnv,
) -> AppResult<Response> {
    show(&state, Param::Username(&username), &id, &env).await
}

async fn show_by_account_id(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((account_id, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Result<Response, AppError> {
    if id
        .strip_suffix(".json")
        .unwrap_or(&id)
        .parse::<i64>()
        .is_ok()
    {
        return Ok(crate::app::controllers::collections_controller::show_ap(
            State(state),
            peer,
            headers,
            uri,
            Path((account_id, id)),
            env,
        )
        .await);
    }
    show(&state, Param::IdString(&account_id), &id, &env).await
}

async fn show(
    state: &AppState,
    param: Param<'_>,
    raw_id: &str,
    env: &RequestEnv,
) -> AppResult<Response> {
    let resolved =
        match base_controller::resolve(state, env, Some(param), &Options::default()).await? {
            Ok(resolved) => resolved,
            Err(response) => return Ok(response),
        };

    let id = actor_collection_id(raw_id).ok_or(AppError::NotFound)?;
    let unauthorized = check_authorization(state, &resolved).await?;
    let ordered = id == "featured";

    let mut response = if unauthorized {
        let json = render_collection(state, &resolved, id, ordered, true).await?;
        base_controller::render(&json)
    } else {
        let mut redis = state.redis.clone();
        let key = format!(
            "activitypub/collections/show:{}",
            crate::app::presenters::activitypub_presenter::collection_presenter::cache_key(
                collection_id(state, &resolved, id).as_deref()
            )
        );
        let body = cache_concern::render_with_cache(&mut redis, &key, EXPIRES_IN, || async {
            let json = render_collection(state, &resolved, id, ordered, false).await?;
            Ok(crate::vendor::active_support_json::encode(&json))
        })
        .await?;
        base_controller::render_body(body)
    };

    base_controller::expires_in(&mut response, EXPIRES_IN, resolved.public_fetch_mode());
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}

fn collection_id(state: &AppState, resolved: &Resolved, id: &str) -> Option<String> {
    state
        .runtime
        .renderer
        .ctx
        .uris
        .collection_uri_for(&base_controller::account_ref(resolved.account()), id)
        .ok()
}

async fn check_authorization(state: &AppState, resolved: &Resolved) -> AppResult<bool> {
    if !resolved.authorized_fetch_mode {
        return Ok(false);
    }
    let Some(signed) = resolved.signed_request_account() else {
        return Ok(false);
    };

    let account = resolved.account();
    if account
        .is_blocking(state.reading(), None, signed.id)
        .await?
    {
        return Ok(true);
    }

    match signed.domain.as_deref() {
        Some(domain) => {
            account
                .is_domain_blocking(state.reading(), None, domain)
                .await
        }
        None => Ok(false),
    }
}

async fn render_collection(
    state: &AppState,
    resolved: &Resolved,
    id: &str,
    ordered: bool,
    unauthorized: bool,
) -> AppResult<serde_json::Value> {
    let account = resolved.account();
    let items = if unauthorized {
        Vec::new()
    } else {
        match id {
            "featured" => featured_items(state, account).await?,
            _ => tag_items(state, account).await?,
        }
    };

    Ok(ap::render(&ap::collection(&Collection {
        id: collection_id(state, resolved, id),
        ordered,
        size: Some(items.len() as i64),
        items: Some(items),
        ..Default::default()
    })))
}

async fn featured_items(state: &AppState, account: &AccountRow) -> AppResult<Vec<Node>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT statuses.id FROM statuses \
         INNER JOIN status_pins ON status_pins.status_id = statuses.id \
         WHERE statuses.deleted_at IS NULL AND status_pins.account_id = $1 \
         ORDER BY status_pins.created_at DESC",
    )
    .bind(account.id)
    .fetch_all(state.reading())
    .await?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let mut items = Vec::with_capacity(ids.len());

    for row in crate::models::status::StatusRow::find_by_ids(state.reading(), &ids).await? {
        if row.decision().is_distributable() {
            let note = crate::app::serializers::ap_hydrate::note(
                state.reading(),
                &mut redis,
                renderer,
                &row,
                now,
            )
            .await?;
            items.push(Node::Document(ap::note(&renderer.ctx, &note)));
        } else {
            let author = crate::models::account::find(state.reading(), row.account_id).await?;
            match ap::status_uri(
                &renderer.ctx,
                &crate::app::lib::inline_renderer::status_ref(&row, &author, None),
            ) {
                Some(uri) => items.push(Node::Text(uri)),
                None => items.push(Node::Null),
            }
        }
    }

    Ok(items)
}

async fn tag_items(state: &AppState, account: &AccountRow) -> AppResult<Vec<Node>> {
    let featured =
        crate::models::featured_tag::FeaturedTag::for_account(state.reading(), account.id).await?;
    let tag_ids: Vec<i64> = featured.iter().map(|record| record.tag_id).collect();
    let tags = crate::models::tag::TagRow::find_many(state.reading(), &tag_ids).await?;
    let mut items = Vec::with_capacity(featured.len());

    for (record, tag) in featured.into_iter().zip(tags) {
        let display_name = record.display_name(&tag);
        items.push(Node::Document(ap::hashtag(
            &state.runtime.renderer.ctx,
            &ap::Hashtag {
                display_name,
                name: tag.name.clone(),
                featured_tag: Some(ap::FeaturedTagRef {
                    account_username: account.username.clone(),
                    tag_name: tag.name.clone(),
                }),
            },
        )));
    }

    Ok(items)
}
