use std::collections::HashMap;

use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::models::tag::TagRow;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Unknown filter: {0}")]
    UnknownFilter(String),
    #[error("Unknown status: {0}")]
    UnknownStatus(String),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
}

pub async fn results(
    pool: &PgPool,
    params: &HashMap<String, String>,
) -> Result<Vec<TagRow>, Error> {
    let mut query = QueryBuilder::<Postgres>::new(format!(
        "SELECT {} FROM tags JOIN tag_trends ON tag_trends.tag_id=tags.id WHERE TRUE",
        crate::models::tag::QUALIFIED_COLUMNS
    ));
    for (key, value) in params {
        let value = value.trim();
        if key == "page" || value.is_empty() {
            continue;
        }
        match key.as_str() {
            "trending" if value == "allowed" => {
                query.push(" AND tag_trends.allowed=TRUE");
            }
            "trending" => {}
            "status" => match value {
                "approved" => {
                    query.push(" AND tags.trendable=TRUE");
                }
                "rejected" => {
                    query.push(" AND tags.trendable=FALSE");
                }
                "pending_review" => {
                    query.push(
                        " AND tags.reviewed_at IS NULL AND tags.requested_review_at IS NOT NULL",
                    );
                }
                _ => return Err(Error::UnknownStatus(value.to_owned())),
            },
            _ => return Err(Error::UnknownFilter(key.clone())),
        }
    }
    query.push(" ORDER BY tag_trends.score DESC");
    Ok(query
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?)
}
