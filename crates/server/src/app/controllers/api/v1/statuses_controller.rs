use std::collections::BTreeMap;

use axum::body::to_bytes;
use axum::extract::{FromRequest, Multipart, Path, RawQuery, Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::HeaderValue;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller::{self, Overrides};
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::interaction_policies_concern::quote_approval_policy;
use crate::app::controllers::concerns::api::pagination::query_pairs;
use crate::app::controllers::concerns::localized::LocaleRequest;
use crate::app::lib::rate_limiter::{Family, RateLimiter};
use crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier;
use crate::app::services::update_status_service::{self, MediaAttributes, Options, PollOptions};
use crate::auth::{CurrentUser, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::{StatusRow, COLUMNS};
use crate::AppState;

pub const MASTODON_VALIDATION_ERROR: &str = "Mastodon::ValidationError";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/statuses", get(index).post(create))
        .route(
            "/api/v1/statuses/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

#[derive(Debug, Default)]
struct Params {
    status: Option<String>,
    media_ids: Vec<String>,
    media_attributes: Vec<MediaAttributes>,
    poll: Option<PollOptions>,
    sensitive: Option<bool>,
    language: Option<String>,
    spoiler_text: Option<String>,
    quote_approval_policy: Option<String>,
    in_reply_to_id: Option<String>,
    quoted_status_id: Option<String>,
    visibility: Option<String>,
    scheduled_at: Option<String>,
    allowed_mentions: Option<Vec<String>>,
}

impl Params {
    fn from_json(value: Value) -> AppResult<Self> {
        let object = value.as_object().ok_or_else(|| {
            AppError::InvalidParameter("The request body must be an object".to_owned())
        })?;
        let media_ids = object
            .get("media_ids")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(value_string).collect())
            .unwrap_or_default();
        let media_attributes = object
            .get("media_attributes")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(media_attributes_json).collect())
            .unwrap_or_default();
        let poll = object.get("poll").and_then(poll_json);

        Ok(Self {
            status: object.get("status").and_then(value_string),
            media_ids,
            media_attributes,
            poll,
            sensitive: object
                .get("sensitive")
                .and_then(crate::vendor::active_model::cast_json),
            language: object.get("language").and_then(value_string),
            spoiler_text: object.get("spoiler_text").and_then(value_string),
            quote_approval_policy: object.get("quote_approval_policy").and_then(value_string),
            in_reply_to_id: object.get("in_reply_to_id").and_then(value_string),
            quoted_status_id: object.get("quoted_status_id").and_then(value_string),
            visibility: object.get("visibility").and_then(value_string),
            scheduled_at: object.get("scheduled_at").and_then(value_string),
            allowed_mentions: object.get("allowed_mentions").map(|value| {
                value
                    .as_array()
                    .map(|values| values.iter().filter_map(value_string).collect())
                    .unwrap_or_default()
            }),
        })
    }

    fn from_form(raw: &str) -> Self {
        Self::from_pairs(query_pairs(Some(raw)))
    }

    fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        let value = |name: &str| {
            pairs
                .iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        };
        let media_ids = pairs
            .iter()
            .filter(|(key, _)| key == "media_ids[]" || key == "media_ids")
            .map(|(_, value)| value.clone())
            .collect();
        let allowed_mentions_present = pairs
            .iter()
            .any(|(key, _)| key == "allowed_mentions[]" || key == "allowed_mentions");
        let allowed_mentions = allowed_mentions_present.then(|| {
            pairs
                .iter()
                .filter(|(key, _)| key == "allowed_mentions[]" || key == "allowed_mentions")
                .map(|(_, value)| value.clone())
                .collect()
        });
        let mut attributes = BTreeMap::<String, MediaAttributes>::new();
        let mut poll = PollOptions::default();
        let mut poll_present = false;

        for (key, value) in &pairs {
            if let Some((index, field)) = nested_attribute(key, "media_attributes") {
                let entry = attributes.entry(index.to_owned()).or_default();
                match field {
                    "id" => entry.id = value.clone(),
                    "description" => entry.description = Some(Some(value.clone())),
                    "focus" => entry.focus = Some(Some(value.clone())),
                    _ => {}
                }
            }
            if key == "poll[options][]" || key == "poll[options]" {
                poll.options.push(value.clone());
                poll_present = true;
            }
            match key.as_str() {
                "poll[expires_in]" => {
                    poll.expires_in = Some(crate::vendor::ruby_coerce::to_i(value));
                    poll_present = true;
                }
                "poll[multiple]" => {
                    poll.multiple = crate::vendor::active_model::truthy(Some(value));
                    poll_present = true;
                }
                "poll[hide_totals]" => {
                    poll.hide_totals = crate::vendor::active_model::truthy(Some(value));
                    poll_present = true;
                }
                _ => {}
            }
        }

        Self {
            status: value("status"),
            media_ids,
            media_attributes: attributes.into_values().collect(),
            poll: poll_present.then_some(poll),
            sensitive: crate::vendor::active_model::cast(value("sensitive").as_deref()),
            language: value("language"),
            spoiler_text: value("spoiler_text"),
            quote_approval_policy: value("quote_approval_policy"),
            in_reply_to_id: value("in_reply_to_id"),
            quoted_status_id: value("quoted_status_id"),
            visibility: value("visibility"),
            scheduled_at: value("scheduled_at"),
            allowed_mentions,
        }
    }

    async fn from_multipart(mut multipart: Multipart) -> AppResult<Self> {
        let mut pairs = Vec::new();
        let mut thumbnails = BTreeMap::new();
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?
        {
            let name = field.name().unwrap_or_default().to_owned();
            if nested_attribute(&name, "media_attributes")
                .is_some_and(|(_, field)| field == "thumbnail")
            {
                let index = nested_attribute(&name, "media_attributes")
                    .map(|(index, _)| index.to_owned())
                    .unwrap_or_default();
                let original_filename = field.file_name().unwrap_or_default().to_owned();
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|error| AppError::InvalidParameter(error.to_string()))?
                    .to_vec();
                thumbnails.insert(
                    index,
                    update_status_service::UploadedFile {
                        original_filename,
                        bytes,
                    },
                );
                pairs.push((name, String::new()));
            } else {
                let value = field
                    .text()
                    .await
                    .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
                pairs.push((name, value));
            }
        }

        let mut params = Self::from_pairs(pairs.clone());
        for (index, thumbnail) in thumbnails {
            let id_key = format!("media_attributes[{index}][id]");
            let id = pairs
                .iter()
                .rev()
                .find(|(key, _)| key == &id_key)
                .map(|(_, value)| value.as_str())
                .unwrap_or_default();
            if let Some(attributes) = params
                .media_attributes
                .iter_mut()
                .find(|attributes| attributes.id == id)
            {
                attributes.thumbnail = Some(thumbnail);
            }
        }
        Ok(params)
    }

    fn into_update_options(self) -> AppResult<Options> {
        Ok(Options {
            media_ids: Some(self.media_ids),
            media_attributes: Some(self.media_attributes),
            poll: Some(self.poll),
            text: Some(self.status.unwrap_or_default()),
            spoiler_text: Some(self.spoiler_text.unwrap_or_default()),
            sensitive: Some(self.sensitive.unwrap_or(false)),
            language: self.language,
            quote_approval_policy: self
                .quote_approval_policy
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .map(quote_approval_policy)
                .transpose()?,
        })
    }

    fn into_post_options(
        self,
        user: &CurrentUser,
        idempotency: Option<String>,
        default_quote_policy: &str,
        thread_id: Option<i64>,
        quoted_status_id: Option<i64>,
    ) -> AppResult<crate::app::services::post_status_service::Options> {
        let quote_policy = self
            .quote_approval_policy
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(default_quote_policy);
        let quote_approval_policy = quote_approval_policy(quote_policy)?;
        let scheduled_at = match self
            .scheduled_at
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            Some(value) => Some(
                crate::vendor::ruby_datetime::parse_activitypub_datetime(value)
                    .ok_or(AppError::InvalidDate)?
                    .and_utc(),
            ),
            None => None,
        };

        Ok(crate::app::services::post_status_service::Options {
            text: self.status,
            thread_id,
            quoted_status_id,
            quote_approval_policy: Some(quote_approval_policy),
            sensitive: self.sensitive,
            visibility: self.visibility,
            spoiler_text: self.spoiler_text,
            language: self.language,
            scheduled_at,
            poll: self.poll,
            media_ids: Some(self.media_ids),
            application_id: user.application_id,
            idempotency,
            with_rate_limit: true,
            allowed_mentions: self.allowed_mentions.map(|ids| {
                ids.iter()
                    .map(|id| crate::vendor::ruby_coerce::to_i(id))
                    .collect()
            }),
        })
    }

    fn reference_ids(&self) -> (Option<i64>, Option<i64>) {
        (
            present_id(self.in_reply_to_id.as_deref()),
            present_id(self.quoted_status_id.as_deref()),
        )
    }
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let mut ids = Vec::new();
    for (key, value) in query_pairs(raw.as_deref()) {
        if (key == "id[]" || key == "id")
            && !ids.contains(&crate::vendor::ruby_coerce::to_i(&value))
        {
            ids.push(crate::vendor::ruby_coerce::to_i(&value));
        }
    }
    if ids.len()
        > crate::app::controllers::concerns::api::pagination::DEFAULT_STATUSES_LIMIT as usize
    {
        return Err(AppError::RawValidation(
            MASTODON_VALIDATION_ERROR.to_owned(),
        ));
    }
    if ids.is_empty() {
        return Ok(Json(Value::Array(Vec::new())));
    }

    let rows = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM statuses WHERE deleted_at IS NULL AND id = ANY($1) \
         ORDER BY id DESC"
    )))
    .bind(&ids)
    .fetch_all(state.writing())
    .await?;
    let mut documents = Vec::new();
    for status in rows {
        let filter = crate::policies::status_policy::LoadedStatusFilterFacts::load(
            state.writing(),
            status.id,
            viewer_account_id,
        )
        .await?;
        if !filter.filtered() {
            documents.push(render_status(&state, status.id, viewer_account_id).await?);
        }
    }
    Ok(Json(Value::Array(documents)))
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:statuses"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let id = crate::auth::parse_id(&id)?;
    base_controller::set_status(&state, id, viewer_account_id).await?;
    let mut response = Json(render_status(&state, id, viewer_account_id).await?).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> Response {
    let account_id = user.account_id;
    let mut response = match create_inner(state.clone(), user, request).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    };
    if let Err(error) = apply_rate_limit_headers(&mut response, &state, account_id).await {
        return error.into_response();
    }
    response
}

async fn create_inner(state: AppState, user: CurrentUser, request: Request) -> AppResult<Response> {
    user.require_scope(&["write", "write:statuses"])?;
    let locale = LocaleRequest::from_uri_headers(request.uri(), request.headers())
        .resolve(&state.env, user.locale.as_deref());
    let idempotency = request
        .headers()
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let params = request_params(request).await?;
    let (thread_id, quoted_status_id) = params.reference_ids();
    let (thread_id, quoted_status_id) = validate_create_references(
        &state,
        user.account_id,
        thread_id,
        quoted_status_id,
        &locale,
    )
    .await?;
    let settings = crate::models::concerns::user::has_settings::HasSettings::load(
        state.writing(),
        user.user_id,
        &crate::models::user::mailer_locale(),
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    let options = params.into_post_options(
        &user,
        idempotency,
        &settings.setting_default_quote_policy(),
        thread_id,
        quoted_status_id,
    )?;

    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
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
    let draft = context.account_key_signer(user.account_id).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();
    let account = crate::models::account::find(state.writing(), user.account_id).await?;

    let outcome = crate::app::services::post_status_service::call(
        &verifier,
        &mut context,
        &storage,
        &account,
        &options,
        signer,
    )
    .await;
    let response = match outcome {
        Ok(crate::app::services::post_status_service::Outcome::Status(status)) => Json(
            base_controller::render_status(
                &state,
                status.id,
                user.account_id,
                &Overrides::default(),
            )
            .await?,
        )
        .into_response(),
        Ok(crate::app::services::post_status_service::Outcome::Scheduled(scheduled)) => Json(
            crate::app::controllers::api::v1::scheduled_statuses_controller::serialize(
                &state, &scheduled,
            )
            .await?,
        )
        .into_response(),
        Ok(crate::app::services::post_status_service::Outcome::DroppedStatus(status)) => {
            Json(render_dropped_status(&state, &status, user.account_id).await?).into_response()
        }
        Ok(crate::app::services::post_status_service::Outcome::DroppedScheduled(scheduled)) => {
            Json(render_dropped_scheduled(&state, &scheduled).await?).into_response()
        }
        Err(AppError::UnexpectedMentions(account_ids)) => {
            unexpected_mentions_response(&state, &account_ids, user.account_id).await?
        }
        Err(error) => return Err(error),
    };
    Ok(response)
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let account_id = user.account_id;
    let mut response = match update_inner(state.clone(), user, id, request).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    };
    if let Err(error) = apply_rate_limit_headers(&mut response, &state, account_id).await {
        return error.into_response();
    }
    response
}

async fn update_inner(
    state: AppState,
    user: CurrentUser,
    id: String,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:statuses"])?;
    let id = crate::auth::parse_id(&id)?;
    let status = find_owned_status(state.writing(), id, user.account_id).await?;
    let options = request_params(request).await?.into_update_options()?;

    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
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
    let draft = context.account_key_signer(user.account_id).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();

    let updated = update_status_service::call(
        &verifier,
        &mut context,
        &storage,
        &status,
        user.account_id,
        &options,
        signer,
    )
    .await?;
    Ok(Json(
        base_controller::render_status(&state, updated.id, user.account_id, &Overrides::default())
            .await?,
    )
    .into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:statuses"])?;
    let id = crate::auth::parse_id(&id)?;
    let mut status = find_owned_status(state.writing(), id, user.account_id).await?;
    let mut rendering_redis = state.redis.clone();
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now);
    let document = crate::app::serializers::ap_serializer::render_rest(
        &crate::app::lib::inline_renderer::status_doc_for_source(
            state.writing(),
            &mut rendering_redis,
            &state.runtime.renderer,
            &status,
            false,
            Some(&viewer),
            now,
        )
        .await?,
    );

    let mut redis = state.redis.clone();
    status.discard_with_reblogs(state.writing()).await?;
    if let Some(pin) = crate::models::status_pin::StatusPin::find_by_pair(
        state.writing(),
        user.account_id,
        status.id,
    )
    .await?
    {
        pin.destroy(state.writing(), &mut redis).await?;
    }
    let delete_media = crate::app::controllers::concerns::api::pagination::param_truthy(
        &query_pairs(raw.as_deref()),
        "delete_media",
    );
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::removal(),
        vec![
            Value::from(status.id),
            serde_json::json!({ "redraft": !delete_media }),
        ],
    )
    .await?;
    Ok(Json(document))
}

async fn request_params(request: Request) -> AppResult<Params> {
    let content_type = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if content_type.starts_with("multipart/form-data") {
        let multipart = Multipart::from_request(request, &())
            .await
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
        return Params::from_multipart(multipart).await;
    }
    let bytes = to_bytes(
        request.into_body(),
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
    if content_type.starts_with("application/json") {
        if bytes.is_empty() {
            return Ok(Params::default());
        }
        let value = serde_json::from_slice(&bytes)
            .map_err(|error| AppError::InvalidParameter(error.to_string()))?;
        Params::from_json(value)
    } else if content_type.is_empty()
        || content_type.starts_with("application/x-www-form-urlencoded")
    {
        Ok(Params::from_form(&String::from_utf8_lossy(&bytes)))
    } else {
        Err(AppError::InvalidParameter(
            "Unsupported request content type".to_owned(),
        ))
    }
}

fn present_id(value: Option<&str>) -> Option<i64> {
    value
        .filter(|value| !value.trim().is_empty())
        .map(crate::vendor::ruby_coerce::to_i)
}

async fn validate_create_references(
    state: &AppState,
    account_id: i64,
    thread_id: Option<i64>,
    quoted_status_id: Option<i64>,
    locale: &str,
) -> AppResult<(Option<i64>, Option<i64>)> {
    let reply_not_found = || {
        AppError::NotFoundWithMessage(
            crate::app::controllers::controllers_i18n::t(
                locale,
                "statuses.errors.in_reply_not_found",
            )
            .to_owned(),
        )
    };
    let quote_not_found = || {
        AppError::NotFoundWithMessage(
            crate::app::controllers::controllers_i18n::t(
                locale,
                "statuses.errors.quoted_status_not_found",
            )
            .to_owned(),
        )
    };
    if let Some(thread_id) = thread_id {
        let Some(thread) = StatusRow::find_by_id(state.writing(), thread_id).await? else {
            return Err(reply_not_found());
        };
        let policy = crate::policies::status_policy::StatusPolicyFacts::load(
            state.writing(),
            thread.id,
            Some(account_id),
        )
        .await?;
        if !policy.show() {
            return Err(reply_not_found());
        }
    }

    let quoted_status_id = if let Some(quoted_status_id) = quoted_status_id {
        let Some(requested) = StatusRow::find_by_id(state.writing(), quoted_status_id).await?
        else {
            return Err(quote_not_found());
        };
        let quoted = match requested.reblog_of_id {
            Some(proper_id) => StatusRow::find(state.writing(), proper_id).await?,
            None => requested,
        };
        let policy = crate::policies::status_policy::StatusPolicyFacts::load(
            state.writing(),
            quoted.id,
            Some(account_id),
        )
        .await?;
        let quote_policy = quoted
            .decision()
            .quote_policy_for_account_db(state.writing(), Some(account_id))
            .await?;
        if !policy.quote(quote_policy) {
            return Err(quote_not_found());
        }
        Some(quoted.id)
    } else {
        None
    };
    Ok((thread_id, quoted_status_id))
}

async fn render_status(
    state: &AppState,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    match viewer_account_id {
        Some(account_id) => {
            base_controller::render_status(state, status_id, account_id, &Overrides::default())
                .await
        }
        None => {
            let mut redis = state.redis.clone();
            crate::app::lib::inline_renderer::render_status(
                state.writing(),
                &mut redis,
                &state.runtime.renderer,
                status_id,
            )
            .await
        }
    }
}

async fn render_dropped_status(
    state: &AppState,
    status: &crate::app::services::post_status_service::DroppedStatus,
    viewer_account_id: i64,
) -> AppResult<Value> {
    let renderer = &state.runtime.renderer;
    let account = crate::models::account::find(state.writing(), status.account_id).await?;
    let context = crate::app::lib::formatting_context::PreloadedContext::load(
        state.writing(),
        &renderer.ctx.routes,
        &renderer.tag_manager,
        &status.text,
    )
    .await?;
    let quoted_status_url = match status.quoted_status_id {
        Some(id) => match StatusRow::find_by_id(state.writing(), id).await? {
            Some(quoted) => {
                let author =
                    crate::models::account::find(state.writing(), quoted.account_id).await?;
                let target = crate::app::lib::activitypub_tag_manager::Target::Status(
                    crate::app::lib::inline_renderer::status_ref(&quoted, &author, None),
                );
                renderer
                    .ctx
                    .uris
                    .url_for(&target)
                    .or_else(|| renderer.ctx.uri_for(&target))
            }
            None => None,
        },
        None => None,
    };
    let content = crate::app::helpers::formatting_helper::status_content_format(
        &crate::app::helpers::formatting_helper::StatusContent {
            text: status.text.clone(),
            local: true,
            quoted_status_url,
            preloaded_accounts: Vec::new(),
            spoiler_text: status.spoiler_text.clone(),
            poll: status
                .poll
                .as_ref()
                .map(|poll| crate::app::helpers::formatting_helper::Poll {
                    multiple: poll.multiple,
                    options: poll.options.clone(),
                }),
        },
        &context,
    )
    .into_string();
    let mut redis = state.redis.clone();
    let account_document = crate::app::lib::inline_renderer::account_doc(
        state.writing(),
        &mut redis,
        renderer,
        &account,
        Some(viewer_account_id),
    )
    .await?;
    let media_attachments = media_documents(state, &status.media_ids).await?;
    let mut mentions = Vec::new();
    for account_id in &status.mention_ids {
        let Some(mentioned) =
            crate::models::account::find_by_id(state.writing(), *account_id).await?
        else {
            continue;
        };
        mentions.push(crate::app::serializers::rest_serializer::mention(
            &renderer.ctx,
            &crate::app::serializers::rest_serializer::Mention {
                account_id: mentioned.id,
                username: Some(mentioned.username.clone()),
                account: crate::app::lib::inline_renderer::account_ref(&mentioned),
                acct: mentioned.decision(false).pretty_acct(),
            },
        ));
    }
    let application = dropped_application(state, status.application_id).await?;
    let quote = dropped_quote(state, status.quoted_status_id, viewer_account_id).await?;
    let poll = status.poll.as_ref().map(|poll| {
        crate::app::serializers::rest_serializer::poll(
            &renderer.ctx,
            &crate::app::serializers::rest_serializer::Poll {
                id: status.id,
                expires_at: poll
                    .expires_in
                    .map(|seconds| status.created_at + chrono::Duration::seconds(seconds)),
                expired: false,
                multiple: poll.multiple,
                votes_count: 0,
                voters_count: Some(0),
                options: poll
                    .options
                    .iter()
                    .map(
                        |option| crate::app::serializers::rest_serializer::PollOption {
                            title: Some(option.clone()),
                            votes_count: Some(0),
                        },
                    )
                    .collect(),
                emojis: Vec::new(),
                viewer: Some(crate::app::serializers::rest_serializer::PollViewer::default()),
            },
        )
    });
    let policy = crate::app::lib::interaction_policy::InteractionPolicy::from_i64(i64::from(
        status.quote_approval_policy,
    ));
    let document = crate::app::serializers::rest_serializer::status(
        &renderer.ctx,
        &crate::app::serializers::rest_serializer::Status {
            id: status.id,
            created_at: status.created_at,
            in_reply_to_id: status.in_reply_to_id,
            in_reply_to_account_id: status.in_reply_to_account_id,
            sensitive: status.sensitive,
            account_sensitized: account.sensitized_at.is_some(),
            spoiler_text: Some(status.spoiler_text.clone()),
            visibility: crate::models::status::Visibility::from_i32(status.visibility)
                .map(|visibility| visibility.name().to_owned())
                .unwrap_or_default(),
            limited_visibility: status.visibility
                == crate::models::status::Visibility::Limited.as_i32(),
            language: status.language.clone(),
            reference: crate::app::lib::activitypub_tag_manager::StatusRef {
                id: status.id,
                account: crate::app::lib::inline_renderer::account_ref(&account),
                local: true,
                reblog: false,
                object_type: if status.in_reply_to_id.is_some() {
                    crate::app::lib::activitypub_tag_manager::ObjectType::Comment
                } else {
                    crate::app::lib::activitypub_tag_manager::ObjectType::Note
                },
                uri: None,
                url: None,
                conversation: None,
            },
            viewer: Some(crate::app::serializers::rest_serializer::ViewerFlags::default()),
            viewer_is_author: true,
            content,
            show_application: true,
            application,
            account: account_document,
            media_attachments,
            mentions,
            quote,
            poll,
            quote_approval: serde_json::json!({
                "automatic": policy.automatic().as_keys(),
                "manual": policy.manual().as_keys(),
                "current_user": "automatic",
            }),
            ..Default::default()
        },
    );
    Ok(crate::app::serializers::ap_serializer::render_rest(
        &document,
    ))
}

async fn render_dropped_scheduled(
    state: &AppState,
    scheduled: &crate::app::services::post_status_service::DroppedScheduled,
) -> AppResult<Value> {
    let media_attachments = media_documents(state, &scheduled.media_ids).await?;
    let mut document = crate::app::serializers::ap_serializer::render_rest(
        &crate::app::serializers::rest_serializer::scheduled_status(
            &crate::app::serializers::rest_serializer::ScheduledStatus {
                id: 0,
                scheduled_at: scheduled.scheduled_at,
                params: scheduled.params.clone(),
                media_attachments,
            },
        ),
    );
    if let Some(object) = document.as_object_mut() {
        object.insert("id".to_owned(), Value::String(String::new()));
    }
    Ok(document)
}

async fn media_documents(
    state: &AppState,
    ids: &[i64],
) -> AppResult<Vec<crate::app::serializers::ap_serializer::Doc>> {
    let mut documents = Vec::new();
    for id in ids {
        let Some(media) =
            crate::models::media_attachment::MediaAttachmentRow::find_by_id(state.writing(), *id)
                .await?
        else {
            continue;
        };
        documents.push(crate::app::serializers::rest_serializer::media_attachment(
            &state.runtime.renderer.ctx,
            &media.facts(&state.runtime.renderer.paperclip, false),
        ));
    }
    Ok(documents)
}

async fn dropped_application(
    state: &AppState,
    application_id: Option<i64>,
) -> AppResult<Option<crate::app::serializers::ap_serializer::Doc>> {
    let Some(application_id) = application_id else {
        return Ok(None);
    };
    let application: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT name, website FROM oauth_applications WHERE id = $1")
            .bind(application_id)
            .fetch_optional(state.writing())
            .await?;
    Ok(application.map(|(name, website)| {
        crate::app::serializers::rest_serializer::application(
            &crate::app::serializers::rest_serializer::Application { name, website },
        )
    }))
}

async fn dropped_quote(
    state: &AppState,
    quoted_status_id: Option<i64>,
    viewer_account_id: i64,
) -> AppResult<Option<crate::app::serializers::ap_serializer::Doc>> {
    let Some(quoted_status_id) = quoted_status_id else {
        return Ok(None);
    };
    let Some(quoted) = StatusRow::find_by_id(state.writing(), quoted_status_id).await? else {
        return Ok(None);
    };
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(viewer_account_id, now);
    let quoted_document = crate::app::lib::inline_renderer::status_doc_for(
        state.writing(),
        &mut redis,
        &state.runtime.renderer,
        &quoted,
        true,
        Some(&viewer),
        now,
    )
    .await?;
    Ok(Some(crate::app::serializers::rest_serializer::quote(
        &crate::app::serializers::rest_serializer::QuoteState {
            state: if quoted.is_local() {
                "accepted".to_owned()
            } else {
                "pending".to_owned()
            },
            accepted: quoted.is_local(),
            quoted_status_present: true,
            quoted_status_reblog: quoted.reblog_of_id.is_some(),
            source_requested: false,
            filter_state: None,
        },
        Some(quoted_document),
    )))
}

async fn unexpected_mentions_response(
    state: &AppState,
    account_ids: &[i64],
    viewer_account_id: i64,
) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let mut accounts = Vec::with_capacity(account_ids.len());
    for account_id in account_ids {
        accounts.push(
            crate::app::lib::inline_renderer::render_account(
                state.writing(),
                &mut redis,
                &state.runtime.renderer,
                *account_id,
                Some(viewer_account_id),
            )
            .await?,
        );
    }
    Ok((
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        Json(serde_json::json!({
            "error": "Post would be sent to unexpected accounts",
            "unexpected_accounts": accounts,
        })),
    )
        .into_response())
}

async fn apply_rate_limit_headers(
    response: &mut Response,
    state: &AppState,
    account_id: i64,
) -> AppResult<()> {
    let now = chrono::Utc::now();
    let mut redis = state.redis.clone();
    let headers = RateLimiter::new(account_id, Family::Statuses, now.timestamp())
        .to_headers(&mut redis, now)
        .await
        .map_err(|error| match error {
            crate::app::lib::rate_limiter::Error::RateLimitExceeded => AppError::RateLimitExceeded,
            crate::app::lib::rate_limiter::Error::Redis(error) => AppError::Redis(error),
        })?;
    for (name, value) in [
        ("x-ratelimit-limit", headers.limit),
        ("x-ratelimit-remaining", headers.remaining),
        ("x-ratelimit-reset", headers.reset),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
    Ok(())
}

async fn find_owned_status(pool: &sqlx::PgPool, id: i64, account_id: i64) -> AppResult<StatusRow> {
    sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM statuses \
         WHERE deleted_at IS NULL AND id = $1 AND account_id = $2"
    )))
    .bind(id)
    .bind(account_id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)
}

fn value_string(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(value) => Some(value.to_string()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn media_attributes_json(value: &Value) -> Option<MediaAttributes> {
    let object = value.as_object()?;
    let nullable = |name: &str| object.get(name).map(value_string);
    Some(MediaAttributes {
        id: object.get("id").and_then(value_string).unwrap_or_default(),
        thumbnail: None,
        description: nullable("description"),
        focus: nullable("focus"),
    })
}

fn poll_json(value: &Value) -> Option<PollOptions> {
    let object = value.as_object()?;
    Some(PollOptions {
        options: object
            .get("options")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(value_string).collect())
            .unwrap_or_default(),
        expires_in: object
            .get("expires_in")
            .and_then(value_string)
            .map(|value| crate::vendor::ruby_coerce::to_i(&value)),
        multiple: object
            .get("multiple")
            .is_some_and(crate::vendor::active_model::truthy_json),
        hide_totals: object
            .get("hide_totals")
            .is_some_and(crate::vendor::active_model::truthy_json),
    })
}

fn nested_attribute<'a>(key: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = key.strip_prefix(prefix)?.strip_prefix('[')?;
    let (index, rest) = rest.split_once("][")?;
    Some((index, rest.strip_suffix(']')?))
}
