use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::concerns::attachmentable::Storage;
use crate::models::custom_emoji::{CustomEmojiRow, UploadError};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomEmojiBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub visible_in_picker: Option<bool>,
    pub custom_emoji_ids: Vec<i64>,
}

impl CustomEmojiBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        storage: &Storage<'_>,
        authorize: impl Fn(&CustomEmojiRow, &str) -> AppResult<()>,
    ) -> Result<(), UploadError> {
        let records = self.records(pool).await?;
        match self.action.as_deref() {
            Some("update") => {
                Self::authorize_all(&records, "update", &authorize)?;
                let category_id = self.resolve_category(pool).await?;
                for record in records {
                    let updated = sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
                        "UPDATE custom_emojis SET category_id=$2,updated_at=now() WHERE id=$1 RETURNING {}",
                        crate::models::custom_emoji::COLUMNS
                    )))
                    .bind(record.id)
                    .bind(category_id)
                    .fetch_one(pool)
                    .await
                    .map_err(AppError::from)?;
                    updated.remove_entity_cache(redis).await?;
                    self.log(pool, "update", &updated).await?;
                }
            }
            Some("list") => {
                Self::authorize_all(&records, "update", &authorize)?;
                self.update_boolean(pool, redis, records, "visible_in_picker", true, "update")
                    .await?;
            }
            Some("unlist") => {
                Self::authorize_all(&records, "update", &authorize)?;
                self.update_boolean(pool, redis, records, "visible_in_picker", false, "update")
                    .await?;
            }
            Some("enable") => {
                Self::authorize_all(&records, "enable", &authorize)?;
                self.update_boolean(pool, redis, records, "disabled", false, "enable")
                    .await?;
            }
            Some("disable") => {
                Self::authorize_all(&records, "disable", &authorize)?;
                self.update_boolean(pool, redis, records, "disabled", true, "disable")
                    .await?;
            }
            Some("copy") => {
                Self::authorize_all(&records, "copy", &authorize)?;
                for record in records {
                    let copied = record.copy(pool, redis, storage).await?;
                    self.log(pool, "create", &copied).await?;
                }
            }
            Some("delete") => {
                Self::authorize_all(&records, "destroy", &authorize)?;
                for record in records {
                    record.destroy(pool, redis, storage).await?;
                    self.log(pool, "destroy", &record).await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn records(&self, pool: &PgPool) -> AppResult<Vec<CustomEmojiRow>> {
        if self.custom_emoji_ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(
            sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM custom_emojis WHERE id=ANY($1) ORDER BY id",
                crate::models::custom_emoji::COLUMNS
            )))
            .bind(&self.custom_emoji_ids)
            .fetch_all(pool)
            .await?,
        )
    }

    fn authorize_all(
        records: &[CustomEmojiRow],
        permission: &str,
        authorize: &impl Fn(&CustomEmojiRow, &str) -> AppResult<()>,
    ) -> AppResult<()> {
        for record in records {
            authorize(record, permission)?;
        }
        Ok(())
    }

    async fn resolve_category(&self, pool: &PgPool) -> AppResult<Option<i64>> {
        if let Some(id) = self.category_id {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM custom_emoji_categories WHERE id=$1)",
            )
            .bind(id)
            .fetch_one(pool)
            .await?;
            return if exists {
                Ok(Some(id))
            } else {
                Err(AppError::NotFound)
            };
        }
        let Some(name) = self.category_name.as_deref().filter(|name| !is_blank(name)) else {
            return Ok(None);
        };
        if let Some(id) = sqlx::query_scalar("SELECT id FROM custom_emoji_categories WHERE name=$1")
            .bind(name)
            .fetch_optional(pool)
            .await?
        {
            return Ok(Some(id));
        }
        Ok(Some(
            crate::models::custom_emoji_category::CustomEmojiCategory::create(pool, name)
                .await?
                .id,
        ))
    }

    async fn update_boolean(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        records: Vec<CustomEmojiRow>,
        column: &str,
        value: bool,
        action: &str,
    ) -> Result<(), UploadError> {
        for record in records {
            let updated = sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
                "UPDATE custom_emojis SET {column}=$2,updated_at=now() WHERE id=$1 RETURNING {}",
                crate::models::custom_emoji::COLUMNS
            )))
            .bind(record.id)
            .bind(value)
            .fetch_one(pool)
            .await
            .map_err(AppError::from)?;
            updated.remove_entity_cache(redis).await?;
            self.log(pool, action, &updated).await?;
        }
        Ok(())
    }

    async fn log(&self, pool: &PgPool, action: &str, record: &CustomEmojiRow) -> AppResult<()> {
        ActionLog::create(
            pool,
            NewActionLog {
                account_id: self.current_account_id.ok_or(AppError::NotFound)?,
                action: action.to_owned(),
                target: LogTarget {
                    target_type: Some("CustomEmoji".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.shortcode.clone()),
                    ..LogTarget::default()
                },
            },
        )
        .await?;
        Ok(())
    }
}
