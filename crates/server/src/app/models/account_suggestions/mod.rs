pub mod fasp_source;
pub mod friends_of_friends_source;
pub mod global_source;
pub mod setting_source;
pub mod similar_profiles_source;
pub mod source;
pub mod suggestion;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::helpers::database_helper::Database;
use crate::error::AppResult;
use suggestion::Suggestion;

pub const BATCH_SIZE: i64 = 40;

pub fn cache_key(account_id: i64) -> String {
    format!("follow_recommendations/{account_id}")
}

pub const CACHE_TTL_SECONDS: i64 = 15 * 60;

pub fn merge_sources(entries: &[(i64, Vec<String>)]) -> Vec<(i64, Vec<String>)> {
    let mut merged: Vec<(i64, Vec<String>)> = Vec::new();
    for (account_id, sources) in entries {
        match merged.iter_mut().find(|(id, _)| id == account_id) {
            Some((_, existing)) => existing.extend(sources.iter().cloned()),
            None => merged.push((*account_id, sources.clone())),
        }
    }
    merged
}

pub fn page(entries: &[(i64, Vec<String>)], limit: i64, offset: i64) -> Vec<(i64, Vec<String>)> {
    if offset < 0 || limit < 0 {
        return Vec::new();
    }
    entries
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .cloned()
        .collect()
}

pub fn shuffle(entries: &mut [(i64, Vec<String>)]) {
    let mut index = entries.len();
    while index > 1 {
        index -= 1;
        let swap = crate::vendor::secure_random::random_below(index as i64 + 1) as usize;
        entries.swap(index, swap);
    }
}

pub struct SourceInputs<'a> {
    pub setting: Option<&'a str>,
    pub local_domains: &'a [&'a str],
    pub locale: &'a str,
}

pub async fn collect(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    inputs: &SourceInputs<'_>,
) -> AppResult<Vec<(i64, Vec<String>)>> {
    let account = crate::models::account::find(pool, account_id).await?;
    let excluded_ids = account
        .excluded_from_timeline_account_ids(pool, redis)
        .await?;
    let excluded_domains = account.excluded_from_timeline_domains(pool, redis).await?;
    let elasticsearch = crate::config::chewy::Elasticsearch::from_process();

    let mut entries: Vec<(i64, Vec<String>)> = Vec::new();

    for (id, key) in setting_source::get(
        pool,
        account_id,
        &excluded_ids,
        &excluded_domains,
        inputs.setting,
        inputs.local_domains,
        BATCH_SIZE,
    )
    .await?
    {
        entries.push((id, vec![key.to_owned()]));
    }

    for (id, key) in friends_of_friends_source::get(pool, account_id, BATCH_SIZE).await? {
        entries.push((id, vec![key.to_owned()]));
    }

    for (id, key) in similar_profiles_source::get(
        pool,
        account_id,
        &excluded_ids,
        &excluded_domains,
        &elasticsearch,
        BATCH_SIZE,
    )
    .await?
    {
        entries.push((id, vec![key.to_owned()]));
    }

    for (id, reasons) in global_source::get(
        pool,
        account_id,
        &excluded_ids,
        &excluded_domains,
        inputs.locale,
        BATCH_SIZE,
    )
    .await?
    {
        entries.push((id, reasons));
    }

    for (id, key) in fasp_source::get(
        pool,
        account_id,
        &excluded_ids,
        &excluded_domains,
        BATCH_SIZE,
    )
    .await?
    {
        entries.push((id, vec![key.to_owned()]));
    }

    Ok(merge_sources(&entries))
}

pub async fn get(
    db: &Database,
    redis: &mut ConnectionManager,
    account_id: i64,
    inputs: &SourceInputs<'_>,
    limit: i64,
    offset: i64,
) -> AppResult<Vec<Suggestion>> {
    let pool = db.reading();
    let key = cache_key(account_id);
    let cached = crate::config::cache::read(redis, &key).await?;
    let entries =
        match cached.and_then(|hit| serde_json::from_value::<Vec<(i64, Vec<String>)>>(hit).ok()) {
            Some(entries) => entries,
            None => {
                let mut entries = collect(pool, redis, account_id, inputs).await?;
                shuffle(&mut entries);
                crate::config::cache::write_with_expiry(
                    redis,
                    &key,
                    &serde_json::to_value(&entries)?,
                    Some(CACHE_TTL_SECONDS),
                )
                .await?;
                entries
            }
        };

    let wanted = page(&entries, limit, offset);
    let ids: Vec<i64> = wanted.iter().map(|(id, _)| *id).collect();
    let present: Vec<i64> = sqlx::query_scalar("SELECT id FROM accounts WHERE id = ANY($1)")
        .bind(&ids)
        .fetch_all(pool)
        .await?;

    Ok(wanted
        .into_iter()
        .filter(|(id, _)| present.contains(id))
        .map(|(account_id, sources)| Suggestion {
            account_id,
            sources,
        })
        .collect())
}

pub async fn remove(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    crate::models::follow_recommendation_mute::FollowRecommendationMute::create(
        pool,
        redis,
        account_id,
        target_account_id,
    )
    .await?;
    Ok(())
}
