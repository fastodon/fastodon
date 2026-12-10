use std::collections::HashMap;

use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::tag::TagRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagRelationships {
    pub following_map: HashMap<i64, bool>,
    pub featuring_map: HashMap<i64, bool>,
}

impl TagRelationships {
    pub async fn load(
        pool: &PgPool,
        tags: &[TagRow],
        current_account_id: Option<i64>,
        following_overrides: HashMap<i64, bool>,
        featuring_overrides: HashMap<i64, bool>,
    ) -> AppResult<Self> {
        let Some(account_id) = current_account_id else {
            return Ok(Self::default());
        };
        let tag_ids: Vec<i64> = tags.iter().map(|tag| tag.id).collect();
        let following_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT tag_id FROM tag_follows WHERE tag_id = ANY($1) AND account_id = $2",
        )
        .bind(&tag_ids)
        .bind(account_id)
        .fetch_all(pool)
        .await?;
        let featuring_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT tag_id FROM featured_tags WHERE tag_id = ANY($1) AND account_id = $2",
        )
        .bind(&tag_ids)
        .bind(account_id)
        .fetch_all(pool)
        .await?;
        let mut following_map: HashMap<i64, bool> =
            following_ids.into_iter().map(|id| (id, true)).collect();
        let mut featuring_map: HashMap<i64, bool> =
            featuring_ids.into_iter().map(|id| (id, true)).collect();
        following_map.extend(following_overrides);
        featuring_map.extend(featuring_overrides);
        Ok(Self {
            following_map,
            featuring_map,
        })
    }

    pub fn viewer(&self, tag_id: i64) -> crate::app::serializers::rest_serializer::TagViewer {
        crate::app::serializers::rest_serializer::TagViewer {
            following: self.following_map.get(&tag_id).copied().unwrap_or(false),
            featuring: self.featuring_map.get(&tag_id).copied().unwrap_or(false),
        }
    }
}
