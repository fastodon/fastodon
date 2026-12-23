use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_STATUSES_LIMIT};
use crate::auth::{AccessToken, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::quote::Quote;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses/{status_id}/quotes", get(index))
        .route(
            "/api/v1/statuses/{status_id}/quotes/{id}/revoke",
            post(revoke),
        )
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(status_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    let viewer_account_id = user
        .0
        .as_ref()
        .filter(|user| user.user_id != 0)
        .map(|user| user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, viewer_account_id).await?;
    let user = user
        .0
        .ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = (user.user_id != 0).then_some(user.account_id);

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);
    let cursor = params.cursor();

    let mut excluded: Vec<i64> = Vec::new();
    if let Some(account_id) = viewer_account_id {
        let mut redis = state.redis.clone();
        let account = crate::models::account::find(state.reading(), account_id).await?;
        excluded = account
            .excluded_from_timeline_account_ids(state.reading(), &mut redis)
            .await?;
    }

    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        "quotes.id",
        limit,
        cursor.max_id,
        cursor.since_id,
        4,
    );
    let sql = format!(
        "SELECT quotes.id, quotes.status_id FROM quotes \
         JOIN statuses ON statuses.id = quotes.status_id \
         WHERE quotes.quoted_status_id = $1 AND quotes.state = $2 \
           AND NOT (statuses.account_id = ANY($3)){}",
        page.sql
    );

    let mut query = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql))
        .bind(status.id)
        .bind(crate::models::quote::State::Accepted.value())
        .bind(&excluded);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let records_continue = rows.len() as i64 == limit;
    let pagination_since_id = rows.first().map(|(quote_id, _)| *quote_id);
    let pagination_max_id = records_continue.then(|| rows[rows.len() - 1].0);

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());

    for (_, quoted_by_status_id) in &rows {
        if viewer_account_id != Some(status.account_id) {
            let filter = crate::policies::status_policy::LoadedStatusFilterFacts::load(
                state.reading(),
                *quoted_by_status_id,
                viewer_account_id,
            )
            .await?;
            if filter.filtered() {
                continue;
            }
        }
        let Some(row) =
            crate::models::status::StatusRow::find_by_id(state.reading(), *quoted_by_status_id)
                .await?
        else {
            continue;
        };
        let doc = crate::app::lib::inline_renderer::status_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            false,
            now,
        )
        .await?;
        documents.push(crate::app::serializers::ap_serializer::render_rest(&doc));
    }

    let base = renderer.ctx.routes.api_v1_status_quotes_url(status.id);
    let mut carried = params.carried();
    let next_path = pagination_max_id.map(|max_id| {
        let mut params = carried.clone();
        params.push(("max_id".to_owned(), max_id.to_string()));
        pagination::url_with(&base, &params)
    });
    let prev_path = pagination_since_id.map(|since_id| {
        carried.push(("since_id".to_owned(), since_id.to_string()));
        pagination::url_with(&base, &carried)
    });

    let mut response = (
        pagination::headers(next_path.as_deref(), prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response();
    caching_concern::cache_if_unauthenticated(&mut response);
    Ok(response)
}

pub async fn revoke(
    State(state): State<AppState>,
    user: AccessToken,
    Path((status_id, id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let viewer_account_id = (user.user_id != 0).then_some(user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, viewer_account_id).await?;
    user.require_scope(&["write", "write:statuses"])?;
    user.require_user()?;
    let id = crate::auth::parse_id(&id)?;

    let mut quote = quote_for(&state, status.id, id).await?;

    if !crate::policies::quote::revoke(
        &crate::policies::Actor {
            role: &crate::models::user_role::UserRole::nobody(),
            everyone_permissions: 0,
            current_account_id: Some(user.account_id),
            current_user_id: Some(user.user_id),
        },
        &crate::policies::Record {
            quoted_account_id: quote.quoted_account_id,
            ..default_record()
        },
    ) {
        return Err(AppError::NotPermitted);
    }

    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let created = crate::app::services::activitypub_context::signature_created(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let quoting_status_id = quote.status_id;

    let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
        loader: &loader,
        authorized_fetch_mode: state.authorized_fetch_mode().await?,
        created: &created,
    };

    let payload = match crate::app::serializers::ap_hydrate::delete_quote_authorization(
        state.writing(),
        &runtime.renderer,
        &quote,
    )
    .await?
    {
        Some((doc, signer)) => Some(
            crate::app::serializers::ap_hydrate::sign_always(
                state.writing(),
                &runtime.renderer,
                &payload_context,
                &doc,
                &signer,
                true,
            )
            .await?,
        ),
        None => None,
    };

    crate::app::services::revoke_quote_service::call(
        state.writing(),
        &mut redis,
        &mut quote,
        move |_| payload,
    )
    .await?;

    Ok(Json(
        base_controller::render_status(
            &state,
            quoting_status_id,
            user.account_id,
            &base_controller::Overrides::default(),
        )
        .await?,
    ))
}

async fn quote_for(state: &AppState, quoted_status_id: i64, status_id: i64) -> AppResult<Quote> {
    sqlx::query_as::<_, Quote>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM quotes WHERE quoted_status_id = $1 AND status_id = $2",
        crate::models::quote::COLUMNS
    )))
    .bind(quoted_status_id)
    .bind(status_id)
    .fetch_optional(state.writing())
    .await?
    .ok_or(AppError::NotFound)
}

fn default_record() -> crate::policies::Record<'static> {
    crate::policies::Record {
        role: None,
        account_role: None,
        account_id: None,
        user_id: None,
        target_account_id: None,
        quoted_account_id: None,
        published: false,
        notification_sent: false,
        pending: false,
        confirmed: false,
        approved: false,
        instance_actor: false,
        suspended_temporarily: false,
        suspension_origin_local: false,
        appeal_eligible: false,
        distributable: false,
        reported: false,
        viewable_through_normal_policy: false,
        required_permissions: Vec::new(),
    }
}
