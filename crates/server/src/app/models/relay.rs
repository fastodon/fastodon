use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::config::routes::Routes;
use crate::error::{AppError, AppResult};

pub const COLUMNS: &str =
    "id, inbox_url, state, created_at, updated_at, follow_activity_id, uri, direction, requires_opt_in, account_id";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Pending,
    Accepted,
    Rejected,
}

impl State {
    pub fn value(self) -> i32 {
        match self {
            Self::Idle => 0,
            Self::Pending => 1,
            Self::Accepted => 2,
            Self::Rejected => 3,
        }
    }

    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Idle),
            1 => Some(Self::Pending),
            2 => Some(Self::Accepted),
            3 => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// `Relay.directions`: a bidirectional relay also forwards other members' posts to us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Bidirectional,
    Broadcast,
}

impl Direction {
    pub fn value(self) -> i32 {
        match self {
            Self::Bidirectional => 0,
            Self::Broadcast => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bidirectional => "bidirectional",
            Self::Broadcast => "broadcast",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bidirectional" => Some(Self::Bidirectional),
            "broadcast" => Some(Self::Broadcast),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Relay {
    pub id: i64,
    pub inbox_url: String,
    pub state: i32,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub follow_activity_id: Option<String>,
    pub uri: String,
    pub direction: i32,
    pub requires_opt_in: bool,
    pub account_id: i64,
}

/// What an admin submits to add a relay: the relay actor's handle, already resolved to its account
/// by `fetch_relay_service`, plus the participation choices.
pub struct NewRelay<'a> {
    pub account_id: i64,
    pub uri: &'a str,
    pub inbox_url: &'a str,
    pub direction: Direction,
    pub requires_opt_in: bool,
}

pub const MODEL_NAME: &str = "relay";

fn attribute_error(attribute: &str, kind: &str) -> AppError {
    crate::app::lib::validation_error_formatter::error(MODEL_NAME, attribute, kind)
}

fn inbox_url_error(kind: &str) -> AppError {
    attribute_error("inbox_url", kind)
}

/// `Relay#acct`'s normalization: surrounding whitespace and a leading `@` go.
pub use crate::models::account_alias::normalize_acct;

/// `ActivityPub::Relay::FollowSerializer` over an `ActivityPub::ActivityPresenter`, with the
/// adapter's `@context`.
fn follow_activity(activity_id: &str, actor: &str) -> Value {
    json!({
        "@context": "https://www.w3.org/ns/activitystreams",
        "id": activity_id,
        "type": "Follow",
        "actor": actor,
        "object": "https://www.w3.org/ns/activitystreams#Public"
    })
}

/// `ActivityPub::Relay::UndoFollowSerializer`: the original Follow, by `follow_activity_id`, nested
/// through the follow serializer.
fn unfollow_activity(activity_id: &str, follow_activity_id: Option<&str>, actor: &str) -> Value {
    json!({
        "@context": "https://www.w3.org/ns/activitystreams",
        "id": activity_id,
        "type": "Undo",
        "actor": actor,
        "object": {
            "id": follow_activity_id,
            "type": "Follow",
            "actor": actor,
            "object": "https://www.w3.org/ns/activitystreams#Public"
        }
    })
}

impl Relay {
    /// Whether `account_id` is the actor of an accepted relay.
    pub async fn accepted_for_account(pool: &PgPool, account_id: i64) -> AppResult<bool> {
        let state = sqlx::query_scalar::<_, i32>(
            "SELECT state FROM relays WHERE account_id = $1 AND direction = 0",
        )
        .bind(account_id)
        .fetch_optional(pool)
        .await?;
        Ok(state == Some(State::Accepted.value()))
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "relays", COLUMNS, id).await
    }

    /// `Relay#save` on create: `uri` present and unique, `inbox_url` and `account_id` present.
    pub async fn create(pool: &PgPool, relay: &NewRelay<'_>) -> AppResult<Self> {
        if crate::vendor::ruby_string::is_blank(relay.uri) {
            return Err(attribute_error("uri", "blank"));
        }
        let taken: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM relays WHERE uri=$1)")
            .bind(relay.uri)
            .fetch_one(pool)
            .await?;
        if taken {
            return Err(attribute_error("uri", "taken"));
        }
        if crate::vendor::ruby_string::is_blank(relay.inbox_url) {
            return Err(inbox_url_error("blank"));
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO relays (account_id,uri,inbox_url,direction,requires_opt_in,state,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,0,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(relay.account_id)
        .bind(relay.uri)
        .bind(relay.inbox_url)
        .bind(relay.direction.value())
        .bind(relay.requires_opt_in)
        .fetch_one(pool)
        .await?)
    }

    pub fn direction(&self) -> Option<Direction> {
        match self.direction {
            0 => Some(Direction::Bidirectional),
            1 => Some(Direction::Broadcast),
            _ => None,
        }
    }

    pub fn is_bidirectional(&self) -> bool {
        self.direction() == Some(Direction::Bidirectional)
    }

    /// `delegate :display_name, to: :account`.
    pub async fn display_name(&self, pool: &PgPool) -> AppResult<String> {
        Ok(
            sqlx::query_scalar::<_, String>("SELECT display_name FROM accounts WHERE id=$1")
                .bind(self.account_id)
                .fetch_optional(pool)
                .await?
                .unwrap_or_default(),
        )
    }

    /// `Relay.includes(:account)`, with each relay actor's display name.
    pub async fn all_with_display_names(pool: &PgPool) -> AppResult<Vec<(Self, String)>> {
        let relays = Self::all(pool).await?;
        let mut out = Vec::with_capacity(relays.len());
        for relay in relays {
            let name = relay.display_name(pool).await?;
            out.push((relay, name));
        }
        Ok(out)
    }

    /// `Relay.where(requires_opt_in: true).enabled.any?`.
    pub async fn any_opt_in_enabled(pool: &PgPool) -> AppResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM relays WHERE requires_opt_in AND state=2)",
        )
        .fetch_one(pool)
        .await?)
    }

    /// `Relay.enabled.where(requires_opt_in: true)`: the relays users may opt in to.
    pub async fn opt_in_enabled(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM relays WHERE state=2 AND requires_opt_in ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn find_by_follow_activity_id(
        pool: &PgPool,
        follow_activity_id: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM relays WHERE follow_activity_id=$1 LIMIT 1"
        )))
        .bind(follow_activity_id)
        .fetch_optional(pool)
        .await?)
    }

    /// `Relay.find_by(account:).id`: the relay whose actor is `account_id`.
    pub async fn id_for_actor(pool: &PgPool, account_id: i64) -> AppResult<Option<i64>> {
        Ok(
            sqlx::query_scalar("SELECT id FROM relays WHERE account_id = $1 ORDER BY id LIMIT 1")
                .bind(account_id)
                .fetch_optional(pool)
                .await?,
        )
    }

    pub async fn inboxes_for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT inbox_url FROM relays WHERE state = 2 AND (NOT requires_opt_in OR EXISTS (SELECT 1 FROM relay_preferences WHERE relay_id = relays.id AND account_id = $1 AND enabled)) ORDER BY id")
            .bind(account_id)
            .fetch_all(pool)
            .await?)
    }

    pub async fn all(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM relays ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn accepted(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM relays WHERE state=2 ORDER BY id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub fn state(&self) -> Option<State> {
        State::from_value(self.state)
    }

    pub fn is_enabled(&self) -> bool {
        self.state() == Some(State::Accepted)
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.uri
    }

    pub async fn update_state(&self, pool: &PgPool, state: State) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE relays SET state=$2,updated_at=(now() AT TIME ZONE 'UTC') \
             WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(state.value())
        .fetch_one(pool)
        .await?)
    }

    pub async fn enable(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        routes: &Routes,
    ) -> AppResult<Self> {
        let activity_id = crate::models::follow::generate_uri_for(
            &routes.root_url(),
            &crate::vendor::secure_random::uuid(),
        );
        let actor = routes.instance_actor_url();
        let payload = follow_activity(&activity_id, &actor).to_string();
        let updated = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE relays SET state=1,follow_activity_id=$2,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(activity_id)
        .fetch_one(pool)
        .await?;
        self.reset_delivery_tracker(pool, redis).await?;
        self.deliver(pool, redis, payload).await?;
        Ok(updated)
    }

    pub async fn disable(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        routes: &Routes,
    ) -> AppResult<Self> {
        let activity_id = crate::models::follow::generate_uri_for(
            &routes.root_url(),
            &crate::vendor::secure_random::uuid(),
        );
        let actor = routes.instance_actor_url();
        let payload =
            unfollow_activity(&activity_id, self.follow_activity_id.as_deref(), &actor).to_string();
        let updated = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE relays SET state=0,follow_activity_id=NULL,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        self.reset_delivery_tracker(pool, redis).await?;
        self.deliver(pool, redis, payload).await?;
        Ok(updated)
    }

    /// `reset_delivery_tracker`.
    async fn reset_delivery_tracker(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let host = crate::app::lib::delivery_failure_tracker::host_for(&self.inbox_url)
            .ok_or_else(|| inbox_url_error("invalid"))?;
        crate::app::lib::delivery_failure_tracker::track_success(pool, redis, &host)
            .await
            .map_err(AppError::from)
    }

    /// `ActivityPub::DeliveryWorker.perform_async(payload, representative.id, inbox_url)`.
    async fn deliver(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        payload: String,
    ) -> AppResult<()> {
        let representative = super::account::representative(pool).await?;
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::activitypub_delivery(),
            vec![
                json!(payload),
                json!(representative.id),
                json!(self.inbox_url),
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        routes: &Routes,
    ) -> AppResult<()> {
        if self.is_enabled() {
            self.disable(pool, redis, routes).await?;
        }
        sqlx::query("DELETE FROM relays WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
