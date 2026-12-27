use crate::models::custom_filter::{self, CachedFilter, FilterResult};
use std::collections::HashMap;

pub const PINNABLE_VISIBILITIES: [&str; 3] = ["public", "unlisted", "private"];

#[derive(Debug, Clone)]
pub struct Status {
    pub id: i64,
    pub reblog_of_id: Option<i64>,
    pub account_id: i64,
    pub visibility: String,
    pub conversation_id: Option<i64>,
    pub proper_idx: usize,
    pub quote: Option<Quote>,
    pub searchable_text: String,
}

impl Status {
    fn reblog(&self) -> bool {
        self.reblog_of_id.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct Quote {
    pub quoted_status_id: Option<i64>,
    pub quoted_status_idx: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relationships {
    pub status_ids: Vec<i64>,
    pub conversation_ids: Vec<i64>,
    pub pinnable_status_ids: Vec<i64>,
    pub filters_map: HashMap<i64, Vec<FilterResult>>,
}

type Arena = [Status];

fn uniq_compact(values: impl IntoIterator<Item = Option<i64>>) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for v in values.into_iter().flatten() {
        if seen.insert(v) {
            out.push(v);
        }
    }
    out
}

pub fn build(
    arena: &Arena,
    input: &[Option<usize>],
    current_account_id: i64,
    cached_filters: &[CachedFilter],
) -> Relationships {
    let statuses: Vec<usize> = input.iter().flatten().copied().collect();

    let proper = |idx: usize| -> &Status { &arena[arena[idx].proper_idx] };

    let status_ids = uniq_compact(statuses.iter().flat_map(|&i| {
        let s = &arena[i];
        [
            Some(s.id),
            s.reblog_of_id,
            proper(i).quote.as_ref().and_then(|q| q.quoted_status_id),
        ]
    }));

    let conversation_ids = uniq_compact(statuses.iter().flat_map(|&i| {
        let p = proper(i);
        let quoted_conv = p
            .quote
            .as_ref()
            .and_then(|q| q.quoted_status_idx)
            .and_then(|qi| arena[qi].conversation_id);
        [p.conversation_id, quoted_conv]
    }));

    let mut pinnable_status_ids = Vec::new();
    for &i in &statuses {
        let p = proper(i);
        let mut candidates: Vec<&Status> = vec![p];
        if let Some(qi) = p.quote.as_ref().and_then(|q| q.quoted_status_idx) {
            candidates.push(&arena[qi]);
        }
        for s in candidates {
            if s.account_id == current_account_id
                && PINNABLE_VISIBILITIES.contains(&s.visibility.as_str())
            {
                pinnable_status_ids.push(s.id);
            }
        }
    }

    let mut filter_input: Vec<usize> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for &i in &statuses {
        let mut candidates = vec![i];
        if let Some(qi) = proper(i).quote.as_ref().and_then(|q| q.quoted_status_idx) {
            candidates.push(qi);
        }
        for c in candidates {
            if seen_ids.insert(arena[c].id) {
                filter_input.push(c);
            }
        }
    }

    let filters_map = build_filters_map(arena, &filter_input, cached_filters);

    Relationships {
        status_ids,
        conversation_ids,
        pinnable_status_ids,
        filters_map,
    }
}

pub fn build_nil_account() -> Relationships {
    Relationships::default()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadedRelationships {
    pub reblogs_map: HashMap<i64, bool>,
    pub favourites_map: HashMap<i64, bool>,
    pub mutes_map: HashMap<i64, bool>,
    pub pins_map: HashMap<i64, bool>,
    pub bookmarks_map: HashMap<i64, bool>,
    pub filters_map: HashMap<i64, Vec<FilterResult>>,
    pub attributes_map: HashMap<i64, serde_json::Value>,
}

#[derive(Debug, Clone, Default)]
pub struct MapOverrides {
    pub reblogs_map: HashMap<i64, bool>,
    pub favourites_map: HashMap<i64, bool>,
    pub mutes_map: HashMap<i64, bool>,
    pub pins_map: HashMap<i64, bool>,
    pub bookmarks_map: HashMap<i64, bool>,
    pub filters_map: HashMap<i64, Vec<FilterResult>>,
    pub attributes_map: HashMap<i64, serde_json::Value>,
}

pub async fn load(
    pool: &sqlx::PgPool,
    redis: &mut redis::aio::ConnectionManager,
    arena: &Arena,
    input: &[Option<usize>],
    current_account_id: Option<i64>,
    mut overrides: MapOverrides,
    now: i64,
) -> crate::error::AppResult<LoadedRelationships> {
    let Some(account_id) = current_account_id else {
        return Ok(LoadedRelationships::default());
    };

    let cached_filters = custom_filter::cached_filters_for(pool, redis, account_id, now).await?;
    let relationships = build(arena, input, account_id, &cached_filters);

    let mut loaded = LoadedRelationships {
        reblogs_map: boolean_map(
            pool,
            "SELECT reblog_of_id FROM statuses \
             WHERE reblog_of_id = ANY($1) AND account_id = $2",
            &relationships.status_ids,
            account_id,
        )
        .await?,
        favourites_map: boolean_map(
            pool,
            "SELECT status_id FROM favourites \
             WHERE status_id = ANY($1) AND account_id = $2",
            &relationships.status_ids,
            account_id,
        )
        .await?,
        bookmarks_map: boolean_map(
            pool,
            "SELECT status_id FROM bookmarks \
             WHERE status_id = ANY($1) AND account_id = $2",
            &relationships.status_ids,
            account_id,
        )
        .await?,
        mutes_map: boolean_map(
            pool,
            "SELECT conversation_id FROM conversation_mutes \
             WHERE conversation_id = ANY($1) AND account_id = $2",
            &relationships.conversation_ids,
            account_id,
        )
        .await?,
        pins_map: boolean_map(
            pool,
            "SELECT status_id FROM status_pins \
             WHERE status_id = ANY($1) AND account_id = $2",
            &relationships.pinnable_status_ids,
            account_id,
        )
        .await?,
        filters_map: relationships.filters_map,
        attributes_map: std::mem::take(&mut overrides.attributes_map),
    };

    loaded.reblogs_map.extend(overrides.reblogs_map);
    loaded.favourites_map.extend(overrides.favourites_map);
    loaded.bookmarks_map.extend(overrides.bookmarks_map);
    loaded.mutes_map.extend(overrides.mutes_map);
    loaded.pins_map.extend(overrides.pins_map);
    loaded.filters_map.extend(overrides.filters_map);
    Ok(loaded)
}

async fn boolean_map(
    pool: &sqlx::PgPool,
    query: &str,
    ids: &[i64],
    account_id: i64,
) -> crate::error::AppResult<HashMap<i64, bool>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let values: Vec<Option<i64>> = sqlx::query_scalar(sqlx::AssertSqlSafe(query))
        .bind(ids)
        .bind(account_id)
        .fetch_all(pool)
        .await?;
    Ok(values.into_iter().flatten().map(|id| (id, true)).collect())
}

pub fn authoring_account_ids(
    arena: &Arena,
    input: &[Option<usize>],
    extra_quoted_account_ids: &HashMap<i64, i64>,
) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    let mut accounts = Vec::new();
    for &index in input.iter().flatten() {
        let status = &arena[index];
        let proper = &arena[status.proper_idx];
        let quote_account = proper.quote.as_ref().and_then(|quote| {
            quote
                .quoted_status_idx
                .map(|quoted| arena[quoted].account_id)
                .or_else(|| {
                    quote
                        .quoted_status_id
                        .and_then(|id| extra_quoted_account_ids.get(&id).copied())
                })
        });
        for account_id in [
            Some(status.account_id),
            Some(proper.account_id),
            quote_account,
        ]
        .into_iter()
        .flatten()
        {
            if seen.insert(account_id) {
                accounts.push(account_id);
            }
        }
    }
    accounts
}

fn build_filters_map(
    arena: &Arena,
    filter_input: &[usize],
    cached_filters: &[CachedFilter],
) -> HashMap<i64, Vec<FilterResult>> {
    let mut map = HashMap::new();
    for &i in filter_input {
        let status = &arena[i];
        let cf_status = custom_filter::Status {
            id: status.id,
            reblog_of_id: status.reblog_of_id,
            searchable_text: status.searchable_text.clone(),
        };
        let matches = custom_filter::apply_cached_filters(cached_filters, &cf_status);
        if !matches.is_empty() {
            map.insert(status.id, matches.clone());
            if status.reblog() {
                if let Some(rid) = status.reblog_of_id {
                    map.insert(rid, matches);
                }
            }
        }
    }
    map
}
