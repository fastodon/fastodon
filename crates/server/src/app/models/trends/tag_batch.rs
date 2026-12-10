use chrono::Utc;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::tag::TagRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagBatch {
    pub tag_ids: Vec<i64>,
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
}

impl TagBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        authorize: impl Fn(&TagRow) -> AppResult<()>,
    ) -> AppResult<()> {
        if !matches!(self.action.as_deref(), Some("approve" | "reject")) {
            return Ok(());
        }
        let tags = sqlx::query_as::<_, TagRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM tags WHERE id=ANY($1)",
            crate::models::tag::COLUMNS
        )))
        .bind(&self.tag_ids)
        .fetch_all(pool)
        .await?;
        for tag in &tags {
            authorize(tag)?;
        }
        sqlx::query("UPDATE tags SET trendable=$2,reviewed_at=$3,updated_at=$3 WHERE id=ANY($1)")
            .bind(&self.tag_ids)
            .bind(self.action.as_deref() == Some("approve"))
            .bind(Utc::now().naive_utc())
            .execute(pool)
            .await?;
        Ok(())
    }
}
