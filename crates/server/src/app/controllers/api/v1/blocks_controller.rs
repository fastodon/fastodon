use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/blocks", get(index))
        .route("/api/v1/mutes", get(mutes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Block,
    Mute,
}

impl Kind {
    fn table(self) -> &'static str {
        match self {
            Kind::Block => "blocks",
            Kind::Mute => "mutes",
        }
    }
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["follow", "read", "read:blocks"])?;
    render(&state, &user, raw.as_deref(), Kind::Block).await
}

pub async fn mutes(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["follow", "read", "read:mutes"])?;
    render(&state, &user, raw.as_deref(), Kind::Mute).await
}

async fn render(
    state: &AppState,
    user: &CurrentUser,
    raw: Option<&str>,
    kind: Kind,
) -> AppResult<Response> {
    let params = Params::from_query(raw);
    params.require_valid()?;

    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let cursor = params.cursor();
    let table = kind.table();
    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        &format!("{table}.id"),
        limit,
        cursor.max_id,
        cursor.since_id,
        2,
    );

    let sql = format!(
        "SELECT {table}.id, {table}.target_account_id FROM {table} \
         JOIN accounts ON accounts.id = {table}.target_account_id \
         WHERE {table}.account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL{}",
        page.sql
    );

    let mut query =
        sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());

    for (_, target_account_id) in &rows {
        let Some(target) =
            crate::models::account::find_by_id(state.reading(), *target_account_id).await?
        else {
            continue;
        };
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &target,
            None,
        )
        .await?;

        let doc = match kind {
            Kind::Block => doc,
            Kind::Mute => doc.attr(
                "mute_expires_at",
                mute_expires_at(state, user.account_id, target.id).await?,
            ),
        };
        documents.push(crate::app::serializers::ap_serializer::render_rest(&doc));
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let base = match kind {
        Kind::Block => renderer.routes().api_v1_blocks_url(),
        Kind::Mute => renderer.routes().api_v1_mutes_url(),
    };
    let window = pagination::window(&base, &params, &ids, limit, false);

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}

async fn mute_expires_at(
    state: &AppState,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<Value> {
    let expires_at: Option<Option<chrono::NaiveDateTime>> = sqlx::query_scalar(
        "SELECT expires_at FROM mutes WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(account_id)
    .bind(target_account_id)
    .fetch_optional(state.reading())
    .await?;

    let now = chrono::Utc::now().naive_utc();
    Ok(match expires_at.flatten().filter(|at| *at > now) {
        Some(at) => Value::String(
            at.and_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        ),
        None => Value::Null,
    })
}
