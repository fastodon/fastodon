use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::serializers::rest_serializer as rest;
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;
use crate::models::status_edit::StatusEdit;
use crate::{app::serializers::ap_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/statuses/{status_id}/history", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(status_id): Path<String>,
) -> AppResult<Response> {
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, viewer_account_id).await?;
    user.require_scope(&["read", "read:statuses"])?;
    let edits = StatusEdit::ordered(state.reading(), status.id).await?;
    let quote = crate::app::lib::inline_renderer::find_quote(state.reading(), status.id).await?;
    let now = chrono::Utc::now();
    let viewer = viewer_account_id
        .map(|account_id| crate::app::lib::inline_renderer::Viewer::new(account_id, now));
    let context = Context {
        quote: quote.as_ref(),
        viewer: viewer.as_ref(),
        now,
    };

    let documents = if edits.is_empty() {
        vec![render_snapshot(&state, &status, context).await?]
    } else {
        let mut out = Vec::with_capacity(edits.len());
        for edit in &edits {
            out.push(render_edit(&state, &status, edit, context).await?);
        }
        out
    };

    let mut response = Json(Value::Array(documents)).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

async fn account_doc(
    state: &AppState,
    account_id: Option<i64>,
) -> AppResult<Option<ap_serializer::Doc>> {
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let Some(account) = crate::models::account::find_by_id(state.reading(), account_id).await?
    else {
        return Ok(None);
    };
    let mut redis = state.redis.clone();
    Ok(Some(
        crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            &state.runtime.renderer,
            &account,
            None,
        )
        .await?,
    ))
}

#[derive(Clone, Copy)]
struct Context<'a> {
    quote: Option<&'a crate::app::lib::inline_renderer::QuoteRow>,
    viewer: Option<&'a crate::app::lib::inline_renderer::Viewer>,
    now: chrono::DateTime<chrono::Utc>,
}

async fn render_edit(
    state: &AppState,
    status: &StatusRow,
    edit: &StatusEdit,
    context: Context<'_>,
) -> AppResult<Value> {
    let mut snapshot = status.clone();
    snapshot.text = edit.text.clone();
    snapshot.spoiler_text = edit.spoiler_text.clone();
    snapshot.sensitive = edit.sensitive.unwrap_or(false);
    snapshot.ordered_media_attachment_ids = edit.ordered_media_attachment_ids.clone();

    render(
        state,
        Version {
            snapshot: &snapshot,
            created_at: edit.created_at,
            poll_options: edit.poll_options.clone(),
            account_id: edit.account_id,
            quote_id: edit.quote_id,
            media_descriptions: Some(edit.media_descriptions.as_deref().unwrap_or_default()),
        },
        context,
    )
    .await
}

async fn render_snapshot(
    state: &AppState,
    status: &StatusRow,
    context: Context<'_>,
) -> AppResult<Value> {
    let poll_options = match status.poll_id {
        Some(poll_id) => crate::models::poll::PollRow::find_optional(state.reading(), poll_id)
            .await?
            .map(|poll| poll.options),
        None => None,
    };

    render(
        state,
        Version {
            snapshot: status,
            created_at: status.edited_at.unwrap_or(status.created_at),
            poll_options,
            account_id: Some(status.account_id),
            quote_id: context.quote.map(|quote| quote.id),
            media_descriptions: None,
        },
        context,
    )
    .await
}

struct Version<'a> {
    snapshot: &'a StatusRow,
    created_at: chrono::NaiveDateTime,
    poll_options: Option<Vec<String>>,
    account_id: Option<i64>,
    quote_id: Option<i64>,
    media_descriptions: Option<&'a [Option<String>]>,
}

async fn render(state: &AppState, version: Version<'_>, context: Context<'_>) -> AppResult<Value> {
    let Version {
        snapshot,
        created_at,
        poll_options,
        account_id,
        quote_id,
        media_descriptions,
    } = version;
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let author = crate::models::account::find(state.reading(), snapshot.account_id).await?;

    let content = crate::app::lib::inline_renderer::format_status_content(
        state.reading(),
        &mut redis,
        renderer,
        snapshot,
    )
    .await?;

    let mut emojifiable = format!("{} {}", snapshot.text, snapshot.spoiler_text);
    if let Some(options) = poll_options.as_ref() {
        for option in options {
            emojifiable.push(' ');
            emojifiable.push_str(option);
        }
    }

    let emojis = crate::app::lib::inline_renderer::load_emojis(
        state.reading(),
        &mut redis,
        renderer,
        &emojifiable,
        author.domain.as_deref(),
    )
    .await?
    .iter()
    .map(|facts| rest::custom_emoji(&renderer.ctx, facts))
    .collect();

    let media_attachments = match media_descriptions {
        Some(descriptions) => {
            load_media_attachments(state.reading(), renderer, snapshot, descriptions).await?
        }
        None => {
            crate::app::lib::inline_renderer::load_media_attachments(
                state.reading(),
                renderer,
                snapshot,
            )
            .await?
        }
    };
    let quote = match (quote_id, context.quote) {
        (Some(quote_id), Some(current_quote)) if current_quote.id == quote_id => Some(
            crate::app::lib::inline_renderer::build_quote(
                state.reading(),
                &mut redis,
                renderer,
                current_quote,
                crate::app::lib::inline_renderer::StatusView {
                    shallow: true,
                    viewer: context.viewer,
                    source_requested: false,
                    now: context.now,
                },
            )
            .await?,
        ),
        (Some(_), _) => Some(rest::quote(
            &rest::QuoteState {
                state: "pending".to_owned(),
                accepted: false,
                quoted_status_present: false,
                quoted_status_reblog: false,
                source_requested: false,
                filter_state: None,
            },
            None,
        )),
        (None, _) => None,
    };

    Ok(ap_serializer::render_rest(&rest::status_edit(
        &rest::StatusEdit {
            content,
            spoiler_text: Some(snapshot.spoiler_text.clone()),
            sensitive: snapshot.sensitive,
            created_at: created_at.and_utc(),
            poll_options,
            account: account_doc(state, account_id).await?,
            media_attachments,
            emojis,
            quote,
        },
    )))
}

async fn load_media_attachments(
    pool: &sqlx::PgPool,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    status: &StatusRow,
    descriptions: &[Option<String>],
) -> AppResult<Vec<ap_serializer::Doc>> {
    let rows = MediaAttachmentRow::for_status(pool, status.id).await?;
    let ids = status
        .ordered_media_attachment_ids
        .as_deref()
        .unwrap_or_default();
    let mut documents = Vec::new();
    for (index, id) in ids
        .iter()
        .take(crate::models::status::MEDIA_ATTACHMENTS_LIMIT)
        .enumerate()
    {
        let Some(row) = rows.iter().find(|row| row.id == *id) else {
            continue;
        };
        let mut facts = row.facts(&renderer.paperclip, status.deleted_at.is_some());
        facts.description = descriptions.get(index).cloned().flatten();
        documents.push(rest::media_attachment(&renderer.ctx, &facts));
    }
    Ok(documents)
}
