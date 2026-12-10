use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::collection::{Collection, COLUMNS as COLLECTION_COLUMNS};

pub const COLUMNS: &str =
    "id, ap_type, created_at, object_id, object_type, status_id, updated_at, uri";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TaggedObject {
    pub id: i64,
    pub ap_type: String,
    pub created_at: NaiveDateTime,
    pub object_id: Option<i64>,
    pub object_type: Option<String>,
    pub status_id: i64,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTaggedObject {
    pub ap_type: String,
    pub object_id: Option<i64>,
    pub object_type: Option<String>,
    pub status_id: i64,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaggedObjectChanges {
    pub ap_type: Option<String>,
    pub object_id: Option<Option<i64>>,
    pub object_type: Option<Option<String>>,
    pub status_id: Option<i64>,
    pub uri: Option<Option<String>>,
}

async fn validate_status(pool: &PgPool, status_id: i64) -> AppResult<()> {
    let exists = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM statuses WHERE id=$1)")
        .bind(status_id)
        .fetch_one(pool)
        .await?;
    if exists {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                "status_tag",
                "status",
                "required",
            ),
        ]))
    }
}

impl TaggedObject {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tagged_objects WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM tagged_objects WHERE status_id=$1 ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn collection(&self, pool: &PgPool) -> AppResult<Option<Collection>> {
        let Some(object_id) = self
            .object_id
            .filter(|_| self.object_type.as_deref() == Some("Collection"))
        else {
            return Ok(None);
        };
        Ok(sqlx::query_as::<_, Collection>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLLECTION_COLUMNS} FROM collections WHERE id=$1"
        )))
        .bind(object_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, new: NewTaggedObject) -> AppResult<Self> {
        validate_status(pool, new.status_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tagged_objects \
             (ap_type,object_id,object_type,status_id,uri,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.ap_type)
        .bind(new.object_id)
        .bind(new.object_type)
        .bind(new.status_id)
        .bind(new.uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn update(&self, pool: &PgPool, changes: TaggedObjectChanges) -> AppResult<Self> {
        let ap_type = changes.ap_type.unwrap_or_else(|| self.ap_type.clone());
        let object_id = changes.object_id.unwrap_or(self.object_id);
        let object_type = changes
            .object_type
            .unwrap_or_else(|| self.object_type.clone());
        let status_id = changes.status_id.unwrap_or(self.status_id);
        let uri = changes.uri.unwrap_or_else(|| self.uri.clone());
        validate_status(pool, status_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE tagged_objects SET ap_type=$2,object_id=$3,object_type=$4,status_id=$5,uri=$6,\
             updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(ap_type)
        .bind(object_id)
        .bind(object_type)
        .bind(status_id)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn upsert_collection(
        pool: &PgPool,
        status_id: i64,
        collection_id: i64,
        uri: Option<&str>,
    ) -> AppResult<Self> {
        validate_status(pool, status_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO tagged_objects \
             (ap_type,object_id,object_type,status_id,uri,created_at,updated_at) \
             VALUES ('FeaturedCollection',$2,'Collection',$1,$3,\
                     (now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (status_id,object_type,object_id) \
             WHERE object_type IS NOT NULL AND object_id IS NOT NULL \
             DO UPDATE SET ap_type=EXCLUDED.ap_type,uri=COALESCE(EXCLUDED.uri,tagged_objects.uri),\
                           updated_at=(now() AT TIME ZONE 'UTC') RETURNING {COLUMNS}"
        )))
        .bind(status_id)
        .bind(collection_id)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn upsert_collections_by_uri(
        pool: &PgPool,
        status_id: i64,
        collections: &[(i64, String)],
    ) -> AppResult<Vec<Self>> {
        validate_status(pool, status_id).await?;
        let mut transaction = pool.begin().await?;
        let mut rows = Vec::with_capacity(collections.len());
        for (collection_id, uri) in collections {
            rows.push(
                sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                    "INSERT INTO tagged_objects \
                 (ap_type,object_id,object_type,status_id,uri,created_at,updated_at) \
                 VALUES ('FeaturedCollection',$2,'Collection',$1,$3,\
                         (now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
                 ON CONFLICT (status_id,uri) WHERE uri IS NOT NULL \
                 DO UPDATE SET ap_type=EXCLUDED.ap_type,object_id=EXCLUDED.object_id,\
                               object_type=EXCLUDED.object_type,\
                               updated_at=(now() AT TIME ZONE 'UTC') RETURNING {COLUMNS}"
                )))
                .bind(status_id)
                .bind(collection_id)
                .bind(uri)
                .fetch_one(&mut *transaction)
                .await?,
            );
        }
        transaction.commit().await?;
        Ok(rows)
    }

    pub async fn destroy(self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM tagged_objects WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn delete_by_ids(pool: &PgPool, ids: &[i64]) -> AppResult<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        Ok(sqlx::query("DELETE FROM tagged_objects WHERE id=ANY($1)")
            .bind(ids)
            .execute(pool)
            .await?
            .rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polymorphic_association_is_optional() {
        let row = TaggedObject {
            id: 1,
            ap_type: "FeaturedCollection".to_owned(),
            created_at: NaiveDateTime::default(),
            object_id: None,
            object_type: None,
            status_id: 2,
            updated_at: NaiveDateTime::default(),
            uri: Some("https://example.com/collections/1".to_owned()),
        };
        assert!(row.object_id.is_none());
        assert!(row.object_type.is_none());
    }
}
