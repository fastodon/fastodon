use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, activity_uri, approval_last_verified_at, approval_uri, \
                           collection_id, created_at, object_uri, \"position\", state, \
                           updated_at, uri";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Pending,
    Accepted,
    Rejected,
    Revoked,
}

impl State {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Pending => 0,
            Self::Accepted => 1,
            Self::Rejected => 2,
            Self::Revoked => 3,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Pending),
            1 => Some(Self::Accepted),
            2 => Some(Self::Rejected),
            3 => Some(Self::Revoked),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Revoked => "revoked",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "pending" => Some(Self::Pending),
            "accepted" => Some(Self::Accepted),
            "rejected" => Some(Self::Rejected),
            "revoked" => Some(Self::Revoked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CollectionItem {
    pub id: i64,
    pub account_id: Option<i64>,
    pub activity_uri: Option<String>,
    pub approval_last_verified_at: Option<NaiveDateTime>,
    pub approval_uri: Option<String>,
    pub collection_id: i64,
    pub created_at: NaiveDateTime,
    pub object_uri: Option<String>,
    pub position: i32,
    pub state: i32,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    CollectionMustExist,
    StateNotIncluded,
    AccountTaken,
    PositionNotAnInteger,
    PositionNotGreaterThanZero,
    ActivityUriBlank,
    ApprovalUriBlank,
    AccountBlank,
    ObjectUriBlank,
    UriBlank,
}

pub const MODEL_NAME: &str = "collection_item";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::CollectionMustExist => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "collection",
                "required",
            ),
            Self::StateNotIncluded => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "state",
                "inclusion",
            ),
            Self::AccountTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "account_id",
                "taken",
            ),
            Self::PositionNotAnInteger => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "position",
                "not_an_integer",
            ),
            Self::PositionNotGreaterThanZero => {
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "position",
                    "greater_than",
                )
                .with("count", "0")
            }
            Self::ActivityUriBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "activity_uri",
                "blank",
            ),
            Self::ApprovalUriBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "approval_uri",
                "blank",
            ),
            Self::AccountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "account", "blank",
            ),
            Self::ObjectUriBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "object_uri",
                "blank",
            ),
            Self::UriBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "uri", "blank")
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionItemAttributes {
    pub collection_id: Option<i64>,
    pub account_id: Option<i64>,
    pub activity_uri: Option<String>,
    pub approval_uri: Option<String>,
    pub object_uri: Option<String>,
    pub position: Option<i32>,
    pub state: Option<i32>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    pub collection_local: bool,
    pub account_local: Option<bool>,
    pub account_taken: bool,
}

pub fn local_item_with_remote_account(context: &Context) -> bool {
    context.collection_local && context.account_local == Some(false)
}

pub fn remote_item_with_remote_account(context: &Context) -> bool {
    !context.collection_local && context.account_local == Some(false)
}

pub fn validate(attributes: &CollectionItemAttributes, context: Option<&Context>) -> Vec<Error> {
    let mut errors = Vec::new();

    if attributes.collection_id.is_none() {
        errors.push(Error::CollectionMustExist);
    }

    if attributes
        .state
        .is_some_and(|state| State::from_i32(state).is_none())
    {
        errors.push(Error::StateNotIncluded);
    }

    let Some(context) = context else {
        return errors;
    };

    if attributes.account_id.is_some() && context.account_taken {
        errors.push(Error::AccountTaken);
    }

    match attributes.position {
        None => errors.push(Error::PositionNotAnInteger),
        Some(position) if position <= 0 => errors.push(Error::PositionNotGreaterThanZero),
        Some(_) => {}
    }

    let accepted = attributes.state == Some(State::Accepted.as_i32());

    if local_item_with_remote_account(context)
        && crate::vendor::ruby_string::is_nil_or_blank(attributes.activity_uri.as_deref())
    {
        errors.push(Error::ActivityUriBlank);
    }

    if !(context.collection_local || context.account_local == Some(true) || !accepted)
        && crate::vendor::ruby_string::is_nil_or_blank(attributes.approval_uri.as_deref())
    {
        errors.push(Error::ApprovalUriBlank);
    }

    if accepted && attributes.account_id.is_none() {
        errors.push(Error::AccountBlank);
    }

    if attributes.account_id.is_none()
        && crate::vendor::ruby_string::is_nil_or_blank(attributes.object_uri.as_deref())
    {
        errors.push(Error::ObjectUriBlank);
    }

    if remote_item_with_remote_account(context)
        && crate::vendor::ruby_string::is_nil_or_blank(attributes.uri.as_deref())
    {
        errors.push(Error::UriBlank);
    }

    errors
}

impl CollectionItem {
    pub fn state_enum(&self) -> Option<State> {
        State::from_i32(self.state)
    }

    pub fn is_accepted(&self) -> bool {
        self.state_enum() == Some(State::Accepted)
    }

    pub fn is_pending(&self) -> bool {
        self.state_enum() == Some(State::Pending)
    }

    pub fn object_type(&self) -> &'static str {
        "featured_item"
    }

    pub fn sign(&self) -> bool {
        true
    }

    pub async fn create(
        pool: &PgPool,
        collection: &crate::models::collection::Collection,
        account: &crate::models::account::AccountRow,
    ) -> AppResult<Self> {
        let mut transaction = pool.begin().await?;
        sqlx::query("SELECT id FROM collections WHERE id = $1 FOR UPDATE")
            .bind(collection.id)
            .fetch_one(&mut *transaction)
            .await?;
        let pending_or_accepted: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM collection_items \
             WHERE collection_id = $1 AND state IN (0, 1)",
        )
        .bind(collection.id)
        .fetch_one(&mut *transaction)
        .await?;
        if pending_or_accepted >= crate::models::collection::MAX_ITEMS {
            return Err(AppError::Validation(
                crate::models::collection::Error::TooManyItems(
                    crate::models::collection::MAX_ITEMS,
                )
                .message(&crate::app::lib::validation_error_formatter::current_locale()),
            ));
        }
        let account_taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM collection_items \
             WHERE collection_id = $1 AND account_id = $2)",
        )
        .bind(collection.id)
        .bind(account.id)
        .fetch_one(&mut *transaction)
        .await?;
        let position: i32 = sqlx::query_scalar::<_, Option<i32>>(
            "SELECT MAX(\"position\") FROM collection_items WHERE collection_id = $1",
        )
        .bind(collection.id)
        .fetch_one(&mut *transaction)
        .await?
        .unwrap_or(0)
            + 1;
        let state = if account.is_local() {
            State::Accepted
        } else {
            State::Pending
        };
        let activity_uri = if account.is_local() {
            None
        } else {
            let owner_uri: String = sqlx::query_scalar("SELECT uri FROM accounts WHERE id = $1")
                .bind(collection.account_id)
                .fetch_one(&mut *transaction)
                .await?;
            Some(build_activity_uri(&owner_uri))
        };
        let attributes = CollectionItemAttributes {
            collection_id: Some(collection.id),
            account_id: Some(account.id),
            activity_uri: activity_uri.clone(),
            approval_uri: None,
            object_uri: None,
            position: Some(position),
            state: Some(state.as_i32()),
            uri: None,
        };
        let context = Context {
            collection_local: collection.local,
            account_local: Some(account.is_local()),
            account_taken,
        };
        if let Some(error) = validate(&attributes, Some(&context)).first() {
            return Err(AppError::Validation(error.message().to_owned()));
        }
        let item = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO collection_items \
             (account_id, activity_uri, collection_id, \"position\", state, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, (now() AT TIME ZONE 'UTC'), \
                     (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
        )))
        .bind(account.id)
        .bind(activity_uri)
        .bind(collection.id)
        .bind(position)
        .bind(state.as_i32())
        .fetch_one(&mut *transaction)
        .await?;
        sqlx::query("UPDATE collections SET item_count = item_count + 1 WHERE id = $1")
            .bind(collection.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(item)
    }

    pub async fn accept(&mut self, pool: &PgPool, approval_uri: &str) -> AppResult<()> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE collection_items SET state = $2, approval_uri = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(State::Accepted.as_i32())
        .bind(approval_uri)
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn reject(&mut self, pool: &PgPool) -> AppResult<()> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE collection_items SET state = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(State::Rejected.as_i32())
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn revoke(&mut self, pool: &PgPool) -> AppResult<()> {
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE collection_items SET state = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(State::Revoked.as_i32())
        .fetch_one(pool)
        .await?;
        *self = row;
        Ok(())
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        let mut transaction = pool.begin().await?;
        let deleted = sqlx::query("DELETE FROM collection_items WHERE id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        if deleted.rows_affected() > 0 {
            sqlx::query(
                "UPDATE collections SET item_count = GREATEST(item_count - 1, 0) WHERE id = $1",
            )
            .bind(self.collection_id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collection_items WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_collection_and_uri(
        pool: &PgPool,
        collection_id: i64,
        uri: &str,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collection_items WHERE collection_id = $1 AND uri = $2 LIMIT 1"
        )))
        .bind(collection_id)
        .bind(uri)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn ordered(pool: &PgPool, collection_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collection_items \
             WHERE collection_id = $1 ORDER BY \"position\" ASC"
        )))
        .bind(collection_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn accepted_for_collection(
        pool: &PgPool,
        collection_id: i64,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM collection_items \
             WHERE collection_id = $1 AND state = $2 ORDER BY id ASC"
        )))
        .bind(collection_id)
        .bind(State::Accepted.as_i32())
        .fetch_all(pool)
        .await?)
    }

    pub async fn for_viewer(
        pool: &PgPool,
        collection_id: i64,
        owner_account_id: i64,
        viewer_account_id: Option<i64>,
    ) -> AppResult<Vec<Self>> {
        let qualified = COLUMNS
            .split(", ")
            .map(|column| format!("collection_items.{column}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut sql = format!(
            "SELECT {qualified} FROM collection_items WHERE collection_items.collection_id = $1"
        );
        if viewer_account_id == Some(owner_account_id) {
            sql.push_str(" AND collection_items.state IN (0, 1)");
        } else {
            sql.push_str(" AND collection_items.state = 1");
        }
        if viewer_account_id.is_some() {
            sql.push_str(
                " AND collection_items.account_id IS NOT NULL \
                 AND collection_items.account_id NOT IN \
                 (SELECT blocks.target_account_id FROM blocks WHERE blocks.account_id = $2)",
            );
        }
        sql.push_str(" ORDER BY collection_items.id ASC");

        let mut query = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(&*sql)).bind(collection_id);
        if let Some(account_id) = viewer_account_id {
            query = query.bind(account_id);
        }
        Ok(query.fetch_all(pool).await?)
    }

    pub async fn accepted_partial(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM collection_items \
             INNER JOIN accounts ON accounts.id = collection_items.account_id \
             WHERE accounts.domain IS NULL AND collection_items.state = 1 \
               AND collection_items.uri IS NULL AND collection_items.account_id = $1",
            COLUMNS
                .split(", ")
                .map(|column| format!("collection_items.{column}"))
                .collect::<Vec<_>>()
                .join(", ")
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }
}

pub async fn next_position(pool: &PgPool, collection_id: i64) -> AppResult<i32> {
    let maximum: Option<i32> = sqlx::query_scalar(
        "SELECT MAX(\"position\") FROM collection_items WHERE collection_id = $1",
    )
    .bind(collection_id)
    .fetch_one(pool)
    .await?;
    Ok(maximum.unwrap_or(0) + 1)
}

pub fn build_activity_uri(collection_account_uri: &str) -> String {
    format!(
        "{collection_account_uri}/feature_requests/{}",
        crate::vendor::secure_random::uuid()
    )
}
