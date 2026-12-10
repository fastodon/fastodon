#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Archetype {
    Lurker,
    Booster,
    Pollster,
    Replier,
    Oracle,
}

impl Archetype {
    pub fn name(self) -> &'static str {
        match self {
            Archetype::Lurker => "lurker",
            Archetype::Booster => "booster",
            Archetype::Pollster => "pollster",
            Archetype::Replier => "replier",
            Archetype::Oracle => "oracle",
        }
    }
}

pub const AVERAGE_PER_YEAR: i64 = 113;

pub fn archetype(standalone: i64, replies: i64, reblogs: i64, polls: i64) -> Archetype {
    if standalone + replies + reblogs < AVERAGE_PER_YEAR {
        Archetype::Lurker
    } else if reblogs > standalone * 2 {
        Archetype::Booster
    } else if (polls as f64) > (standalone as f64 * 0.1) {
        Archetype::Pollster
    } else if replies > standalone * 2 {
        Archetype::Replier
    } else {
        Archetype::Oracle
    }
}

pub fn generate(standalone: i64, replies: i64, reblogs: i64, polls: i64) -> Archetype {
    archetype(standalone, replies, reblogs, polls)
}

pub async fn generate_for_account(
    pool: &sqlx::PgPool,
    account_id: i64,
    year: i32,
) -> crate::error::AppResult<Archetype> {
    let (first_id, last_id) =
        crate::app::lib::annual_report::source::year_as_snowflake_range(year)?;

    let (standalone, replies, reblogs, polls): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
           COUNT(*) FILTER (WHERE (reply=FALSE OR in_reply_to_account_id=account_id) \
                            AND reblog_of_id IS NULL), \
           COUNT(*) FILTER (WHERE in_reply_to_id IS NOT NULL \
                            AND in_reply_to_account_id<>$1), \
           COUNT(*) FILTER (WHERE reblog_of_id IS NOT NULL), \
           COUNT(*) FILTER (WHERE poll_id IS NOT NULL) \
         FROM statuses \
         WHERE account_id=$1 AND deleted_at IS NULL AND id BETWEEN $2 AND $3",
    )
    .bind(account_id)
    .bind(first_id)
    .bind(last_id)
    .fetch_one(pool)
    .await?;

    Ok(generate(standalone, replies, reblogs, polls))
}

pub fn is_eligible() -> bool {
    true
}
