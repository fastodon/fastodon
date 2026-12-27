use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;
use sqlx::{Postgres, QueryBuilder};

use crate::models::report::{Report, COLUMNS};

pub const KEYS: [&str; 6] = [
    "resolved",
    "unresolved",
    "account_id",
    "target_account_id",
    "by_target_domain",
    "target_origin",
];

pub type Params = IndexMap<String, String>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Unknown filter: {0}")]
    UnknownFilter(String),
    #[error("Unknown value: {0}")]
    UnknownValue(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportFilter {
    params: Params,
}

impl ReportFilter {
    pub fn new(params: Params) -> Self {
        Self { params }
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    pub async fn results_paginated(
        &self,
        pool: &sqlx::PgPool,
        limit: i64,
        cursor: crate::models::paginable::Cursor,
    ) -> Result<Vec<Report>, Error> {
        let mut query = self.scope()?;
        cursor.push_bounds(&mut query, "id");
        cursor.push_order(&mut query, "id", limit);
        Ok(cursor.read_back(query.build_query_as::<Report>().fetch_all(pool).await?))
    }

    pub async fn results(&self, pool: &sqlx::PgPool) -> Result<Vec<Report>, Error> {
        Ok(self
            .scope()?
            .build_query_as::<Report>()
            .fetch_all(pool)
            .await?)
    }

    fn scope(&self) -> Result<QueryBuilder<Postgres>, Error> {
        let resolved =
            crate::vendor::active_model::truthy(self.params.get("resolved").map(String::as_str));
        let unresolved =
            crate::vendor::active_model::truthy(self.params.get("unresolved").map(String::as_str));
        let mut query = QueryBuilder::<Postgres>::new(format!("SELECT {COLUMNS} FROM reports"));
        if !(resolved && unresolved) {
            if resolved {
                query.push(" WHERE action_taken_at IS NOT NULL");
            } else {
                query.push(" WHERE action_taken_at IS NULL");
            }
        } else {
            query.push(" WHERE TRUE");
        }
        let ignore_remote_origin = self.params.get("target_origin").map(String::as_str)
            == Some("remote")
            && self
                .params
                .get("by_target_domain")
                .is_some_and(|value| !is_blank(value));
        for (key, value) in &self.params {
            match key.as_str() {
                "resolved" | "unresolved" => {}
                "by_target_domain" => {
                    query
                        .push(" AND target_account_id IN (SELECT id FROM accounts WHERE domain=")
                        .push_bind(value)
                        .push(")");
                }
                "account_id" => match crate::vendor::active_model::id_lookup_value(value) {
                    Some(id) => {
                        query.push(" AND account_id=").push_bind(id);
                    }
                    None => {
                        query.push(" AND FALSE");
                    }
                },
                "target_account_id" => match crate::vendor::active_model::id_lookup_value(value) {
                    Some(id) => {
                        query.push(" AND target_account_id=").push_bind(id);
                    }
                    None => {
                        query.push(" AND FALSE");
                    }
                },
                "target_origin" if ignore_remote_origin => {}
                "target_origin" if value == "local" => {
                    query.push(
                        " AND target_account_id IN (SELECT id FROM accounts WHERE domain IS NULL)",
                    );
                }
                "target_origin" if value == "remote" => {
                    query.push(
                        " AND target_account_id IN (SELECT id FROM accounts WHERE domain IS NOT NULL)",
                    );
                }
                "target_origin" => return Err(Error::UnknownValue(value.clone())),
                _ => return Err(Error::UnknownFilter(key.clone())),
            }
        }
        Ok(query)
    }
}
