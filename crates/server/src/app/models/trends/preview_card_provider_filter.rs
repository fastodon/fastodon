use std::collections::HashMap;

use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::models::preview_card_provider::{PreviewCardProvider, COLUMNS};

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
) -> Result<Vec<PreviewCardProvider>, Error> {
    let mut query = QueryBuilder::<Postgres>::new(format!(
        "SELECT {COLUMNS} FROM preview_card_providers WHERE TRUE"
    ));
    for (key, value) in params {
        let value = value.trim();
        if key == "page" || value.is_empty() {
            continue;
        }
        match key.as_str() {
            "status" => match value {
                "approved" => {
                    query.push(" AND trendable=TRUE");
                }
                "rejected" => {
                    query.push(" AND trendable=FALSE");
                }
                "pending_review" => {
                    query.push(" AND reviewed_at IS NULL");
                }
                _ => return Err(Error::UnknownStatus(value.to_owned())),
            },
            _ => return Err(Error::UnknownFilter(key.clone())),
        }
    }
    query.push(" ORDER BY domain ASC");
    Ok(query
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?)
}
