use std::collections::HashMap;

use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::models::preview_card::PreviewCard;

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
) -> Result<Vec<PreviewCard>, Error> {
    let mut query = QueryBuilder::<Postgres>::new(format!(
        "SELECT {} FROM preview_cards JOIN preview_card_trends \
         ON preview_card_trends.preview_card_id=preview_cards.id WHERE TRUE",
        crate::models::preview_card::QUALIFIED_CARD_COLUMNS
    ));
    for (key, value) in params {
        let value = value.trim();
        if key == "page" || value.is_empty() {
            continue;
        }
        match key.as_str() {
            "trending" if value == "allowed" => {
                query.push(" AND preview_card_trends.allowed=TRUE");
            }
            "trending" => {}
            "locale" => {
                query
                    .push(" AND preview_card_trends.language=")
                    .push_bind(value.to_owned());
            }
            _ => return Err(Error::UnknownFilter(key.clone())),
        }
    }
    query.push(" ORDER BY preview_card_trends.score DESC");
    Ok(query
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(crate::error::AppError::from)?)
}
