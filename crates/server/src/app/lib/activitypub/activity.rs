use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::activitypub::tag_manager::{self as ap_tag_manager, ResourceKind};
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::account::AccountRow;

pub mod accept;
pub mod add;
pub mod announce;
pub mod block;
pub mod create;
pub mod delete;
pub mod feature_request;
pub mod flag;
pub mod follow;
pub mod like;
pub mod r#move;
pub mod quote_request;
pub mod reject;
pub mod remove;
pub mod undo;
pub mod update;

pub const MAX_JSON_SIZE: usize = 1_048_576;

pub const SUPPORTED_TYPES: [&str; 2] = ["Note", "Question"];

pub const CONVERTED_TYPES: [&str; 6] = ["Image", "Audio", "Video", "Article", "Page", "Event"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityType {
    Create,
    Announce,
    Delete,
    Follow,
    Like,
    Block,
    Update,
    Undo,
    Accept,
    Reject,
    Flag,
    Add,
    Remove,
    Move,
    QuoteRequest,
    FeatureRequest,
}

impl ActivityType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Create => "Create",
            Self::Announce => "Announce",
            Self::Delete => "Delete",
            Self::Follow => "Follow",
            Self::Like => "Like",
            Self::Block => "Block",
            Self::Update => "Update",
            Self::Undo => "Undo",
            Self::Accept => "Accept",
            Self::Reject => "Reject",
            Self::Flag => "Flag",
            Self::Add => "Add",
            Self::Remove => "Remove",
            Self::Move => "Move",
            Self::QuoteRequest => "QuoteRequest",
            Self::FeatureRequest => "FeatureRequest",
        }
    }
}

pub fn klass_for(json: &Value) -> Option<ActivityType> {
    let Some(Value::String(activity_type)) = json.get("type") else {
        return None;
    };

    Some(match activity_type.as_str() {
        "Create" => ActivityType::Create,
        "Announce" => ActivityType::Announce,
        "Delete" => ActivityType::Delete,
        "Follow" => ActivityType::Follow,
        "Like" => ActivityType::Like,
        "Block" => ActivityType::Block,
        "Update" => ActivityType::Update,
        "Undo" => ActivityType::Undo,
        "Accept" => ActivityType::Accept,
        "Reject" => ActivityType::Reject,
        "Flag" => ActivityType::Flag,
        "Add" => ActivityType::Add,
        "Remove" => ActivityType::Remove,
        "Move" => ActivityType::Move,
        "QuoteRequest" => ActivityType::QuoteRequest,
        "FeatureRequest" => ActivityType::FeatureRequest,
        _ => return None,
    })
}

pub fn supported_object_type(object: &Value) -> bool {
    object_type_matches(object, &SUPPORTED_TYPES)
}

pub fn converted_object_type(object: &Value) -> bool {
    object_type_matches(object, &CONVERTED_TYPES)
}

fn object_type_matches(object: &Value, types: &[&str]) -> bool {
    let Some(declared) = object.get("type") else {
        return false;
    };

    types.iter().any(|wanted| {
        crate::app::helpers::json_ld_helper::equals_or_includes(
            declared,
            &Value::String((*wanted).to_owned()),
        )
    })
}

pub fn unsupported_object_type(object: &Value) -> bool {
    if object.is_null() {
        return true;
    }

    if object.is_string() {
        return true;
    }

    !(supported_object_type(object) || converted_object_type(object))
}

pub fn uri_from_bearcap(value: Option<&str>) -> Option<String> {
    let value = value?;

    if !value.starts_with("bear:") {
        return Some(value.to_owned());
    }

    let without_fragment = value.split('#').next().unwrap_or_default();

    let query = without_fragment.split_once('?').map(|(_, rest)| rest)?;

    let mut found = None;

    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, raw) = match pair.split_once('=') {
            Some((key, raw)) => (key, Some(raw)),
            None => (pair, None),
        };

        if crate::vendor::rack::unescape_path(key) == "u" {
            found = Some(raw.map(crate::vendor::rack::unescape_path));
        }
    }

    found.flatten()
}

pub fn object_uri(object: &Value) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id_string(Some(object)) {
        Some(text) => uri_from_bearcap(Some(&text)),
        None => None,
    }
}

pub fn should_fetch(delivery: bool) -> bool {
    !delivery
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayedActor {
    pub id: i64,
    pub uri: String,
    pub inbox_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityOptions {
    pub delivered_to_account_id: Option<i64>,

    pub delivery: bool,

    pub relayed_through_actor: Option<RelayedActor>,

    pub request_id: Option<String>,

    pub override_timestamps: bool,

    pub depth: i32,

    /// The JSON to forward as-is, when its embedded signature or proof was verified.
    pub forwardable_json: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct Activity {
    json: Value,

    /// The dereferenced object, once `dereference_object` fetched it; else `json["object"]`.
    fetched_object: Option<Value>,
    account: AccountRow,
    options: ActivityOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusSource {
    Known(i64),

    SelfBoost(Value),

    FetchActivityPub {
        uri: String,
        on_behalf_of: Option<i64>,
    },

    FetchByUrl(String),

    None,
}

impl Activity {
    pub fn new(json: Value, account: AccountRow, options: ActivityOptions) -> Self {
        Self {
            json,
            fetched_object: None,
            account,
            options,
        }
    }

    pub fn json(&self) -> &Value {
        &self.json
    }

    pub fn object(&self) -> &Value {
        self.fetched_object
            .as_ref()
            .or_else(|| self.json.get("object"))
            .unwrap_or(&Value::Null)
    }

    /// `@account`, the actor the activity came from.
    pub fn account(&self) -> &AccountRow {
        &self.account
    }

    pub fn options(&self) -> &ActivityOptions {
        &self.options
    }

    pub fn factory(
        json: Value,
        account: AccountRow,
        options: ActivityOptions,
    ) -> Option<(ActivityType, Self)> {
        let kind = klass_for(&json)?;
        Some((kind, Self::new(json, account, options)))
    }

    pub fn object_uri(&self) -> Option<String> {
        object_uri(self.object())
    }

    pub fn unsupported_object_type(&self) -> bool {
        unsupported_object_type(self.object())
    }

    pub fn supported_object_type(&self) -> bool {
        supported_object_type(self.object())
    }

    pub fn converted_object_type(&self) -> bool {
        converted_object_type(self.object())
    }

    pub fn should_fetch(&self) -> bool {
        should_fetch(self.options.delivery)
    }

    pub async fn status_from_uri(
        &self,
        pool: &PgPool,
        uri: Option<&str>,
        tag_manager: &TagManager,
        ostatus: &OStatusTagManager,
    ) -> AppResult<Option<i64>> {
        Ok(
            ap_tag_manager::uri_to_resource(pool, uri, ResourceKind::Status, tag_manager, ostatus)
                .await?
                .map(|resolved| resolved.id),
        )
    }

    pub async fn account_from_uri(
        &self,
        pool: &PgPool,
        uri: Option<&str>,
        tag_manager: &TagManager,
        ostatus: &OStatusTagManager,
    ) -> AppResult<Option<i64>> {
        Ok(
            ap_tag_manager::uri_to_resource(pool, uri, ResourceKind::Account, tag_manager, ostatus)
                .await?
                .map(|resolved| resolved.id),
        )
    }

    pub async fn collection_from_uri(
        &self,
        pool: &PgPool,
        uri: Option<&str>,
        tag_manager: &TagManager,
        ostatus: &OStatusTagManager,
    ) -> AppResult<Option<i64>> {
        Ok(ap_tag_manager::uri_to_resource(
            pool,
            uri,
            ResourceKind::Collection,
            tag_manager,
            ostatus,
        )
        .await?
        .map(|resolved| resolved.id))
    }

    pub fn delete_upon_arrival_key(&self, uri: &str) -> String {
        format!("delete_upon_arrival:{}:{}", self.account.id, uri)
    }

    pub async fn delete_arrived_first(
        &self,
        redis: &mut ConnectionManager,
        uri: &str,
    ) -> AppResult<bool> {
        Ok(redis.exists(self.delete_upon_arrival_key(uri)).await?)
    }

    pub async fn delete_later(&self, redis: &mut ConnectionManager, uri: &str) -> AppResult<()> {
        Ok(redis
            .set_ex(
                self.delete_upon_arrival_key(uri),
                "true",
                DELETE_UPON_ARRIVAL_TTL,
            )
            .await?)
    }

    pub async fn signed_fetch_actor(
        &self,
        pool: &PgPool,
        tag_manager: &TagManager,
    ) -> AppResult<Option<i64>> {
        if let Some(id) = self.options.delivered_to_account_id {
            let found = crate::models::account::find_id(pool, id).await?;
            return found.map(Some).ok_or(crate::error::AppError::NotFound);
        }

        if let Some(id) = self
            .first_mentioned_local_account(pool, tag_manager)
            .await?
        {
            return Ok(Some(id));
        }

        self.first_local_follower(pool).await
    }

    pub async fn first_mentioned_local_account(
        &self,
        pool: &PgPool,
        tag_manager: &TagManager,
    ) -> AppResult<Option<i64>> {
        let mut audience: Vec<String> = Vec::new();
        for entry in crate::app::helpers::json_ld_helper::as_array(
            self.json.get("to").unwrap_or(&Value::Null),
        )
        .into_iter()
        .chain(crate::app::helpers::json_ld_helper::as_array(
            self.json.get("cc").unwrap_or(&Value::Null),
        )) {
            let Some(uri) = crate::app::helpers::json_ld_helper::value_or_id_string(Some(&entry))
            else {
                continue;
            };
            if !audience.contains(&uri) {
                audience.push(uri);
            }
        }

        let borrowed: Vec<&str> = audience.iter().map(String::as_str).collect();
        Ok(
            ap_tag_manager::uris_to_local_accounts(pool, &borrowed, tag_manager)
                .await?
                .first()
                .copied(),
        )
    }

    pub async fn first_local_follower(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT accounts.id FROM accounts \
             INNER JOIN follows ON accounts.id = follows.account_id \
             WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
             ORDER BY follows.id DESC LIMIT 1",
        )
        .bind(self.account.id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn follow_request_from_object(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let Some(uri) = self.object_uri() else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT id FROM follow_requests WHERE target_account_id = $1 AND uri = $2 LIMIT 1",
        )
        .bind(self.account.id)
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn quote_request_from_object(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let Some(uri) = self.object_uri() else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT id FROM quotes WHERE quoted_account_id = $1 AND activity_uri = $2 LIMIT 1",
        )
        .bind(self.account.id)
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn follow_from_object(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let Some(uri) = self.object_uri() else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT id FROM follows WHERE target_account_id = $1 AND uri = $2 LIMIT 1",
        )
        .bind(self.account.id)
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn feature_request_from_object(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        let activity_uri =
            crate::app::helpers::json_ld_helper::value_or_id_string(Some(self.object()));

        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT collection_items.id FROM collection_items \
             INNER JOIN collections ON collections.id = collection_items.collection_id \
             WHERE collections.local = TRUE \
               AND collection_items.activity_uri IS NOT DISTINCT FROM $1 \
               AND collection_items.account_id = $2 \
             LIMIT 1",
        )
        .bind(activity_uri)
        .bind(self.account.id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn followed_by_local_accounts(&self, pool: &PgPool) -> AppResult<bool> {
        if self.has_followers(pool, self.account.id).await? {
            return Ok(true);
        }

        match &self.options.relayed_through_actor {
            Some(actor) => self.has_followers(pool, actor.id).await,
            None => Ok(false),
        }
    }

    async fn has_followers(&self, pool: &PgPool, account_id: i64) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM follows WHERE target_account_id = $1)",
        )
        .bind(account_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn requested_through_relay(&self, pool: &PgPool) -> AppResult<bool> {
        let Some(actor) = &self.options.relayed_through_actor else {
            return Ok(false);
        };

        crate::models::relay::Relay::accepted_for_account(pool, actor.id).await
    }

    pub async fn dereference_object(
        &mut self,
        context: &mut crate::app::services::activitypub_context::Context<'_>,
    ) -> AppResult<()> {
        let Value::String(uri) = self.object() else {
            return Ok(());
        };
        let uri = uri.clone();

        let signature_actor = self
            .signed_fetch_actor(context.pool, context.tag_manager)
            .await?;
        let signing = context.signer_for(signature_actor).await?;
        let signer = signing.as_ref();

        let dereferencer =
            super::dereferencer::Dereferencer::new(&uri, Some(self.account.uri.as_str()));

        let fetched = match dereferencer
            .object(context.date, context.environment, signer)
            .await
        {
            Ok(fetched) => fetched,
            Err(crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(_)) => {
                return Err(crate::error::AppError::RemoteDataUnfetchable);
            }
            Err(crate::app::helpers::json_ld_helper::FetchError::Request(error)) => {
                return Err(error.into())
            }
        };

        if let Some(object) = fetched {
            self.fetched_object = Some(object);
        }
        Ok(())
    }

    /// `status_from_object`, then the dereference it implies: a self-boost's embedded object is
    /// processed as an activity, and an unknown URI is fetched.
    pub async fn resolve_status_from_object<
        V: crate::app::services::activitypub_process_activity_service::ActorVerifier + Sync,
    >(
        &self,
        verifier: &V,
        context: &mut crate::app::services::activitypub_context::Context<'_>,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
    ) -> AppResult<Option<i64>> {
        let activity = self;
        let source = activity
            .status_from_object(context.pool, context.tag_manager, context.ostatus)
            .await?;

        match source {
            StatusSource::Known(id) => Ok(Some(id)),
            StatusSource::SelfBoost(json) => {
                let account = activity.account();
                Box::pin(
                    crate::app::services::activitypub_process_activity_service::perform_activity(
                        verifier,
                        context,
                        storage,
                        json,
                        account,
                        activity.options().clone(),
                    ),
                )
                .await?;
                let uri = activity.object_uri();
                Ok(activity
                    .status_from_uri(
                        context.pool,
                        uri.as_deref(),
                        context.tag_manager,
                        context.ostatus,
                    )
                    .await?)
            }
            StatusSource::FetchActivityPub { uri, on_behalf_of } => {
                Box::pin(
                    crate::app::services::activitypub_fetch_remote_status_service::call(
                        verifier,
                        context,
                        storage,
                        &uri,
                        &crate::app::services::activitypub_fetch_remote_status_service::Options {
                            on_behalf_of,
                            request_id: activity.options().request_id.clone(),
                            depth: Some(activity.options().depth),
                            ..Default::default()
                        },
                    ),
                )
                .await?;
                activity
                    .status_from_uri(
                        context.pool,
                        Some(&uri),
                        context.tag_manager,
                        context.ostatus,
                    )
                    .await
            }
            StatusSource::FetchByUrl(_) | StatusSource::None => Ok(None),
        }
    }

    pub async fn status_from_object(
        &self,
        pool: &PgPool,
        tag_manager: &TagManager,
        ostatus: &OStatusTagManager,
    ) -> AppResult<StatusSource> {
        let object_uri = self.object_uri();

        if let Some(id) = self
            .status_from_uri(pool, object_uri.as_deref(), tag_manager, ostatus)
            .await?
        {
            return Ok(StatusSource::Known(id));
        }

        if !self.unsupported_object_type() {
            let attributed_to = crate::app::helpers::json_ld_helper::first_of_value(
                self.object().get("attributedTo").unwrap_or(&Value::Null),
            );
            let actor_id =
                crate::app::helpers::json_ld_helper::value_or_id_string(Some(&attributed_to));

            if actor_id.as_deref() == Some(self.account.uri.as_str()) {
                return Ok(StatusSource::SelfBoost(serde_json::json!({
                    "type": "Create",
                    "actor": actor_id,
                    "object": self.object(),
                })));
            }
        }

        self.fetch_remote_original_status(pool, tag_manager).await
    }

    pub async fn fetch_remote_original_status(
        &self,
        pool: &PgPool,
        tag_manager: &TagManager,
    ) -> AppResult<StatusSource> {
        let object_uri = self.object_uri();

        if object_uri
            .as_deref()
            .is_some_and(|uri| uri.starts_with("http"))
        {
            let uri = object_uri.unwrap_or_default();
            if ap_tag_manager::local_uri(Some(&uri), tag_manager) {
                return Ok(StatusSource::None);
            }
            return Ok(StatusSource::FetchActivityPub {
                on_behalf_of: self.first_local_follower(pool).await?,
                uri,
            });
        }

        match self.object().get("url") {
            Some(Value::String(url)) if !url.trim().is_empty() => {
                Ok(StatusSource::FetchByUrl(url.clone()))
            }
            _ => Ok(StatusSource::None),
        }
    }

    pub fn rejection_message(&self) -> String {
        let activity_type = self
            .json
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let id = self
            .json
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let via = match &self.options.relayed_through_actor {
            Some(actor) => format!("via {}", actor.uri),
            None => String::new(),
        };

        format!(
            "Rejected {activity_type} activity {id} from {}{via}",
            self.account.uri
        )
    }

    pub fn reject_payload(&self) -> Option<std::convert::Infallible> {
        tracing::info!("{}", self.rejection_message());
        None
    }
}

pub const DELETE_UPON_ARRIVAL_TTL: u64 = 6 * 60 * 60;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_declared_type_dispatches() {
        for name in [
            "Create",
            "Announce",
            "Delete",
            "Follow",
            "Like",
            "Block",
            "Update",
            "Undo",
            "Accept",
            "Reject",
            "Flag",
            "Add",
            "Remove",
            "Move",
            "QuoteRequest",
            "FeatureRequest",
        ] {
            let dispatched = klass_for(&json!({ "type": name }))
                .unwrap_or_else(|| panic!("{name} did not dispatch"));

            assert_eq!(dispatched.name(), name);
        }
    }

    #[test]
    fn unknown_and_non_string_types_dispatch_to_nothing() {
        for value in [
            json!({ "type": "create" }),
            json!({ "type": "Unknown" }),
            json!({ "type": "" }),
            json!({ "type": null }),
            json!({ "type": ["Create"] }),
            json!({}),
        ] {
            assert_eq!(klass_for(&value), None, "{value}");
        }
    }

    #[test]
    fn object_types_split_into_supported_and_converted() {
        assert!(supported_object_type(&json!({ "type": "Note" })));
        assert!(supported_object_type(&json!({ "type": ["Note", "Other"] })));
        assert!(!supported_object_type(&json!({ "type": "Image" })));

        assert!(converted_object_type(&json!({ "type": "Image" })));
        assert!(!converted_object_type(&json!({ "type": "Note" })));

        for object in [json!({ "type": "Note" }), json!({ "type": "Video" })] {
            assert!(!unsupported_object_type(&object), "{object}");
        }
    }

    #[test]
    fn a_nil_object_is_unsupported_rather_than_a_crash() {
        assert!(unsupported_object_type(&Value::Null));
        assert!(!supported_object_type(&Value::Null));
        assert!(!converted_object_type(&Value::Null));
    }

    #[test]
    fn a_string_object_is_unsupported() {
        assert!(unsupported_object_type(&json!("a string")));
        assert!(unsupported_object_type(&json!("contains type here")));
    }

    #[test]
    fn bearcap_extracts_the_u_parameter() {
        assert_eq!(
            uri_from_bearcap(Some("bear:?t=token&u=https://example.com/a")),
            Some("https://example.com/a".into())
        );
        assert_eq!(
            uri_from_bearcap(Some("bear:?u=https%3A%2F%2Fexample.com%2Fa")),
            Some("https://example.com/a".into())
        );

        assert_eq!(uri_from_bearcap(Some("bear:?u=a&u=b")), Some("b".into()));

        assert_eq!(uri_from_bearcap(Some("bear:?t=token")), None);
    }

    #[test]
    fn a_bearcap_never_decodes_plus_as_a_space() {
        assert_eq!(uri_from_bearcap(Some("bear:?u=a+b")), Some("a+b".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?u=a%20b")), Some("a b".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?u+=x&u=y")), Some("y".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?%75=x")), Some("x".into()));
    }

    #[test]
    fn a_bearcap_pair_without_an_equals_has_a_nil_value() {
        assert_eq!(uri_from_bearcap(Some("bear:?u")), None);
        assert_eq!(uri_from_bearcap(Some("bear:?u=a&u")), None);
        assert_eq!(uri_from_bearcap(Some("bear:?u=")), Some(String::new()));
    }

    #[test]
    fn a_truncated_escape_before_a_multibyte_char_does_not_panic() {
        assert_eq!(uri_from_bearcap(Some("bear:?u=%aé")), Some("%aé".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?u=%é")), Some("%é".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?u=%4")), Some("%4".into()));
        assert_eq!(uri_from_bearcap(Some("bear:?u=%")), Some("%".into()));
    }

    #[test]
    fn a_bearcap_without_a_query_is_none_rather_than_a_crash() {
        assert_eq!(uri_from_bearcap(Some("bear:")), None);
        assert_eq!(uri_from_bearcap(Some("bear:#frag")), None);

        assert_eq!(uri_from_bearcap(Some("bear:#f?u=x")), None);

        assert_eq!(uri_from_bearcap(Some("bear:?")), None);
    }

    #[test]
    fn a_fragment_after_the_query_leaves_the_query_intact() {
        assert_eq!(
            uri_from_bearcap(Some("bear:?u=https://example.com/a#frag")),
            Some("https://example.com/a".into())
        );
    }

    #[test]
    fn non_bearcap_values_pass_through() {
        assert_eq!(
            uri_from_bearcap(Some("https://example.com/a")),
            Some("https://example.com/a".into())
        );
        assert_eq!(
            uri_from_bearcap(Some("BEAR:?u=https://example.com/a")),
            Some("BEAR:?u=https://example.com/a".into())
        );
        assert_eq!(uri_from_bearcap(None), None);
    }

    #[test]
    fn object_uri_resolves_through_value_or_id() {
        assert_eq!(
            object_uri(&json!({ "id": "https://example.com/s/1" })),
            Some("https://example.com/s/1".into())
        );
        assert_eq!(
            object_uri(&json!("https://example.com/s/1")),
            Some("https://example.com/s/1".into())
        );
        assert_eq!(object_uri(&json!({})), None);
        assert_eq!(object_uri(&Value::Null), None);
    }
}
