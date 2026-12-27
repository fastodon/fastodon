use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::tag::TagRow;
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/admin/tags", get(index)).route(
        "/api/v1/admin/tags/{id}",
        get(show).put(update).patch(update),
    )
}

pub(crate) async fn serialize(
    state: &AppState,
    record: &TagRow,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    let mut redis = state.redis.clone();
    let history = record
        .history()
        .as_json(&mut redis, chrono::Utc::now())
        .await?;
    let trendable_by_default = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "trendable_by_default")
        .await?;

    let viewer = crate::app::serializers::rest_serializer::TagViewer::load(
        state.reading(),
        record.id,
        viewer_account_id,
    )
    .await?;

    Ok(ap_serializer::render_rest(&rest_serializer::admin_tag(
        &state.runtime.renderer.ctx,
        &rest_serializer::AdminTag {
            tag: rest_serializer::FullTag {
                id: Some(record.id),
                display_name: Some(record.display_name().to_owned()),
                name: record.name.clone(),
                history,
                viewer,
            },
            trendable: record.is_trendable(trendable_by_default),
            usable: record.is_usable(),
            requires_review: record.decision_requires_review(),
            listable: record.is_listable(),
        },
    )))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write"])
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    authorize_read(&user)?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(LIMIT, None);

    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let records = TagRow::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    user.admin()?.authorize(policies::tag::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state.runtime.renderer.ctx.routes.api_v1_admin_tags_url();
    let window = pagination::window(&base, &params, &ids, limit, true);

    let mut body = Vec::with_capacity(records.len());
    for record in &records {
        body.push(serialize(&state, record, viewer_account_id).await?);
    }
    Ok((window.headers(), Json(Value::Array(body))).into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = TagRow::find(state.reading(), id).await?;
    user.admin()?.authorize(policies::tag::show)?;
    Ok(Json(
        serialize(
            &state,
            &record,
            user.resource_owner().map(|user| user.account_id),
        )
        .await?,
    )
    .into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = TagRow::find(state.reading(), id).await?;
    user.admin()?.authorize(policies::tag::update)?;

    let params = Parameters::from_request(request).await?;
    let flag = |key: &str| params.get(key).map(crate::vendor::active_model::cast_json);

    let record = record
        .update_review(
            state.writing(),
            &mut state.redis.clone(),
            params
                .get("display_name")
                .map(crate::vendor::action_controller::to_param_string),
            flag("listable"),
            flag("trendable"),
            flag("usable"),
            chrono::Utc::now().naive_utc(),
        )
        .await?;

    Ok(Json(
        serialize(
            &state,
            &record,
            user.resource_owner().map(|user| user.account_id),
        )
        .await?,
    )
    .into_response())
}
