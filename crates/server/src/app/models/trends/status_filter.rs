use std::collections::HashMap;

use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::models::status::StatusRow;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Unknown filter: {0}")]
    UnknownFilter(String),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
}

pub async fn results(
    pool: &PgPool,
    params: &HashMap<String, String>,
) -> Result<Vec<StatusRow>, Error> {
    let mut query = QueryBuilder::<Postgres>::new(format!(
        "SELECT {} FROM statuses JOIN status_trends ON status_trends.status_id=statuses.id \
         WHERE statuses.deleted_at IS NULL",
        crate::models::status::QUALIFIED_COLUMNS
    ));
    for (key, value) in params {
        if key == "page" || value.trim().is_empty() {
            continue;
        }
        match key.as_str() {
            "trending" if value.trim() == "allowed" => {
                query.push(" AND status_trends.allowed=TRUE");
            }
            "trending" => {}
            "locale" => {
                query
                    .push(" AND status_trends.language=")
                    .push_bind(value.trim().to_owned());
            }
            _ => return Err(Error::UnknownFilter(key.clone())),
        }
    }
    query.push(" ORDER BY status_trends.score DESC");
    Ok(query
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?)
}
