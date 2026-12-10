use crate::vendor::active_model;
use crate::vendor::ruby_string::is_blank;
use sqlx::{PgPool, Postgres, QueryBuilder};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Params<'a> {
    pub pinned: Option<&'a str>,
    pub tagged: Option<&'a str>,
    pub only_media: Option<&'a str>,
    pub exclude_replies: Option<&'a str>,
    pub exclude_reblogs: Option<&'a str>,
    pub exclude_direct: Option<&'a str>,
}

impl Params<'_> {
    pub fn pinned(&self) -> bool {
        active_model::truthy(self.pinned)
    }

    pub fn only_media(&self) -> bool {
        active_model::truthy(self.only_media)
    }

    pub fn exclude_replies(&self) -> bool {
        active_model::truthy(self.exclude_replies)
    }

    pub fn exclude_reblogs(&self) -> bool {
        active_model::truthy(self.exclude_reblogs)
    }

    pub fn exclude_direct(&self) -> bool {
        active_model::truthy(self.exclude_direct)
    }

    pub fn tagged(&self) -> bool {
        self.tagged.is_some_and(|value| !is_blank(value))
    }

    pub fn reblogs_may_occur(&self) -> bool {
        !self.exclude_reblogs() && !self.only_media() && !self.tagged()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Audience {
    #[default]
    Public,
    Admin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scope<'a> {
    pub with_discarded: bool,
    pub ids: Option<&'a [i64]>,
}

pub async fn results(
    pool: &PgPool,
    account_id: i64,
    current_account_id: Option<i64>,
    params: Params<'_>,
) -> Result<Vec<i64>, sqlx::Error> {
    results_for(
        pool,
        account_id,
        current_account_id,
        params,
        Audience::Public,
    )
    .await
}

pub async fn results_for(
    pool: &PgPool,
    account_id: i64,
    current_account_id: Option<i64>,
    params: Params<'_>,
    audience: Audience,
) -> Result<Vec<i64>, sqlx::Error> {
    results_scoped(
        pool,
        account_id,
        current_account_id,
        params,
        audience,
        Scope::default(),
    )
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pagination {
    pub limit: i64,
    pub max_id: Option<i64>,
    pub since_id: Option<i64>,
    pub min_id: Option<i64>,
}

impl Pagination {
    fn is_min_id_paged(&self) -> bool {
        self.min_id.is_some()
    }
}

pub async fn results_scoped(
    pool: &PgPool,
    account_id: i64,
    current_account_id: Option<i64>,
    params: Params<'_>,
    audience: Audience,
    scope: Scope<'_>,
) -> Result<Vec<i64>, sqlx::Error> {
    run(
        pool,
        account_id,
        current_account_id,
        params,
        audience,
        scope,
        None,
    )
    .await
}

pub async fn results_paginated(
    pool: &PgPool,
    account_id: i64,
    current_account_id: Option<i64>,
    params: Params<'_>,
    audience: Audience,
    scope: Scope<'_>,
    pagination: Pagination,
) -> Result<Vec<i64>, sqlx::Error> {
    run(
        pool,
        account_id,
        current_account_id,
        params,
        audience,
        scope,
        Some(pagination),
    )
    .await
}

async fn run(
    pool: &PgPool,
    account_id: i64,
    current_account_id: Option<i64>,
    params: Params<'_>,
    audience: Audience,
    scope: Scope<'_>,
    pagination: Option<Pagination>,
) -> Result<Vec<i64>, sqlx::Error> {
    let account: Option<(Option<String>, Option<chrono::NaiveDateTime>)> =
        sqlx::query_as("SELECT domain, suspended_at FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_optional(pool)
            .await?;
    let Some((_account_domain, suspended_at)) = account else {
        return Ok(Vec::new());
    };
    if suspended_at.is_some() && account_id != -99 {
        return Ok(Vec::new());
    }

    let mut follower = false;
    let mut blocked = false;
    if let Some(viewer_id) = current_account_id.filter(|id| *id != account_id) {
        let viewer_domain: Option<String> =
            sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
                .bind(viewer_id)
                .fetch_optional(pool)
                .await?
                .flatten();
        let relationship: (bool, bool) = sqlx::query_as(
            "SELECT
               EXISTS(SELECT 1 FROM follows WHERE account_id = $1 AND target_account_id = $2),
               EXISTS(SELECT 1 FROM blocks WHERE account_id = $2 AND target_account_id = $1)",
        )
        .bind(viewer_id)
        .bind(account_id)
        .fetch_one(pool)
        .await?;
        follower = relationship.0;
        blocked = audience == Audience::Public && relationship.1;
        if !blocked && audience == Audience::Public {
            if let Some(domain) = viewer_domain.filter(|domain| !domain.is_empty()) {
                blocked = sqlx::query_scalar(
                    "SELECT EXISTS(
                       SELECT 1 FROM account_domain_blocks
                       WHERE account_id = $1 AND domain = $2
                     )",
                )
                .bind(account_id)
                .bind(domain)
                .fetch_one(pool)
                .await?;
            }
        }
    }
    if blocked {
        return Ok(Vec::new());
    }

    let mut query = QueryBuilder::<Postgres>::new(if scope.with_discarded {
        "SELECT s.id FROM statuses s WHERE s.account_id = "
    } else {
        "SELECT s.id FROM statuses s WHERE s.deleted_at IS NULL AND s.account_id = "
    });
    query.push_bind(account_id);

    if let Some(ids) = scope.ids {
        query
            .push(" AND s.id = ANY(")
            .push_bind(ids.to_vec())
            .push(")");
    }

    match current_account_id {
        None => {
            query.push(" AND s.visibility IN (0, 1)");
        }
        Some(viewer_id) if viewer_id == account_id => {
            if params.exclude_direct() {
                query.push(" AND s.visibility IN (0, 1, 2)");
            }
        }
        Some(viewer_id) => {
            let visible = if follower { "(0, 1, 2)" } else { "(0, 1)" };
            if params.exclude_direct() && follower {
                query.push(" AND s.visibility IN ").push(visible);
            } else if params.exclude_direct() {
                // A private post that mentions the viewer is visible to a non-follower.
                query
                    .push(" AND (s.visibility IN (0, 1) OR (s.visibility = 2 AND EXISTS (SELECT 1 FROM mentions me WHERE me.status_id = s.id AND me.account_id = ")
                    .push_bind(viewer_id)
                    .push(")))");
            } else {
                query.push(" AND (s.visibility IN ")
                    .push(visible)
                    .push(" OR EXISTS (SELECT 1 FROM mentions me WHERE me.status_id = s.id AND me.account_id = ")
                    .push_bind(viewer_id)
                    .push("))");
            }

            if params.reblogs_may_occur() {
                query.push(
                    " AND (s.reblog_of_id IS NULL OR EXISTS (
                        SELECT 1 FROM statuses rb
                        JOIN accounts ra ON ra.id = rb.account_id
                        WHERE rb.id = s.reblog_of_id
                          AND (ra.domain IS NULL OR NOT EXISTS (
                            SELECT 1 FROM account_domain_blocks adb
                            WHERE adb.account_id = ",
                )
                .push_bind(viewer_id)
                .push(
                    " AND adb.domain = ra.domain))
                          AND NOT EXISTS (
                            SELECT 1 FROM blocks b
                            WHERE (b.account_id = ",
                )
                .push_bind(viewer_id)
                .push(" AND b.target_account_id = rb.account_id) OR (b.account_id = rb.account_id AND b.target_account_id = ")
                .push_bind(viewer_id)
                .push(
                    "))
                          AND NOT EXISTS (
                            SELECT 1 FROM mutes m
                            WHERE m.account_id = ",
                )
                .push_bind(viewer_id)
                .push(" AND m.target_account_id = rb.account_id)
                    ))");
            }
        }
    }

    if params.only_media() {
        query.push(
            " AND (s.ordered_media_attachment_ids IS NULL OR s.ordered_media_attachment_ids <> '{}')
              AND EXISTS (SELECT 1 FROM media_attachments ma
                          WHERE ma.status_id = s.id AND ma.account_id = ",
        )
        .push_bind(account_id)
        .push(")");
    }
    if params.exclude_replies() {
        query.push(" AND (NOT s.reply OR s.in_reply_to_account_id = s.account_id)");
    }
    if params.exclude_reblogs() {
        query.push(" AND s.reblog_of_id IS NULL");
    }
    if params.pinned() {
        query.push(" AND EXISTS (SELECT 1 FROM status_pins sp WHERE sp.status_id = s.id AND sp.account_id = ")
            .push_bind(account_id)
            .push(")");
    }
    if params.tagged() {
        let normalized =
            crate::app::lib::hashtag_normalizer::normalize(params.tagged.unwrap_or_default());
        let tag_id: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM tags WHERE lower(name) = lower($1) ORDER BY id LIMIT 1",
        )
        .bind(normalized)
        .fetch_optional(pool)
        .await?;
        let Some(tag_id) = tag_id else {
            return Ok(Vec::new());
        };
        query.push(" AND EXISTS (SELECT 1 FROM statuses_tags st WHERE st.status_id = s.id AND st.tag_id = ")
            .push_bind(tag_id)
            .push(")");
    }

    let Some(pagination) = pagination else {
        if params.pinned() {
            query.push(" ORDER BY (SELECT sp.created_at FROM status_pins sp WHERE sp.status_id = s.id AND sp.account_id = ")
                .push_bind(account_id)
                .push(" LIMIT 1) DESC");
        } else {
            query.push(" ORDER BY s.id DESC");
        }
        return query.build_query_scalar().fetch_all(pool).await;
    };

    if pagination.is_min_id_paged() {
        if let Some(min_id) = pagination.min_id {
            query.push(" AND s.id > ").push_bind(min_id);
        }
        if let Some(max_id) = pagination.max_id {
            query.push(" AND s.id < ").push_bind(max_id);
        }
        query
            .push(" ORDER BY s.id ASC LIMIT ")
            .push_bind(pagination.limit);
        let mut ids: Vec<i64> = query.build_query_scalar().fetch_all(pool).await?;
        ids.reverse();
        return Ok(ids);
    }

    if let Some(max_id) = pagination.max_id {
        query.push(" AND s.id < ").push_bind(max_id);
    }
    if let Some(since_id) = pagination.since_id {
        query.push(" AND s.id > ").push_bind(since_id);
    }
    if params.pinned() {
        query.push(" ORDER BY (SELECT sp.created_at FROM status_pins sp WHERE sp.status_id = s.id AND sp.account_id = ")
            .push_bind(account_id)
            .push(" LIMIT 1) DESC, s.id DESC");
    } else {
        query.push(" ORDER BY s.id DESC");
    }
    query.push(" LIMIT ").push_bind(pagination.limit);
    query.build_query_scalar().fetch_all(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_use_the_boolean_cast() {
        let p = Params {
            only_media: Some("true"),
            exclude_replies: Some("0"),
            exclude_reblogs: Some(""),
            ..Default::default()
        };
        assert!(p.only_media());
        assert!(!p.exclude_replies());
        assert!(!p.exclude_reblogs());
        assert!(!p.pinned());
    }

    #[test]
    fn tagged_is_present_not_cast() {
        assert!(!Params {
            tagged: None,
            ..Default::default()
        }
        .tagged());
        assert!(!Params {
            tagged: Some("  "),
            ..Default::default()
        }
        .tagged());
        assert!(Params {
            tagged: Some("false"),
            ..Default::default()
        }
        .tagged());
        assert!(Params {
            tagged: Some("cats"),
            ..Default::default()
        }
        .tagged());
    }

    #[test]
    fn reblogs_may_occur_logic() {
        assert!(Params::default().reblogs_may_occur());
        assert!(!Params {
            exclude_reblogs: Some("1"),
            ..Default::default()
        }
        .reblogs_may_occur());
        assert!(!Params {
            only_media: Some("1"),
            ..Default::default()
        }
        .reblogs_may_occur());
        assert!(!Params {
            tagged: Some("cats"),
            ..Default::default()
        }
        .reblogs_may_occur());
    }
}
