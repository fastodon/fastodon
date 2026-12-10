use crate::vendor::ruby_string::is_blank;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::domain_block::{self, DomainBlockChanges, DomainBlockRecord, Severity};
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;
pub const MAX_LIMIT: i64 = 500;

pub const PAGINATION_PARAMS: [&str; 1] = ["limit"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/domain_blocks", get(index).post(create))
        .route(
            "/api/v1/admin/domain_blocks/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:domain_blocks"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:domain_blocks"])
}

fn serialize(record: &DomainBlockRecord) -> rest_serializer::AdminDomainBlock {
    rest_serializer::AdminDomainBlock {
        id: record.id,
        domain: record.rule.public_domain(),
        digest: record.rule.domain_digest(),
        created_at: record.created_at.and_utc(),
        severity: record.rule.severity.name().to_owned(),
        reject_media: record.rule.reject_media,
        reject_reports: record.rule.reject_reports,
        private_comment: record.private_comment.clone(),
        public_comment: record.public_comment.clone(),
        obfuscate: record.rule.obfuscate,
    }
}

fn rendered(record: &DomainBlockRecord) -> Value {
    ap_serializer::render_rest(&rest_serializer::admin_domain_block(&serialize(record)))
}

fn changes_from(params: &Parameters) -> DomainBlockChanges {
    let flag = |key: &str| {
        params
            .get(key)
            .map(crate::vendor::active_model::truthy_json)
    };
    DomainBlockChanges {
        severity: params
            .string("severity")
            .as_deref()
            .and_then(Severity::from_name),
        reject_media: flag("reject_media"),
        reject_reports: flag("reject_reports"),
        obfuscate: flag("obfuscate"),
        private_comment: params
            .get("private_comment")
            .map(|_| params.string("private_comment")),
        public_comment: params
            .get("public_comment")
            .map(|_| params.string("public_comment")),
    }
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

    let records = domain_block::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::domain_block::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_domain_blocks_url();
    let carried: Vec<(String, String)> = query_pairs(raw.as_deref())
        .into_iter()
        .filter(|(key, _)| PAGINATION_PARAMS.contains(&key.as_str()))
        .collect();
    let window = pagination::window_with(&base, &carried, &ids, limit, true);

    let body: Vec<Value> = records.iter().map(rendered).collect();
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
    let record = find(&state, id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::domain_block::show)?;
    Ok(Json(rendered(&record)).into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::domain_block::create)?;

    let locale = crate::app::controllers::concerns::localized::LocaleRequest::from_uri_headers(
        request.uri(),
        request.headers(),
    )
    .resolve(
        &state.env,
        user.resource_owner()
            .and_then(|user| user.locale.as_deref()),
    );
    let params = Parameters::from_request(request).await?;
    let domain = params.string("domain").unwrap_or_default();
    let changes = changes_from(&params);

    let candidate = crate::models::domain_block::DomainBlock {
        domain: domain.clone(),
        severity: changes.severity.unwrap_or(Severity::Silence),
        reject_media: changes.reject_media.unwrap_or(false),
        reject_reports: changes.reject_reports.unwrap_or(false),
        obfuscate: changes.obfuscate.unwrap_or(false),
    };

    let existing = if is_blank(&domain) {
        None
    } else {
        domain_block::rule_for_db(state.reading(), Some(&domain)).await?
    };

    if let Some(existing) = &existing {
        let normalized = crate::vendor::addressable_host::normalize_domain(Some(&domain))
            .ok()
            .flatten()
            .unwrap_or_default();
        if existing.domain == normalized || !candidate.stricter_than(existing) {
            let existing_record = domain_block::rule_record_for(state.reading(), &existing.domain)
                .await?
                .ok_or(AppError::NotFound)?;
            let message = crate::app::controllers::controllers_i18n::t_with(
                &locale,
                "admin.domain_blocks.existing_domain_block",
                &[("name", &existing.domain)],
            );
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(ap_serializer::render_rest(
                    &rest_serializer::admin_existing_domain_block_error(
                        &message,
                        &serialize(&existing_record),
                    ),
                )),
            )
                .into_response());
        }
    }

    let id = domain_block::create_record(state.writing(), &domain, &changes).await?;
    let record = find(&state, id).await?;

    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::domain_block(),
        vec![Value::from(record.id)],
    )
    .await?;

    log(&state, &user, "create", &record).await?;
    Ok(Json(rendered(&record)).into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = find(&state, id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::domain_block::update)?;

    let params = Parameters::from_request(request).await?;
    let changes = changes_from(&params);
    let severity_changed = domain_block::update_record(state.writing(), &record, &changes).await?;
    let record = find(&state, id).await?;

    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::domain_block(),
        vec![Value::from(record.id), Value::Bool(severity_changed)],
    )
    .await?;

    log(&state, &user, "update", &record).await?;
    Ok(Json(rendered(&record)).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = find(&state, id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::domain_block::destroy)?;

    crate::app::services::unblock_domain_service::call(state.writing(), record.id).await?;

    log(&state, &user, "destroy", &record).await?;
    Ok(Json(json!({})).into_response())
}

async fn find(state: &AppState, id: i64) -> AppResult<DomainBlockRecord> {
    domain_block::find_by_id(state.reading(), id)
        .await?
        .ok_or(AppError::NotFound)
}

async fn log(
    state: &AppState,
    user: &OptionalCurrentUser,
    action: &str,
    record: &DomainBlockRecord,
) -> AppResult<()> {
    let Some(current) = user.resource_owner() else {
        return Ok(());
    };
    log_action(
        state.writing(),
        current.account_id,
        action,
        LogTarget {
            target_type: Some("DomainBlock".to_owned()),
            target_id: Some(record.id),
            human_identifier: Some(record.rule.to_log_human_identifier().to_owned()),
            ..LogTarget::default()
        },
    )
    .await?;
    Ok(())
}
