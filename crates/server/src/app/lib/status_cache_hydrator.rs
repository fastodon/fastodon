use redis::aio::ConnectionManager;
use serde_json::{Map, Value};
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{Renderer, Viewer};
use crate::error::AppResult;
use crate::models::account;
use crate::models::status::StatusRow;

#[derive(Debug, Clone)]
pub struct HydratedStatus {
    pub id: i64,
    pub account_id: i64,
    pub conversation_id: Option<i64>,
    pub poll_id: Option<i64>,
    pub preview_card_unverified_author_account_id: Option<i64>,
    pub local: bool,
    pub reblog: Option<Box<HydratedStatus>>,
    pub stats: StatusStats,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StatusStats {
    pub replies_count: i64,
    pub reblogs_count: i64,
    pub favourites_count: i64,
    pub quotes_count: i64,
    pub untrusted_reblogs_count: Option<i64>,
    pub untrusted_favourites_count: Option<i64>,
    pub local: bool,
}

impl StatusStats {
    fn untrusted(&self, value: Option<i64>) -> Option<i64> {
        if self.local {
            None
        } else {
            value
        }
    }

    fn reblogs(&self) -> i64 {
        self.untrusted(self.untrusted_reblogs_count)
            .unwrap_or(self.reblogs_count)
    }

    fn favourites(&self) -> i64 {
        self.untrusted(self.untrusted_favourites_count)
            .unwrap_or(self.favourites_count)
    }
}

async fn poll_state(
    pool: &PgPool,
    status: &HydratedStatus,
    account_id: i64,
    fresh: bool,
) -> AppResult<(bool, Vec<i32>)> {
    if fresh {
        return Ok((status.account_id == account_id, Vec::new()));
    }
    if status.account_id == account_id {
        return Ok((true, Vec::new()));
    }
    let Some(poll_id) = status.poll_id else {
        return Ok((false, Vec::new()));
    };
    let own_votes: Vec<i32> =
        sqlx::query_scalar("SELECT choice FROM poll_votes WHERE poll_id=$1 AND account_id=$2")
            .bind(poll_id)
            .bind(account_id)
            .fetch_all(pool)
            .await?;
    Ok((!own_votes.is_empty(), own_votes))
}

fn object_mut<'a>(payload: &'a mut Value, key: &str) -> Option<&'a mut Map<String, Value>> {
    payload.get_mut(key)?.as_object_mut()
}

fn present(payload: &Value, key: &str) -> bool {
    payload.get(key).is_some_and(|value| !value.is_null())
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    pool: &'a PgPool,
    renderer: &'a Renderer,
    viewer: &'a Viewer,
    now: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Default)]
struct Decisions {
    filtered: Value,
    quote_approval_current_user: Option<Value>,
    account_feature_approval_current_user: Option<Value>,
    application: Option<Value>,
}

async fn fill_status_payload(
    scope: Scope<'_>,
    redis: &mut ConnectionManager,
    payload: &mut Value,
    status: &HydratedStatus,
    decisions: &Decisions,
    fresh: bool,
    nested: bool,
) -> AppResult<()> {
    let Scope { pool, viewer, .. } = scope;
    let account_id = viewer.account_id;
    let interactions = crate::models::account::status_interactions(
        pool,
        account_id,
        status.id,
        status.id,
        status.conversation_id,
    )
    .await?;
    let (voted, own_votes) = if present(payload, "poll") {
        poll_state(pool, status, account_id, fresh).await?
    } else {
        (false, Vec::new())
    };

    let Some(map) = payload.as_object_mut() else {
        return Ok(());
    };
    map.insert("favourited".into(), Value::Bool(interactions.favourited));
    map.insert("reblogged".into(), Value::Bool(interactions.reblogged));
    map.insert("muted".into(), Value::Bool(interactions.muted));
    map.insert("bookmarked".into(), Value::Bool(interactions.bookmarked));
    if status.account_id == account_id {
        map.insert("pinned".into(), Value::Bool(interactions.pinned));
    }
    map.insert("filtered".into(), decisions.filtered.clone());

    if let Some(current_user) = &decisions.quote_approval_current_user {
        if let Some(quote_approval) = object_mut(payload, "quote_approval") {
            quote_approval.insert("current_user".into(), current_user.clone());
        }
    }

    if present(payload, "quote") {
        let hydrated = hydrate_quote_payload(
            scope,
            redis,
            payload
                .get_mut("quote")
                .map(Value::take)
                .unwrap_or(Value::Null),
            status.id,
            nested,
        )
        .await?;
        if let Some(map) = payload.as_object_mut() {
            map.insert("quote".into(), hydrated);
        }
    }

    if present(payload, "poll") {
        if let Some(poll) = object_mut(payload, "poll") {
            poll.insert("voted".into(), Value::Bool(voted));
            poll.insert(
                "own_votes".into(),
                Value::Array(own_votes.into_iter().map(Value::from).collect()),
            );
        }
    }

    if present(payload, "card") {
        let missing = status.preview_card_unverified_author_account_id == Some(account_id);
        if let Some(card) = object_mut(payload, "card") {
            card.insert("missing_attribution".into(), Value::Bool(missing));
        }
    }

    if nested {
        if let Some(map) = payload.as_object_mut() {
            map.insert(
                "replies_count".into(),
                Value::from(status.stats.replies_count),
            );
            map.insert("reblogs_count".into(), Value::from(status.stats.reblogs()));
            map.insert(
                "favourites_count".into(),
                Value::from(status.stats.favourites()),
            );
            map.insert(
                "quotes_count".into(),
                Value::from(status.stats.quotes_count),
            );
        }
    }

    hydrate_account(payload, decisions);
    Ok(())
}

fn hydrate_quote_payload<'a>(
    scope: Scope<'a>,
    redis: &'a mut ConnectionManager,
    base: Value,
    status_id: i64,
    nested: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        let Scope { pool, viewer, .. } = scope;
        let account_id = viewer.account_id;
        let Some(quote) = crate::app::lib::inline_renderer::find_quote(pool, status_id).await?
        else {
            return Ok(Value::Null);
        };
        if !quote.is_acceptable() {
            return Ok(Value::Null);
        }

        let mut payload = base;
        let target_key = if nested {
            "quoted_status_id"
        } else {
            "quoted_status"
        };
        if nested {
            if let Some(map) = payload.as_object_mut() {
                map.shift_remove("quoted_status");
            }
        }

        let quoted = match quote.quoted_status_id {
            Some(id) => StatusRow::find_by_id(pool, id).await?,
            None => None,
        };

        if !quote.is_accepted() {
            if let Some(map) = payload.as_object_mut() {
                map.insert(target_key.into(), Value::Null);
            }
            return Ok(payload);
        }

        let Some(quoted) = quoted else {
            if let Some(map) = payload.as_object_mut() {
                map.insert(target_key.into(), Value::Null);
                map.insert("state".into(), Value::String("deleted".to_owned()));
            }
            return Ok(payload);
        };

        let filter_state = filter_state_for_quote(pool, &quoted, account_id).await?;
        if let Some(map) = payload.as_object_mut() {
            map.insert(
                "state".into(),
                Value::String(
                    filter_state
                        .clone()
                        .unwrap_or_else(|| "accepted".to_owned()),
                ),
            );
        }

        if filter_state.as_deref() == Some("unauthorized") {
            if let Some(map) = payload.as_object_mut() {
                map.insert(target_key.into(), Value::Null);
            }
        } else if nested {
            if let Some(map) = payload.as_object_mut() {
                map.insert(
                    "quoted_status_id".into(),
                    Value::String(quoted.id.to_string()),
                );
            }
        } else {
            let hit = crate::config::cache::read(redis, &fan_out_key(quoted.id)).await?;
            let inner = hydrate_row(scope, redis, &quoted, hit, true).await?;
            if let Some(map) = payload.as_object_mut() {
                map.insert("quoted_status".into(), inner);
            }
        }

        Ok(payload)
    })
}

pub(crate) async fn filter_state_for_quote(
    pool: &PgPool,
    quoted: &StatusRow,
    account_id: i64,
) -> AppResult<Option<String>> {
    let author = account::find(pool, quoted.account_id).await?;
    let policy =
        crate::policies::status_policy::StatusPolicyFacts::load(pool, quoted.id, Some(account_id))
            .await?;
    let viewer_domain_blocks_author = match &author.domain {
        Some(domain) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
             WHERE account_id = $1 AND domain = $2)",
            )
            .bind(account_id)
            .bind(domain)
            .fetch_one(pool)
            .await?
        }
        None => false,
    };
    let viewer_mutes_author = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM mutes WHERE account_id = $1 AND target_account_id = $2)",
    )
    .bind(account_id)
    .bind(quoted.account_id)
    .fetch_one(pool)
    .await?;

    let facts = crate::policies::status_policy::StatusFilterFacts {
        policy: &policy,
        author_silenced: author.decision(false).is_silenced(),
        viewer_domain_blocks_author,
        viewer_mutes_author,
    };
    Ok(facts.filter_state_for_quote().map(str::to_owned))
}

fn hydrate_account(payload: &mut Value, decisions: &Decisions) {
    let Some(current_user) = &decisions.account_feature_approval_current_user else {
        return;
    };
    let has_id = payload
        .get("account")
        .and_then(|account| account.get("id"))
        .is_some_and(|id| !id.is_null());
    if !has_id {
        return;
    }
    if let Some(account) = object_mut(payload, "account") {
        if let Some(feature_approval) = account
            .get_mut("feature_approval")
            .and_then(Value::as_object_mut)
        {
            feature_approval.insert("current_user".into(), current_user.clone());
        }
    }
}

pub async fn hydrate(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    account_id: i64,
    nested: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let row = StatusRow::find(pool, status_id).await?;
    let hit = crate::config::cache::read(redis, &fan_out_key(row.id)).await?;
    let viewer = Viewer::new(account_id, now);
    let scope = Scope {
        pool,
        renderer,
        viewer: &viewer,
        now,
    };
    hydrate_row(scope, redis, &row, hit, nested).await
}

/// What `REST::StatusSerializer` renders for a signed-in viewer, as the API controllers use it:
/// the per-viewer fields of `hydrate` over a fresh rendering. Upstream reads the `fan-out/` cache
/// only to push streaming updates, so it may predate a preview card or an edit; REST responses
/// never come from it and never write it.
pub async fn render(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    account_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let row = StatusRow::find(pool, status_id).await?;
    let base =
        crate::app::lib::inline_renderer::render_status_at(pool, redis, renderer, row.id, now)
            .await?;
    let viewer = Viewer::new(account_id, now);
    let scope = Scope {
        pool,
        renderer,
        viewer: &viewer,
        now,
    };
    hydrate_row(scope, redis, &row, Some(base), false).await
}

/// `render` for a collection, in the order of `status_ids`.
pub async fn render_many(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_ids: &[i64],
    account_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Vec<Value>> {
    let rows = StatusRow::find_many(pool, status_ids).await?;
    let viewer = Viewer::new(account_id, now);
    let scope = Scope {
        pool,
        renderer,
        viewer: &viewer,
        now,
    };
    let mut documents = Vec::with_capacity(rows.len());
    for row in &rows {
        let base =
            crate::app::lib::inline_renderer::render_status_at(pool, redis, renderer, row.id, now)
                .await?;
        documents.push(hydrate_row(scope, redis, row, Some(base), false).await?);
    }
    Ok(documents)
}

fn fan_out_key(status_id: i64) -> String {
    format!("fan-out/{status_id}")
}

fn hydrate_row<'a>(
    scope: Scope<'a>,
    redis: &'a mut ConnectionManager,
    row: &'a StatusRow,
    hit: Option<Value>,
    nested: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        let Scope {
            pool,
            renderer,
            now,
            ..
        } = scope;
        let base = match hit {
            Some(hit) => hit,
            None => {
                let rendered = crate::app::lib::inline_renderer::render_status_at(
                    pool, redis, renderer, row.id, now,
                )
                .await?;
                crate::config::cache::write(redis, &fan_out_key(row.id), &rendered).await?;
                rendered
            }
        };

        let status = load_hydrated(pool, row).await?;
        let decisions = resolve_decisions(scope, row).await?;
        let reblog_decisions = match &status.reblog {
            Some(_) => {
                let original = StatusRow::find(pool, row.reblog_of_id.expect("reblog")).await?;
                Some(resolve_decisions(scope, &original).await?)
            }
            None => None,
        };

        hydrate_payload(
            scope,
            redis,
            base,
            &status,
            &decisions,
            reblog_decisions.as_ref(),
            nested,
        )
        .await
    })
}

async fn hydrate_payload(
    scope: Scope<'_>,
    redis: &mut ConnectionManager,
    base: Value,
    status: &HydratedStatus,
    decisions: &Decisions,
    reblog_decisions: Option<&Decisions>,
    nested: bool,
) -> AppResult<Value> {
    let mut payload = base;

    if !present(&payload, "application") && status.account_id == scope.viewer.account_id {
        if let Some(map) = payload.as_object_mut() {
            map.insert(
                "application".into(),
                decisions.application.clone().unwrap_or(Value::Null),
            );
        }
    }

    if present(&payload, "reblog") {
        hydrate_reblog_payload(
            scope,
            redis,
            &mut payload,
            status,
            decisions,
            reblog_decisions.unwrap_or(decisions),
            nested,
        )
        .await?;
    } else {
        fill_status_payload(
            scope,
            redis,
            &mut payload,
            status,
            decisions,
            !nested,
            nested,
        )
        .await?;
    }

    Ok(payload)
}

async fn hydrate_reblog_payload(
    scope: Scope<'_>,
    redis: &mut ConnectionManager,
    payload: &mut Value,
    status: &HydratedStatus,
    decisions: &Decisions,
    reblog_decisions: &Decisions,
    nested: bool,
) -> AppResult<()> {
    let account_id = scope.viewer.account_id;
    if let Some(map) = payload.as_object_mut() {
        map.insert("muted".into(), Value::Bool(false));
        map.insert("bookmarked".into(), Value::Bool(false));
        if status.account_id == account_id {
            map.insert("pinned".into(), Value::Bool(false));
        }
    }

    let original = status.reblog.as_deref();
    let reblog_missing_application = payload
        .get("reblog")
        .is_some_and(|reblog| !present(reblog, "application"));
    if reblog_missing_application
        && original.is_some_and(|original| original.account_id == account_id)
    {
        if let Some(reblog) = object_mut(payload, "reblog") {
            reblog.insert(
                "application".into(),
                reblog_decisions.application.clone().unwrap_or(Value::Null),
            );
        }
    }

    hydrate_account(payload, decisions);

    if let Some(original) = original {
        let mut reblog = payload
            .get_mut("reblog")
            .map(Value::take)
            .unwrap_or(Value::Null);
        fill_status_payload(
            scope,
            redis,
            &mut reblog,
            original,
            reblog_decisions,
            false,
            nested,
        )
        .await?;
        if let Some(map) = payload.as_object_mut() {
            map.insert("reblog".into(), reblog);
        }
    }

    for key in ["filtered", "favourited", "reblogged", "quote_approval"] {
        let value = payload
            .get("reblog")
            .and_then(|reblog| reblog.get(key))
            .cloned();
        if let Some(value) = value {
            if let Some(map) = payload.as_object_mut() {
                map.insert(key.into(), value);
            }
        }
    }

    Ok(())
}

async fn load_hydrated(pool: &PgPool, row: &StatusRow) -> AppResult<HydratedStatus> {
    let reblog = match row.reblog_of_id {
        Some(reblog_of_id) => match StatusRow::find_by_id(pool, reblog_of_id).await? {
            Some(original) => Some(Box::new(hydrated_one(pool, &original).await?)),
            None => None,
        },
        None => None,
    };
    Ok(HydratedStatus {
        reblog,
        ..hydrated_one(pool, row).await?
    })
}

async fn hydrated_one(pool: &PgPool, row: &StatusRow) -> AppResult<HydratedStatus> {
    let unverified: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT preview_cards.unverified_author_account_id \
         FROM preview_cards_statuses \
         JOIN preview_cards ON preview_cards.id = preview_cards_statuses.preview_card_id \
         WHERE preview_cards_statuses.status_id = $1 LIMIT 1",
    )
    .bind(row.id)
    .fetch_optional(pool)
    .await?;

    let stats = sqlx::query_as::<_, (i64, i64, i64, i64, Option<i64>, Option<i64>)>(
        "SELECT replies_count, reblogs_count, favourites_count, quotes_count, \
                untrusted_reblogs_count, untrusted_favourites_count \
         FROM status_stats WHERE status_id = $1",
    )
    .bind(row.id)
    .fetch_optional(pool)
    .await?;

    Ok(HydratedStatus {
        id: row.id,
        account_id: row.account_id,
        conversation_id: row.conversation_id,
        poll_id: row.poll_id,
        preview_card_unverified_author_account_id: unverified.flatten(),
        local: row.decision().is_local(),
        reblog: None,
        stats: stats.map_or_else(
            || StatusStats {
                local: row.decision().is_local(),
                ..StatusStats::default()
            },
            |(replies, reblogs, favourites, quotes, untrusted_reblogs, untrusted_favourites)| {
                StatusStats {
                    replies_count: replies,
                    reblogs_count: reblogs,
                    favourites_count: favourites,
                    quotes_count: quotes,
                    untrusted_reblogs_count: untrusted_reblogs,
                    untrusted_favourites_count: untrusted_favourites,
                    local: row.decision().is_local(),
                }
            },
        ),
    })
}

async fn resolve_decisions(scope: Scope<'_>, row: &StatusRow) -> AppResult<Decisions> {
    let Scope { pool, viewer, .. } = scope;
    let account_id = viewer.account_id;
    Ok(Decisions {
        filtered: crate::app::lib::inline_renderer::mapped_applied_custom_filter_json(
            pool,
            row,
            viewer.filters(pool).await?,
        )
        .await?,
        quote_approval_current_user: Some(Value::String(
            row.decision()
                .quote_policy_for_account_db(pool, Some(account_id))
                .await?
                .name()
                .to_owned(),
        )),
        account_feature_approval_current_user: {
            let author = account::find(pool, row.account_id).await?;
            Some(Value::String(
                author
                    .feature_policy_for_account_db(pool, Some(account_id))
                    .await?
                    .name()
                    .to_owned(),
            ))
        },
        application: payload_application(pool, row.application_id).await?,
    })
}

pub async fn payload_application(
    pool: &PgPool,
    application_id: Option<i64>,
) -> AppResult<Option<Value>> {
    let Some(application_id) = application_id else {
        return Ok(None);
    };

    let row = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT name, website FROM oauth_applications WHERE id = $1",
    )
    .bind(application_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(name, website)| {
        crate::app::serializers::ap_serializer::render_rest(
            &crate::app::serializers::rest_serializer::application(
                &crate::app::serializers::rest_serializer::Application { name, website },
            ),
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(id: i64, account_id: i64) -> HydratedStatus {
        HydratedStatus {
            id,
            account_id,
            conversation_id: None,
            poll_id: None,
            preview_card_unverified_author_account_id: None,
            local: true,
            reblog: None,
            stats: StatusStats::default(),
        }
    }

    fn decisions() -> Decisions {
        Decisions {
            filtered: json!([]),
            quote_approval_current_user: None,
            account_feature_approval_current_user: None,
            application: None,
        }
    }

    #[test]
    fn the_untrusted_counts_win_even_at_zero() {
        let stats = StatusStats {
            reblogs_count: 7,
            favourites_count: 9,
            untrusted_reblogs_count: Some(0),
            untrusted_favourites_count: None,
            local: false,
            ..StatusStats::default()
        };
        assert_eq!(stats.reblogs(), 0);
        assert_eq!(stats.favourites(), 9);
    }

    #[test]
    fn a_local_status_never_reads_its_untrusted_columns() {
        let stats = StatusStats {
            reblogs_count: 7,
            favourites_count: 9,
            untrusted_reblogs_count: Some(0),
            untrusted_favourites_count: Some(21),
            local: true,
            ..StatusStats::default()
        };
        assert_eq!(stats.reblogs(), 7);
        assert_eq!(stats.favourites(), 9);
    }

    #[test]
    fn an_account_payload_without_an_id_is_left_alone() {
        let mut payload = json!({ "account": { "feature_approval": {} } });
        let mut decisions = decisions();
        decisions.account_feature_approval_current_user = Some(json!("manual"));
        hydrate_account(&mut payload, &decisions);
        assert_eq!(
            payload["account"]["feature_approval"].get("current_user"),
            None
        );

        let mut payload = json!({ "account": { "id": "1", "feature_approval": {} } });
        hydrate_account(&mut payload, &decisions);
        assert_eq!(
            payload["account"]["feature_approval"]["current_user"],
            json!("manual")
        );
    }

    #[test]
    fn the_status_helpers_agree_with_the_ruby_guards() {
        let subject = status(1, 2);
        assert!(!present(&json!({ "poll": null }), "poll"));
        assert!(present(&json!({ "poll": {} }), "poll"));
        assert!(!present(&json!({}), "poll"));
        assert_eq!(subject.account_id, 2);
    }
}
