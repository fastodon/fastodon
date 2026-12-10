use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::accounts::credentials_controller;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow, MediaKind};
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer as rest, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/profile", get(show).patch(update).put(update))
        .route(
            "/api/v1/profile/avatar",
            axum::routing::delete(destroy_avatar),
        )
        .route(
            "/api/v1/profile/header",
            axum::routing::delete(destroy_header),
        )
}

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    user.require_scope(&["profile", "read", "read:accounts"])?;
    let account = account::find(state.reading(), user.account_id).await?;
    Ok(Json(profile(&state, &account).await?).into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;

    let mut account = account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;

    match credentials_controller::apply(&state, &mut account, &params, true).await {
        Ok(()) => {}
        Err(AppError::RecordInvalid(error)) => {
            return Ok((
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                Json(error.as_json(
                    &crate::app::controllers::concerns::localized::current_locale_from_process(),
                )),
            )
                .into_response());
        }
        Err(other) => return Err(other),
    }

    distribute(&state, account.id).await?;

    Ok(Json(profile(&state, &account).await?).into_response())
}

pub async fn destroy_avatar(state: State<AppState>, user: CurrentUser) -> AppResult<Response> {
    clear(state, user, MediaKind::Avatar).await
}

pub async fn destroy_header(state: State<AppState>, user: CurrentUser) -> AppResult<Response> {
    clear(state, user, MediaKind::Header).await
}

async fn clear(
    State(state): State<AppState>,
    user: CurrentUser,
    kind: MediaKind,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;

    let mut account = account::find(state.writing(), user.account_id).await?;
    let attachment = match kind {
        MediaKind::Avatar => account.avatar_attachment(),
        MediaKind::Header => account.header_attachment(),
    };
    let backend = state.runtime.storage_backend()?;
    account::clear_media(&mut account, kind);

    let mut redis = state.redis.clone();
    crate::app::services::update_account_service::call_preassigned(
        state.writing(),
        &mut redis,
        &mut account,
        &account::AccountAttributes::default(),
    )
    .await?;
    let _ = crate::support::paperclip::write::destroy(
        &attachment,
        &state.runtime.renderer.paperclip,
        &backend,
    )
    .await;

    distribute(&state, account.id).await?;

    Ok(
        Json(credentials_controller::credential_account(&state, &user, &account).await?)
            .into_response(),
    )
}

async fn distribute(state: &AppState, account_id: i64) -> AppResult<()> {
    let mut redis = state.redis.clone();
    crate::app::workers::activitypub::update_distribution_worker::enqueue_debounced(
        &mut redis, account_id,
    )
    .await?;
    Ok(())
}

pub async fn profile(state: &AppState, account: &AccountRow) -> AppResult<Value> {
    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();

    let note = account.note.clone();
    let local = account.is_local();
    let formatted_note = crate::app::lib::inline_renderer::with_resolved_mentions(
        state.reading(),
        &mut redis,
        renderer,
        move |context| {
            crate::app::helpers::formatting_helper::account_bio_format(&note, local, context)
                .into_string()
        },
    )
    .await?;

    let mut fields = Vec::new();
    for field in account.fields() {
        let facts = crate::app::helpers::formatting_helper::Field {
            value: field.value.clone(),
            verified: field.verified_at.is_some(),
            account_local: local,
            value_for_verification: field.value_for_verification().unwrap_or_default(),
        };
        let formatted_value = crate::app::lib::inline_renderer::with_resolved_mentions(
            state.reading(),
            &mut redis,
            renderer,
            move |context| {
                crate::app::helpers::formatting_helper::account_field_value_format(
                    &facts, true, context,
                )
                .into_string()
            },
        )
        .await?;
        fields.push(rest::ProfileField {
            name: Some(field.name.clone()),
            value: field.value.clone(),
            formatted_value,
            verified_at: field.verified_at.map(|at| at.and_utc()),
        });
    }

    let has_avatar =
        !crate::vendor::ruby_string::is_nil_or_blank(account.avatar_file_name.as_deref());
    let has_header =
        !crate::vendor::ruby_string::is_nil_or_blank(account.header_file_name.as_deref());
    let options = &renderer.paperclip;

    let featured_tags = crate::models::featured_tag::FeaturedTag::for_account_by_statuses_count(
        state.reading(),
        account.id,
    )
    .await?;
    let tag_ids: Vec<i64> = featured_tags.iter().map(|record| record.tag_id).collect();
    let tags = crate::models::tag::TagRow::find_many(state.reading(), &tag_ids).await?;
    let mut featured = Vec::with_capacity(featured_tags.len());
    for (record, tag) in featured_tags.iter().zip(tags) {
        featured.push(rest::featured_tag(
            &renderer.ctx,
            &rest::FeaturedTag {
                id: record.id,
                name: Some(record.display_name(&tag)),
                account_username: account.username.clone(),
                tag_name: tag.name.clone(),
                statuses_count: record.statuses_count,
                last_status_at: record.last_status_at.map(|at| at.date()),
            },
        ));
    }

    Ok(ap_serializer::render_rest(&rest::profile(
        &renderer.ctx,
        &rest::Profile {
            id: account.id,
            display_name: account.display_name.clone(),
            note: account.note.clone(),
            fields,
            formatted_note,
            avatar: has_avatar.then(|| account.avatar_original_url(options)),
            avatar_static: has_avatar.then(|| account.avatar_static_url(options)),
            avatar_description: Some(account.avatar_description.clone()),
            header: has_header.then(|| account.header_original_url(options)),
            header_static: has_header.then(|| account.header_static_url(options)),
            header_description: Some(account.header_description.clone()),
            locked: account.locked,
            bot: account.decision(false).is_bot(),
            hide_collections: account.hide_collections,
            discoverable: account.discoverable,
            indexable: Some(account.indexable),
            show_media: Some(account.show_media),
            show_media_replies: Some(account.show_media_replies),
            show_featured: Some(account.show_featured),
            attribution_domains: account.attribution_domains.clone().unwrap_or_default(),
            featured_tags: featured,
        },
    )))
}
