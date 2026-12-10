use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::concerns::paginable::Cursor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub with_replies: bool,
    pub with_reblogs: bool,
    pub local: bool,
    pub remote: bool,
    pub only_media: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Public,
    Authenticated,
    Disabled,
    Unknown,
}

impl Access {
    pub fn from_setting(value: &str) -> Self {
        match value {
            "public" => Self::Public,
            "authenticated" => Self::Authenticated,
            "disabled" => Self::Disabled,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Viewer {
    pub functional: bool,
    pub can_view_feeds: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Audience<'a> {
    pub local_setting: Access,
    pub remote_setting: Access,
    pub viewer: Option<Viewer>,
    pub excluded_account_ids: &'a [i64],
    pub excluded_domains: &'a [String],
    pub chosen_languages: &'a [String],
}

pub fn has_access(setting: Access, viewer: Option<Viewer>) -> bool {
    match setting {
        Access::Public => true,
        Access::Authenticated => viewer.is_some_and(|viewer| viewer.functional),
        Access::Disabled => viewer.is_some_and(|viewer| viewer.can_view_feeds),
        Access::Unknown => false,
    }
}

pub fn local_only(options: Options, remote_setting: Access, viewer: Option<Viewer>) -> bool {
    (options.local && !options.remote) || !has_access(remote_setting, viewer)
}

pub fn remote_only(options: Options, local_setting: Access, viewer: Option<Viewer>) -> bool {
    (options.remote && !options.local) || !has_access(local_setting, viewer)
}

pub fn incompatible(
    options: Options,
    local_setting: Access,
    remote_setting: Access,
    viewer: Option<Viewer>,
) -> bool {
    (local_only(options, remote_setting, viewer) && !has_access(local_setting, viewer))
        || (remote_only(options, local_setting, viewer) && !has_access(remote_setting, viewer))
}

pub struct Query {
    pub sql: String,
    pub binds: Vec<Bind>,
    pub reverse_after_fetch: bool,
}

pub enum Bind {
    Id(i64),
    Ids(Vec<i64>),
    Domains(Vec<String>),
    Languages(Vec<String>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagScopes {
    pub any: Vec<i64>,
    pub all: Vec<i64>,
    pub none: Vec<i64>,
}

pub const LIMIT_PER_MODE: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extra {
    pub tags: Option<TagScopes>,
    pub preview_card_id: Option<i64>,
    pub discoverable: bool,
}

pub fn build(
    options: Options,
    audience: Audience<'_>,
    limit: i64,
    cursor: Cursor,
) -> Option<Query> {
    build_with(options, audience, &Extra::default(), limit, cursor)
}

pub fn build_with(
    options: Options,
    audience: Audience<'_>,
    extra: &Extra,
    limit: i64,
    cursor: Cursor,
) -> Option<Query> {
    let Audience {
        local_setting,
        remote_setting,
        viewer,
        excluded_account_ids,
        excluded_domains,
        chosen_languages,
    } = audience;
    if incompatible(options, local_setting, remote_setting, viewer) {
        return None;
    }

    let local = local_only(options, remote_setting, viewer);
    let remote = remote_only(options, local_setting, viewer);

    let mut predicates = vec![
        "statuses.deleted_at IS NULL".to_owned(),
        "statuses.visibility = 0".to_owned(),
        "accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL".to_owned(),
        "accounts.silenced_at IS NULL".to_owned(),
    ];
    let mut binds: Vec<Bind> = Vec::new();
    let mut next = 1;

    if !options.with_replies {
        predicates.push(
            "(statuses.reply = FALSE OR statuses.in_reply_to_account_id = statuses.account_id)"
                .to_owned(),
        );
    }
    if !options.with_reblogs {
        predicates.push("statuses.reblog_of_id IS NULL".to_owned());
    }
    if local {
        predicates.push("(statuses.local = TRUE OR statuses.uri IS NULL)".to_owned());
    }
    if remote {
        predicates.push("(statuses.local = FALSE AND statuses.uri IS NOT NULL)".to_owned());
    }

    if viewer.is_some() {
        if !excluded_account_ids.is_empty() {
            predicates.push(format!("statuses.account_id <> ALL(${next}::bigint[])"));
            binds.push(Bind::Ids(excluded_account_ids.to_vec()));
            next += 1;
        }
        if !local && !excluded_domains.is_empty() {
            predicates.push(format!(
                "(accounts.domain IS NULL OR accounts.domain <> ALL(${next}::text[]))"
            ));
            binds.push(Bind::Domains(excluded_domains.to_vec()));
            next += 1;
        }
    }

    if options.only_media {
        predicates.push(
            "EXISTS(SELECT 1 FROM media_attachments WHERE media_attachments.status_id = statuses.id)"
                .to_owned(),
        );
    }

    if !chosen_languages.is_empty() {
        predicates.push(format!("statuses.language = ANY(${next}::text[])"));
        binds.push(Bind::Languages(chosen_languages.to_vec()));
        next += 1;
    }

    if extra.discoverable {
        predicates.push("accounts.discoverable = TRUE".to_owned());
        predicates.push("accounts.moved_to_account_id IS NULL".to_owned());
        predicates.push(
            "(accounts.domain IS NOT NULL OR EXISTS(SELECT 1 FROM users \
              WHERE users.account_id = accounts.id AND users.approved = TRUE \
              AND users.confirmed_at IS NOT NULL))"
                .to_owned(),
        );
        predicates.push(
            "EXISTS(SELECT 1 FROM account_stats WHERE account_stats.account_id = accounts.id)"
                .to_owned(),
        );
    }

    if let Some(preview_card_id) = extra.preview_card_id {
        predicates.push(format!(
            "EXISTS(SELECT 1 FROM preview_cards_statuses \
              WHERE preview_cards_statuses.status_id = statuses.id \
              AND preview_cards_statuses.preview_card_id = ${next})"
        ));
        binds.push(Bind::Id(preview_card_id));
        next += 1;
    }

    if let Some(tags) = &extra.tags {
        if !tags.any.is_empty() {
            predicates.push(format!(
                "EXISTS(SELECT 1 FROM statuses_tags \
                  WHERE statuses_tags.status_id = statuses.id \
                  AND statuses_tags.tag_id = ANY(${next}::bigint[]))"
            ));
            binds.push(Bind::Ids(tags.any.clone()));
            next += 1;
        }
        for tag_id in &tags.all {
            predicates.push(format!(
                "EXISTS(SELECT 1 FROM statuses_tags \
                  WHERE statuses_tags.status_id = statuses.id \
                  AND statuses_tags.tag_id = ${next})"
            ));
            binds.push(Bind::Id(*tag_id));
            next += 1;
        }
        if !tags.none.is_empty() {
            predicates.push(format!(
                "NOT EXISTS(SELECT 1 FROM statuses_tags \
                  WHERE statuses_tags.status_id = statuses.id \
                  AND statuses_tags.tag_id = ANY(${next}::bigint[]))"
            ));
            binds.push(Bind::Ids(tags.none.clone()));
            next += 1;
        }
    }

    let page = crate::models::concerns::paginable::to_a_paginated_by_id_on(
        "statuses.id",
        limit,
        cursor,
        next,
    );
    for bind in &page.binds {
        binds.push(Bind::Id(*bind));
    }

    Some(Query {
        sql: format!(
            "SELECT statuses.id FROM statuses \
             JOIN accounts ON accounts.id = statuses.account_id \
             WHERE {}{}",
            predicates.join(" AND "),
            page.sql
        ),
        binds,
        reverse_after_fetch: page.reverse_after_fetch,
    })
}

pub async fn run(pool: &PgPool, query: Query) -> AppResult<Vec<i64>> {
    let mut statement = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(&*query.sql));
    for bind in query.binds {
        statement = match bind {
            Bind::Id(value) => statement.bind(value),
            Bind::Ids(values) => statement.bind(values),
            Bind::Domains(values) | Bind::Languages(values) => statement.bind(values),
        };
    }
    let mut ids = statement.fetch_all(pool).await?;
    if query.reverse_after_fetch {
        ids.reverse();
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANON: Option<Viewer> = None;
    const USER: Option<Viewer> = Some(Viewer {
        functional: true,
        can_view_feeds: false,
    });
    const MOD: Option<Viewer> = Some(Viewer {
        functional: true,
        can_view_feeds: true,
    });

    #[test]
    fn a_public_feed_is_open_to_everyone() {
        assert!(has_access(Access::Public, ANON));
        assert!(has_access(Access::Public, USER));
    }

    #[test]
    fn an_authenticated_feed_needs_a_functional_user() {
        assert!(!has_access(Access::Authenticated, ANON));
        assert!(has_access(Access::Authenticated, USER));
        assert!(!has_access(
            Access::Authenticated,
            Some(Viewer {
                functional: false,
                can_view_feeds: false
            })
        ));
    }

    #[test]
    fn a_disabled_feed_needs_the_privilege() {
        assert!(!has_access(Access::Disabled, ANON));
        assert!(!has_access(Access::Disabled, USER));
        assert!(has_access(Access::Disabled, MOD));
    }

    #[test]
    fn an_unknown_setting_closes_the_feed() {
        assert!(!has_access(Access::Unknown, MOD));
    }

    #[test]
    fn a_closed_remote_feed_forces_local_only() {
        assert!(local_only(Options::default(), Access::Disabled, ANON));
        assert!(!local_only(Options::default(), Access::Public, ANON));
        assert!(local_only(
            Options {
                local: true,
                ..Options::default()
            },
            Access::Public,
            ANON
        ));
    }

    #[test]
    fn both_feeds_closed_yields_no_query() {
        assert!(incompatible(
            Options::default(),
            Access::Disabled,
            Access::Disabled,
            ANON
        ));
        assert!(!incompatible(
            Options::default(),
            Access::Public,
            Access::Public,
            ANON
        ));
    }
}
