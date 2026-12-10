use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::concerns::api::pagination;
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::{AppError, AppResult};
use crate::policies::status_policy::AccountRelationshipPolicy;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const PER_PAGE: i64 = 5;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/ap/users/{account_id}/featured_collections", get(index))
        .route(
            "/ap/users/{account_id}/featured_collections.json",
            get(index),
        )
}

pub fn responds_json(env: &RequestEnv) -> bool {
    crate::support::action_dispatch::mime::respond_to(
        &env.mime_negotiation(),
        &[crate::support::action_dispatch::mime::json()],
    )
    .is_some()
}

async fn index(
    State(state): State<AppState>,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    let resolved = match base_controller::resolve(
        &state,
        &env,
        Some(Param::IdString(&account_id)),
        &Options::default(),
    )
    .await?
    {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };

    let account = resolved.account();
    let viewer = resolved.signed_request_account().map(|account| account.id);
    let policy = AccountRelationshipPolicy::load(state.reading(), account.id, viewer).await?;
    if !policy.index_collections() {
        return Err(AppError::Status(404));
    }
    if !responds_json(&env) {
        return Err(AppError::Status(406));
    }

    let requested_page =
        pagination::query_param(raw.as_deref(), "page").filter(|value| !value.is_empty());
    let page_requested = requested_page.is_some();
    let current_page = requested_page
        .as_deref()
        .map(crate::vendor::ruby_coerce::to_i)
        .filter(|page| *page > 0)
        .unwrap_or(1);

    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM collections WHERE account_id = $1")
        .bind(account.id)
        .fetch_one(state.reading())
        .await?;

    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .ap_account_featured_collections_url(account.id);
    let page_url =
        |page: i64| crate::config::routes::with_query(&base, &[("page", Some(page.to_string()))]);

    let json = if page_requested {
        let collections = load_page(&state, account.id, current_page).await?;
        let last_page = ((total + PER_PAGE - 1) / PER_PAGE).max(1);

        let mut items = Vec::with_capacity(collections.len());
        for collection in &collections {
            let collection_account =
                crate::models::account::find(state.reading(), collection.account_id).await?;
            let facts = crate::app::serializers::ap_hydrate::featured_collection_facts(
                state.reading(),
                collection,
                &collection_account,
            )
            .await?;
            items.push(Node::Document(ap::featured_collection(
                &state.runtime.renderer.ctx,
                &facts,
            )));
        }

        ap::render(&ap::collection(&Collection {
            id: Some(page_url(current_page)),
            ordered: false,
            size: Some(total),
            items: Some(items),
            part_of: Some(base.clone()),
            next: (current_page < last_page).then(|| page_url(current_page + 1)),
            prev: (current_page > 1).then(|| page_url(current_page - 1)),
            ..Default::default()
        }))
    } else {
        ap::render(&ap::collection(&Collection {
            id: Some(base.clone()),
            ordered: false,
            size: Some(total),
            first: Some(Node::Text(page_url(1))),
            ..Default::default()
        }))
    };

    let mut response = base_controller::render(&json);
    let expires = if page_requested { 0 } else { EXPIRES_IN };
    base_controller::expires_in(&mut response, expires, resolved.public_fetch_mode());
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        !resolved.public_fetch_mode(),
    );
    Ok(response)
}

async fn load_page(
    state: &AppState,
    account_id: i64,
    page: i64,
) -> AppResult<Vec<crate::models::collection::Collection>> {
    Ok(
        sqlx::query_as::<_, crate::models::collection::Collection>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM collections WHERE account_id = $1 ORDER BY id ASC LIMIT $2 OFFSET $3",
            crate::models::collection::COLUMNS
        )))
        .bind(account_id)
        .bind(PER_PAGE)
        .bind((page - 1) * PER_PAGE)
        .fetch_all(state.reading())
        .await?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_only_route_negotiation_matches_rails() {
        let mut env = RequestEnv {
            path: "/ap/users/1/featured_collections".to_owned(),
            ..Default::default()
        };
        assert!(!responds_json(&env));
        env.path = "/ap/users/1/featured_collections.json".to_owned();
        assert!(responds_json(&env));
        env.path = "/ap/users/1/featured_collections".to_owned();
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "*/*".to_owned());
        assert!(responds_json(&env));
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "text/html".to_owned());
        assert!(!responds_json(&env));
    }
}
