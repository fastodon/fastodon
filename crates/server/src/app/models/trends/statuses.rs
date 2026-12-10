use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::status::{StatusRow, Visibility};
use crate::models::trends::base::{self, Options};
use crate::models::trends::query::Query;

pub const PREFIX: &str = "trending_statuses";
pub const USED_KEY_TTL_SECONDS: i64 = 86_400;
pub const DEFAULT_OPTIONS: Options = Options {
    threshold: 5.0,
    review_threshold: 3,
    max_score_cooldown_seconds: 0,
    max_score_halflife_seconds: 0.0,
    score_halflife_seconds: 3_600.0,
    decay_threshold: 0.3,
};

pub fn used_key(at_time: DateTime<Utc>) -> String {
    used_key_for(PREFIX, at_time)
}

pub fn used_key_for(prefix: &str, at_time: DateTime<Utc>) -> String {
    base::used_key(prefix, at_time)
}

pub async fn record_used_id_for(
    prefix: &str,
    redis: &mut ConnectionManager,
    id: i64,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    base::record_used_id(prefix, redis, id, at_time).await
}
pub struct AuthorFacts {
    pub discoverable: bool,
    pub silenced: bool,
    pub sensitized: bool,
}

pub fn opted_into_trends(status: &StatusRow, author: &AuthorFacts) -> bool {
    Visibility::from_i32(status.visibility) == Some(Visibility::Public)
        && author.discoverable
        && !author.silenced
}

pub fn sensitive_content(status: &StatusRow, author: &AuthorFacts) -> bool {
    author.sensitized || !is_blank(&status.spoiler_text) || status.sensitive
}

pub struct QuoteFacts {
    pub acceptable: bool,
    pub quoted_status_present: bool,
    pub quoted_opted_in: bool,
    pub quoted_sensitive: bool,
}

pub fn trendable_quote(quote: &QuoteFacts) -> bool {
    quote.acceptable
        && quote.quoted_status_present
        && quote.quoted_opted_in
        && !quote.quoted_sensitive
}

pub fn eligible(
    status: &StatusRow,
    author: &AuthorFacts,
    quote: Option<&QuoteFacts>,
    now: DateTime<Utc>,
) -> bool {
    status.created_at.and_utc() < now
        && opted_into_trends(status, author)
        && !sensitive_content(status, author)
        && !status.reply
        && crate::app::helpers::languages_helper::valid_locale(status.language.as_deref())
        && quote.is_none_or(trendable_quote)
}

pub async fn record_used_id(
    redis: &mut ConnectionManager,
    id: i64,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    record_used_id_for(PREFIX, redis, id, at_time).await
}

pub async fn recently_used_ids(
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
) -> AppResult<Vec<i64>> {
    Ok(redis.smembers(used_key(at_time)).await?)
}

pub async fn register(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let proper = match status.reblog_of_id {
        Some(reblog_of_id) => StatusRow::find(pool, reblog_of_id).await?,
        None => status.clone(),
    };

    let author = author_facts(pool, proper.account_id).await?;
    let quote = quote_facts(pool, proper.id).await?;

    if !eligible(&proper, &author, quote.as_ref(), now) {
        return Ok(false);
    }

    record_used_id(redis, proper.id, now).await?;
    Ok(true)
}

pub async fn author_facts(pool: &PgPool, account_id: i64) -> AppResult<AuthorFacts> {
    let account = crate::models::account::find(pool, account_id).await?;
    Ok(AuthorFacts {
        discoverable: account.discoverable.unwrap_or(false),
        silenced: account.silenced_at.is_some(),
        sensitized: account.sensitized_at.is_some(),
    })
}

pub fn query() -> Query {
    Query::default()
}

pub async fn refresh(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<()> {
    let mut ids: std::collections::HashSet<i64> =
        sqlx::query_scalar("SELECT status_id FROM status_trends")
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    ids.extend(recently_used_ids(redis, at_time).await?);
    let mut ids: Vec<i64> = ids.into_iter().collect();
    ids.sort_unstable();
    for batch in ids.chunks(1_000) {
        for status in StatusRow::find_by_ids(pool, batch).await? {
            calculate_score(pool, &status, at_time, trendable_by_default, options).await?;
        }
    }
    crate::models::status_trend::StatusTrend::recalculate_ordered_rank(pool).await?;
    Ok(())
}

async fn calculate_score(
    pool: &PgPool,
    status: &StatusRow,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<()> {
    let stat = crate::models::status_stat::StatusStat::find_by_status(pool, status.id).await?;
    let observed = stat
        .map(|value| value.reblogs_count() + value.favourites_count())
        .unwrap_or(0) as f64;
    let score = base::score(1.0, observed, options.threshold);
    let author = author_facts(pool, status.account_id).await?;
    let quote = quote_facts(pool, status.id).await?;
    let decaying = if score == 0.0 || !eligible(status, &author, quote.as_ref(), at_time) {
        0.0
    } else {
        base::decayed(
            score,
            (at_time - status.created_at.and_utc()).num_milliseconds() as f64 / 1000.0,
            options.score_halflife_seconds,
        )
    };
    if decaying >= options.decay_threshold {
        let account = crate::models::account::find(pool, status.account_id).await?;
        let allowed = status
            .trendable
            .unwrap_or_else(|| account.is_trendable(trendable_by_default));
        sqlx::query(
            "INSERT INTO status_trends (status_id,account_id,score,language,allowed) \
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (status_id) DO UPDATE SET \
             account_id=EXCLUDED.account_id,score=EXCLUDED.score,language=EXCLUDED.language,allowed=EXCLUDED.allowed",
        )
        .bind(status.id)
        .bind(status.account_id)
        .bind(decaying)
        .bind(&status.language)
        .bind(allowed)
        .execute(pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM status_trends WHERE status_id=$1")
            .bind(status.id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn request_review(
    pool: &PgPool,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<Vec<StatusRow>> {
    let locales: Vec<Option<String>> =
        sqlx::query_scalar("SELECT DISTINCT language FROM status_trends")
            .fetch_all(pool)
            .await?;
    let mut statuses = Vec::new();
    for language in locales {
        let threshold: Option<f64> = sqlx::query_scalar(
            "SELECT score FROM status_trends WHERE language IS NOT DISTINCT FROM $1 \
             AND allowed=TRUE AND rank <= $2 ORDER BY rank DESC LIMIT 1",
        )
        .bind(&language)
        .bind(options.review_threshold)
        .fetch_optional(pool)
        .await?;
        let candidates = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses JOIN status_trends ON status_trends.status_id=statuses.id \
             WHERE statuses.deleted_at IS NULL \
             AND status_trends.language IS NOT DISTINCT FROM $1 AND status_trends.allowed=FALSE \
             AND status_trends.score>$2",
            crate::models::status::QUALIFIED_COLUMNS
        )))
        .bind(&language)
        .bind(threshold.unwrap_or(0.0))
        .fetch_all(pool)
        .await?;
        let account_ids: Vec<i64> = candidates.iter().map(|status| status.account_id).collect();
        let mut accounts: std::collections::HashMap<i64, crate::models::account::AccountRow> =
            crate::models::account::find_many(pool, &account_ids)
                .await?
                .into_iter()
                .map(|account| (account.id, account))
                .collect();
        for status in candidates {
            let account = accounts
                .get_mut(&status.account_id)
                .ok_or(AppError::NotFound)?;
            let trendable = status
                .trendable
                .unwrap_or_else(|| account.is_trendable(trendable_by_default));
            let requires_notification = status.trendable.is_none()
                && account.reviewed_at.is_none()
                && account.requested_review_at.is_none();
            if trendable || !requires_notification {
                continue;
            }
            sqlx::query("UPDATE accounts SET requested_review_at=$2,updated_at=$2 WHERE id=$1")
                .bind(account.id)
                .bind(at_time.naive_utc())
                .execute(pool)
                .await?;
            account.requested_review_at = Some(at_time.naive_utc());
            statuses.push(status);
        }
    }
    Ok(statuses)
}

async fn quote_facts(pool: &PgPool, status_id: i64) -> AppResult<Option<QuoteFacts>> {
    let Some(quote) = crate::models::quote::Quote::find_by_status(pool, status_id).await? else {
        return Ok(None);
    };

    let quoted = match quote.quoted_status_id {
        Some(quoted_status_id) => match StatusRow::find(pool, quoted_status_id).await {
            Ok(status) => Some(status),
            Err(AppError::NotFound) => None,
            Err(error) => return Err(error),
        },
        None => None,
    };

    let (quoted_opted_in, quoted_sensitive) = match &quoted {
        Some(quoted) => {
            let author = author_facts(pool, quoted.account_id).await?;
            (
                opted_into_trends(quoted, &author),
                sensitive_content(quoted, &author),
            )
        }
        None => (false, false),
    };

    Ok(Some(QuoteFacts {
        acceptable: quote.is_acceptable(),
        quoted_status_present: quoted.is_some(),
        quoted_opted_in,
        quoted_sensitive,
    }))
}

#[cfg(test)]
pub fn tests_status() -> StatusRow {
    StatusRow {
        id: 1,
        account_id: 2,
        application_id: None,
        conversation_id: None,
        created_at: DateTime::from_timestamp(1_700_000_000, 0)
            .expect("timestamp")
            .naive_utc(),
        deleted_at: None,
        edited_at: None,
        in_reply_to_account_id: None,
        in_reply_to_id: None,
        language: Some("en".to_owned()),
        local: Some(true),
        ordered_media_attachment_ids: None,
        poll_id: None,
        quote_approval_policy: 0,
        reblog_of_id: None,
        reply: false,
        sensitive: false,
        spoiler_text: String::new(),
        text: "hello".to_owned(),
        trendable: None,
        updated_at: DateTime::from_timestamp(1_700_000_000, 0)
            .expect("timestamp")
            .naive_utc(),
        uri: None,
        url: None,
        visibility: Visibility::Public.as_i32(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000 + seconds, 0).expect("timestamp")
    }

    fn author() -> AuthorFacts {
        AuthorFacts {
            discoverable: true,
            silenced: false,
            sensitized: false,
        }
    }

    fn status() -> StatusRow {
        StatusRow {
            id: 1,
            account_id: 2,
            application_id: None,
            conversation_id: None,
            created_at: at(0).naive_utc(),
            deleted_at: None,
            edited_at: None,
            in_reply_to_account_id: None,
            in_reply_to_id: None,
            language: Some("en".to_owned()),
            local: Some(true),
            ordered_media_attachment_ids: None,
            poll_id: None,
            quote_approval_policy: 0,
            reblog_of_id: None,
            reply: false,
            sensitive: false,
            spoiler_text: String::new(),
            text: "hello".to_owned(),
            trendable: None,
            updated_at: at(0).naive_utc(),
            uri: None,
            url: None,
            visibility: Visibility::Public.as_i32(),
        }
    }

    #[test]
    fn the_used_key_is_bucketed_by_utc_day() {
        let noon = Utc
            .with_ymd_and_hms(2025, 12, 25, 12, 30, 45)
            .single()
            .expect("timestamp");
        let midnight = Utc
            .with_ymd_and_hms(2025, 12, 25, 0, 0, 0)
            .single()
            .expect("timestamp");
        assert_eq!(
            used_key(noon),
            format!("trending_statuses:used:{}", midnight.timestamp())
        );
        assert_eq!(used_key(noon), used_key(midnight));
    }

    #[test]
    fn every_eligibility_clause_can_veto_on_its_own() {
        assert!(eligible(&status(), &author(), None, at(1)));

        assert!(
            !eligible(&status(), &author(), None, at(0)),
            "a status created exactly now is not yet in the past"
        );

        let mut unlisted = status();
        unlisted.visibility = Visibility::Unlisted.as_i32();
        assert!(!eligible(&unlisted, &author(), None, at(1)));

        let mut reply = status();
        reply.reply = true;
        assert!(!eligible(&reply, &author(), None, at(1)));

        let mut sensitive = status();
        sensitive.sensitive = true;
        assert!(!eligible(&sensitive, &author(), None, at(1)));

        let mut spoilered = status();
        spoilered.spoiler_text = "cw".to_owned();
        assert!(!eligible(&spoilered, &author(), None, at(1)));

        let mut unknown_language = status();
        unknown_language.language = Some("klingon".to_owned());
        assert!(!eligible(&unknown_language, &author(), None, at(1)));

        for veto in [
            AuthorFacts {
                discoverable: false,
                ..author()
            },
            AuthorFacts {
                silenced: true,
                ..author()
            },
            AuthorFacts {
                sensitized: true,
                ..author()
            },
        ] {
            assert!(!eligible(&status(), &veto, None, at(1)));
        }
    }

    #[test]
    fn a_quote_must_be_acceptable_and_point_at_a_trendable_status() {
        let good = QuoteFacts {
            acceptable: true,
            quoted_status_present: true,
            quoted_opted_in: true,
            quoted_sensitive: false,
        };
        assert!(eligible(&status(), &author(), Some(&good), at(1)));

        for bad in [
            QuoteFacts {
                acceptable: false,
                ..QuoteFacts {
                    acceptable: true,
                    quoted_status_present: true,
                    quoted_opted_in: true,
                    quoted_sensitive: false,
                }
            },
            QuoteFacts {
                quoted_status_present: false,
                acceptable: true,
                quoted_opted_in: true,
                quoted_sensitive: false,
            },
            QuoteFacts {
                quoted_opted_in: false,
                acceptable: true,
                quoted_status_present: true,
                quoted_sensitive: false,
            },
            QuoteFacts {
                quoted_sensitive: true,
                acceptable: true,
                quoted_status_present: true,
                quoted_opted_in: true,
            },
        ] {
            assert!(!eligible(&status(), &author(), Some(&bad), at(1)));
        }
    }
}
