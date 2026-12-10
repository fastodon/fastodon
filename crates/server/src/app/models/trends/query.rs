use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::error::AppResult;
use crate::models::preview_card::PreviewCard;
use crate::models::status::StatusRow;
use crate::models::tag::TagRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub allowed: bool,
    pub account_id: Option<i64>,
    pub locale: Vec<String>,
    pub offset: Option<i64>,
    pub limit: Option<i64>,
}

impl Query {
    pub fn allowed(mut self) -> Self {
        self.allowed = true;
        self
    }

    pub fn filtered_for(mut self, account_id: i64) -> Self {
        self.account_id = Some(account_id);
        self
    }

    pub fn in_locale(mut self, values: impl IntoIterator<Item = String>) -> Self {
        self.locale = values.into_iter().collect();
        self
    }

    pub fn offset(mut self, value: i64) -> Self {
        self.offset = Some(value);
        self
    }

    pub fn limit(mut self, value: i64) -> Self {
        self.limit = Some(value);
        self
    }

    async fn preferred_languages(&self, pool: &PgPool) -> AppResult<Vec<String>> {
        if let Some(account_id) = self.account_id {
            let chosen: Option<Vec<String>> = sqlx::query_scalar(
                "SELECT chosen_languages FROM users WHERE account_id=$1 LIMIT 1",
            )
            .bind(account_id)
            .fetch_optional(pool)
            .await?
            .flatten();
            if chosen.as_ref().is_some_and(|values| !values.is_empty()) {
                return Ok(chosen.unwrap_or_default());
            }
        }
        Ok(self.locale.clone())
    }

    fn append_order_and_window(
        &self,
        query: &mut QueryBuilder<Postgres>,
        language_column: &str,
        score_column: &str,
        preferred: &[String],
    ) {
        if preferred.is_empty() {
            query.push(" ORDER BY ").push(score_column).push(" DESC");
        } else {
            query
                .push(" ORDER BY CASE WHEN ")
                .push(language_column)
                .push("=ANY(")
                .push_bind(preferred.to_vec())
                .push(") THEN 1 ELSE 0 END DESC,")
                .push(score_column)
                .push(" DESC");
        }
        if let Some(offset) = self.offset {
            query.push(" OFFSET ").push_bind(offset);
        }
        if let Some(limit) = self.limit {
            query.push(" LIMIT ").push_bind(limit);
        }
    }

    pub async fn links(&self, pool: &PgPool) -> AppResult<Vec<PreviewCard>> {
        let preferred = self.preferred_languages(pool).await?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {} FROM preview_cards JOIN preview_card_trends \
             ON preview_card_trends.preview_card_id=preview_cards.id WHERE TRUE",
            crate::models::preview_card::QUALIFIED_CARD_COLUMNS
        ));
        if self.allowed {
            query.push(" AND preview_card_trends.allowed=TRUE");
        }
        self.append_order_and_window(
            &mut query,
            "preview_card_trends.language",
            "preview_card_trends.score",
            &preferred,
        );
        Ok(query.build_query_as().fetch_all(pool).await?)
    }

    pub async fn tags(&self, pool: &PgPool) -> AppResult<Vec<TagRow>> {
        let preferred = self.preferred_languages(pool).await?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {} FROM tags JOIN tag_trends ON tag_trends.tag_id=tags.id WHERE TRUE",
            crate::models::tag::QUALIFIED_COLUMNS
        ));
        if self.allowed {
            query.push(" AND tag_trends.allowed=TRUE");
        }
        self.append_order_and_window(
            &mut query,
            "tag_trends.language",
            "tag_trends.score",
            &preferred,
        );
        Ok(query.build_query_as().fetch_all(pool).await?)
    }

    pub async fn statuses(&self, pool: &PgPool) -> AppResult<Vec<StatusRow>> {
        let preferred = self.preferred_languages(pool).await?;
        let mut query = QueryBuilder::<Postgres>::new(format!(
            "SELECT {} FROM statuses JOIN status_trends ON status_trends.status_id=statuses.id \
             JOIN accounts ON accounts.id=statuses.account_id WHERE statuses.deleted_at IS NULL",
            crate::models::status::QUALIFIED_COLUMNS
        ));
        if self.allowed {
            query.push(" AND status_trends.allowed=TRUE");
        }
        if let Some(account_id) = self.account_id {
            let excluded_ids: Vec<i64> = sqlx::query_scalar(
                "SELECT target_account_id FROM blocks WHERE account_id=$1 \
                 UNION SELECT account_id FROM blocks WHERE target_account_id=$1 \
                 UNION SELECT target_account_id FROM mutes WHERE account_id=$1",
            )
            .bind(account_id)
            .fetch_all(pool)
            .await?;
            let excluded_domains: Vec<String> =
                sqlx::query_scalar("SELECT domain FROM account_domain_blocks WHERE account_id=$1")
                    .bind(account_id)
                    .fetch_all(pool)
                    .await?;
            if !excluded_ids.is_empty() {
                query
                    .push(" AND NOT statuses.account_id=ANY(")
                    .push_bind(excluded_ids)
                    .push(")");
            }
            if !excluded_domains.is_empty() {
                query
                    .push(" AND (accounts.domain IS NULL OR NOT accounts.domain=ANY(")
                    .push_bind(excluded_domains)
                    .push("))");
            }
        }
        self.append_order_and_window(
            &mut query,
            "status_trends.language",
            "status_trends.score",
            &preferred,
        );
        Ok(query.build_query_as().fetch_all(pool).await?)
    }
}
