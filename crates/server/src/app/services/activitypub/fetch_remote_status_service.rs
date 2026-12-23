use redis::AsyncCommands;
use serde_json::Value;

use crate::app::lib::activitypub_activity::ActivityOptions;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::{
    self as process_activity_service, ActorVerifier, ItemOutcome,
};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;

pub const DISCOVERIES_PER_REQUEST: i64 = 1000;

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub prefetched_body: Option<String>,
    pub on_behalf_of: Option<i64>,
    pub expected_actor_uri: Option<String>,
    pub request_id: Option<String>,
    pub depth: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    DomainNotAllowed,
    UnsupportedContext,
    Unusable,
    LocalStatus(i64),
    MissingActor,
    SuspendedActor,
    DiscoveryLimit,
    OrphanedStatus(Option<i64>),
    Performed(Box<ItemOutcome>),
}

impl Outcome {
    /// The status the fetch ends on. A status already known is fetched as an `Update`, whose
    /// `update_status` returns it too, as when searching for its URL.
    pub fn status_id(self) -> Option<i64> {
        use crate::app::lib::activitypub_activity::{create, update};
        use crate::app::services::activitypub_process_activity_service::ItemOutcome;
        match self {
            Outcome::LocalStatus(id) => Some(id),
            Outcome::OrphanedStatus(id) => id,
            Outcome::Performed(item) => match *item {
                ItemOutcome::Create(
                    create::Outcome::Existing(id) | create::Outcome::Created(id),
                )
                | ItemOutcome::Update(update::Outcome::StatusUpdated(id)) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
    options: &Options,
) -> AppResult<Outcome> {
    if crate::app::helpers::domain_control_helper::domain_not_allowed_db(
        context.pool,
        context.config,
        uri,
    )
    .await?
    {
        return Ok(Outcome::DomainNotAllowed);
    }

    let depth = options.depth.unwrap_or(0);
    let request_id = options
        .request_id
        .clone()
        .unwrap_or_else(|| format!("{}-status-{uri}", context.now.timestamp()));

    let json = match &options.prefetched_body {
        Some(body) => crate::app::helpers::json_ld_helper::body_to_json(body, Some(uri)),
        None => match fetch_status(context, uri, options).await? {
            Ok(json) => json,
            Err(404) => {
                return Ok(Outcome::OrphanedStatus(
                    remove_orphan(context, storage, uri).await?,
                ));
            }
            Err(_) => None,
        },
    };

    let Some(json) = json else {
        return Ok(Outcome::Unusable);
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(Outcome::UnsupportedContext);
    }

    let (actor_uri, activity_json, object_uri) = if expected_object_type(&json) {
        let actor_uri = uri_of(crate::app::helpers::json_ld_helper::first_of_value(
            json.get("attributedTo").unwrap_or(&Value::Null),
        ));
        let activity = serde_json::json!({
            "type": "Create",
            "actor": actor_uri,
            "object": json,
        });
        let object_uri = crate::app::lib::activitypub_activity::uri_from_bearcap(
            activity["object"].get("id").and_then(Value::as_str),
        );
        (actor_uri, Some(activity), object_uri)
    } else if expected_activity_type(&json) {
        let actor_uri = uri_of(crate::app::helpers::json_ld_helper::first_of_value(
            json.get("actor").unwrap_or(&Value::Null),
        ));
        let object_uri = crate::app::lib::activitypub_activity::uri_from_bearcap(
            uri_of(json.get("object").cloned().unwrap_or(Value::Null)).as_deref(),
        );
        (actor_uri, Some(json.clone()), object_uri)
    } else {
        (None, None, None)
    };

    let (Some(mut activity_json), Some(object_uri)) = (activity_json, object_uri) else {
        return Ok(Outcome::Unusable);
    };

    let id = json.get("id").and_then(Value::as_str);
    if !trustworthy_attribution(id, actor_uri.as_deref()) {
        return Ok(Outcome::Unusable);
    }
    if options
        .expected_actor_uri
        .as_deref()
        .is_some_and(|expected| actor_uri.as_deref() != Some(expected))
    {
        return Ok(Outcome::Unusable);
    }

    if crate::app::lib::activitypub_tag_manager::local_uri(Some(&object_uri), context.tag_manager) {
        let resolved = crate::app::lib::activitypub_tag_manager::uri_to_resource(
            context.pool,
            Some(&object_uri),
            crate::app::lib::activitypub_tag_manager::ResourceKind::Status,
            context.tag_manager,
            context.ostatus,
        )
        .await?;
        return Ok(match resolved {
            Some(resolved) => Outcome::LocalStatus(resolved.id),
            None => Outcome::Unusable,
        });
    }

    let Some(actor) = account_from_uri(context, storage, actor_uri.as_deref(), &request_id).await?
    else {
        return Ok(Outcome::MissingActor);
    };
    if actor.decision(false).is_suspended() {
        return Ok(Outcome::SuspendedActor);
    }

    if activity_json.get("type").and_then(Value::as_str) == Some("Create") {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM statuses WHERE uri = $1 AND account_id = $2)",
        )
        .bind(&object_uri)
        .bind(actor.id)
        .fetch_one(context.pool)
        .await?;
        if exists {
            activity_json["type"] = Value::String("Update".to_owned());
        }
    }

    let key = format!("status_discovery_per_request:{request_id}");
    let discoveries: i64 = context.redis.incr(&key, 1).await?;
    let _: () = context.redis.expire(&key, 5 * 60).await?;
    if discoveries > DISCOVERIES_PER_REQUEST {
        return Ok(Outcome::DiscoveryLimit);
    }

    let outcome = process_activity_service::perform_activity(
        verifier,
        context,
        storage,
        activity_json,
        &actor,
        ActivityOptions {
            request_id: Some(request_id),
            depth,
            ..ActivityOptions::default()
        },
    )
    .await?;

    Ok(Outcome::Performed(Box::new(outcome)))
}

async fn fetch_status(
    context: &mut Context<'_>,
    uri: &str,
    options: &Options,
) -> AppResult<Result<Option<Value>, u16>> {
    let draft = context.signer_for(options.on_behalf_of).await?;
    let signing =
        draft.map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer);
    let signer = signing.as_ref();

    match crate::app::helpers::json_ld_helper::fetch_resource(
        uri,
        false,
        crate::app::helpers::json_ld_helper::RaiseOnError::All,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await
    {
        Ok(json) => Ok(Ok(json)),
        Err(crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(code)) => {
            Ok(Err(code))
        }
        Err(crate::app::helpers::json_ld_helper::FetchError::Request(error)) => Err(error.into()),
    }
}

async fn account_from_uri(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: Option<&str>,
    request_id: &str,
) -> AppResult<Option<AccountRow>> {
    let existing = crate::app::lib::activitypub_tag_manager::uri_to_resource(
        context.pool,
        uri,
        crate::app::lib::activitypub_tag_manager::ResourceKind::Account,
        context.tag_manager,
        context.ostatus,
    )
    .await?;

    if let Some(resolved) = existing {
        let account = crate::models::account::find(context.pool, resolved.id).await?;
        if !account
            .decision(false)
            .is_possibly_stale(context.now.timestamp())
        {
            return Ok(Some(account));
        }
    }

    let Some(uri) = uri else {
        return Ok(None);
    };

    let fetched = Box::pin(
        crate::app::services::activitypub_fetch_remote_account_service::call(
            context,
            storage,
            uri,
            &crate::app::services::activitypub_fetch_remote_account_service::Options {
                suppress_errors: true,
                request_id: Some(request_id.to_owned()),
                ..Default::default()
            },
        ),
    )
    .await?;

    Ok(fetched.ok().flatten())
}

fn trustworthy_attribution(uri: Option<&str>, attributed_to: Option<&str>) -> bool {
    let (Some(uri), Some(attributed_to)) = (uri, attributed_to) else {
        return false;
    };
    if crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(uri))
        || crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(attributed_to))
    {
        return false;
    }
    !crate::app::helpers::json_ld_helper::non_matching_uri_hosts(uri, Some(attributed_to))
        .unwrap_or(true)
}

fn expected_activity_type(json: &Value) -> bool {
    let Some(declared) = json.get("type") else {
        return false;
    };
    ["Create", "Announce"].iter().any(|wanted| {
        crate::app::helpers::json_ld_helper::equals_or_includes(
            declared,
            &Value::String((*wanted).to_owned()),
        )
    })
}

fn expected_object_type(json: &Value) -> bool {
    crate::app::lib::activitypub_activity::supported_object_type(json)
        || crate::app::lib::activitypub_activity::converted_object_type(json)
}

fn uri_of(value: Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(&value) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}

async fn remove_orphan(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    uri: &str,
) -> AppResult<Option<i64>> {
    let existing =
        sqlx::query_as::<_, crate::models::status::StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses WHERE deleted_at IS NULL AND uri = $1 AND local = FALSE \
         ORDER BY id DESC LIMIT 1",
            crate::models::status::COLUMNS
        )))
        .bind(uri)
        .fetch_optional(context.pool)
        .await?;

    let Some(mut status) = existing.filter(|status| status.is_distributable()) else {
        return Ok(None);
    };

    let id = status.id;
    let revocation =
        crate::app::services::revoke_quote_service::Revocation::of_status_inbound(context, id)
            .await?;
    let mut remove_context = crate::app::services::remove_status_service::Context {
        pool: context.pool,
        redis: context.redis,
        s3_permissions: context.s3_permissions,
        cache_buster_enabled: context.cache_buster_enabled,
        now: context.now,
    };
    crate::app::services::remove_status_service::call(
        &mut remove_context,
        storage,
        &mut status,
        &crate::app::services::remove_status_service::Options::default(),
        |_| None,
        revocation,
    )
    .await?;

    Ok(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::activitypub_activity::{create, update};
    use crate::app::services::activitypub_process_activity_service::ItemOutcome;

    #[test]
    fn a_status_fetched_again_is_the_one_found() {
        let performed = |item| Outcome::Performed(Box::new(item));
        assert_eq!(
            performed(ItemOutcome::Update(update::Outcome::StatusUpdated(7))).status_id(),
            Some(7)
        );
        assert_eq!(
            performed(ItemOutcome::Create(create::Outcome::Created(8))).status_id(),
            Some(8)
        );
        assert_eq!(
            performed(ItemOutcome::Update(update::Outcome::Noop)).status_id(),
            None
        );
    }
}
