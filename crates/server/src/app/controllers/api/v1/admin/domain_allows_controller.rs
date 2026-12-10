use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::admin::trends::base_controller::pundit;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::domain_allow::{self, DomainAllow};
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;
pub const MAX_LIMIT: i64 = 500;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/domain_allows", get(index).post(create))
        .route(
            "/api/v1/admin/domain_allows/{id}",
            get(show).delete(destroy),
        )
}

fn serialize(record: &DomainAllow) -> Value {
    ap_serializer::render_rest(&rest_serializer::admin_domain_allow(
        &rest_serializer::AdminDomainAllow {
            id: record.id,
            domain: record.domain.clone(),
            created_at: record.created_at.and_utc(),
        },
    ))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:domain_allows"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:domain_allows"])
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    authorize_read(&user)?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(LIMIT, Some(MAX_LIMIT));

    let records = domain_allow::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    pundit(&state, &user)
        .await?
        .authorize(policies::domain_allow::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_domain_allows_url();
    let window = pagination::window(&base, &params, &ids, limit, true);

    let body: Vec<Value> = records.iter().map(serialize).collect();
    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(body)),
    )
        .into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = domain_allow::find(state.reading(), id).await?;
    pundit(&state, &user)
        .await?
        .authorize(policies::domain_allow::show)?;
    Ok(Json(serialize(&record)).into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    pundit(&state, &user)
        .await?
        .authorize(policies::domain_allow::create)?;

    let params = Parameters::from_request(request).await?;
    let domain = params.string("domain").unwrap_or_default();

    let existing = domain_allow::find_by_domain(state.reading(), &domain).await?;
    let record = match existing {
        Some(record) => record,
        None => {
            let mut redis = state.redis.clone();
            let created = domain_allow::create(state.writing(), &mut redis, &domain)
                .await?
                .map_err(|error| AppError::Internal(format!("Validation failed: {error:?}")))?;
            if let Some(current) = user.resource_owner() {
                log_action(
                    state.writing(),
                    current.account_id,
                    "create",
                    LogTarget {
                        target_type: Some("DomainAllow".to_owned()),
                        target_id: Some(created.id),
                        human_identifier: Some(created.to_log_human_identifier().to_owned()),
                        ..LogTarget::default()
                    },
                )
                .await?;
            }
            created
        }
    };

    Ok(Json(serialize(&record)).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = domain_allow::find(state.reading(), id).await?;
    pundit(&state, &user)
        .await?
        .authorize(policies::domain_allow::destroy)?;

    let mut redis = state.redis.clone();
    crate::app::services::unallow_domain_service::call(
        state.writing(),
        &mut redis,
        &state.runtime.config,
        &record,
    )
    .await?;

    if let Some(current) = user.resource_owner() {
        log_action(
            state.writing(),
            current.account_id,
            "destroy",
            LogTarget {
                target_type: Some("DomainAllow".to_owned()),
                target_id: Some(record.id),
                human_identifier: Some(record.to_log_human_identifier().to_owned()),
                ..LogTarget::default()
            },
        )
        .await?;
    }

    Ok(Json(json!({})).into_response())
}
