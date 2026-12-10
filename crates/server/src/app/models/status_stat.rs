use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::{Counter, CounterUpdate};

pub const MAX_UNTRUSTED_COUNT: i64 = 100_000_000;

pub const COLUMNS: &str = "id, status_id, replies_count, reblogs_count, favourites_count, \
                           quotes_count, untrusted_favourites_count, untrusted_reblogs_count, \
                           created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct StatusStat {
    pub id: i64,
    pub status_id: i64,
    pub replies_count: i64,
    pub reblogs_count: i64,
    pub favourites_count: i64,
    pub quotes_count: i64,
    pub untrusted_favourites_count: Option<i64>,
    pub untrusted_reblogs_count: Option<i64>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn clamp_untrusted_count(value: Option<i64>) -> Option<i64> {
    value.map(|value| value.clamp(0, MAX_UNTRUSTED_COUNT))
}

impl StatusStat {
    pub fn replies_count(&self) -> i64 {
        self.replies_count.max(0)
    }

    pub fn reblogs_count(&self) -> i64 {
        self.reblogs_count.max(0)
    }

    pub fn favourites_count(&self) -> i64 {
        self.favourites_count.max(0)
    }

    pub fn quotes_count(&self) -> i64 {
        self.quotes_count.max(0)
    }

    pub fn counters(&self) -> crate::models::status::StatusStat {
        crate::models::status::StatusStat {
            replies_count: self.replies_count,
            reblogs_count: self.reblogs_count,
            favourites_count: self.favourites_count,
            quotes_count: self.quotes_count,
            untrusted_reblogs_count: self.untrusted_reblogs_count,
            untrusted_favourites_count: self.untrusted_favourites_count,
        }
    }

    pub async fn find_by_status(pool: &PgPool, status_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM status_stats WHERE status_id = $1"
        )))
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    pub replies_count: Option<i64>,
    pub reblogs_count: Option<i64>,
    pub favourites_count: Option<i64>,
    pub quotes_count: Option<i64>,
    pub untrusted_favourites_count: Option<i64>,
    pub untrusted_reblogs_count: Option<i64>,
}

impl Changes {
    pub fn from_counter_update(update: CounterUpdate) -> Self {
        let mut changes = Self::default();

        match update.counter {
            Counter::Replies => changes.replies_count = Some(update.value),
            Counter::Reblogs => changes.reblogs_count = Some(update.value),
            Counter::Favourites => changes.favourites_count = Some(update.value),
            Counter::Quotes => changes.quotes_count = Some(update.value),
        }

        if let Some(untrusted) = update.untrusted {
            match update.counter {
                Counter::Favourites => changes.untrusted_favourites_count = Some(untrusted),
                Counter::Reblogs => changes.untrusted_reblogs_count = Some(untrusted),
                Counter::Replies | Counter::Quotes => {}
            }
        }

        changes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Attributes {
    replies_count: i64,
    reblogs_count: i64,
    favourites_count: i64,
    quotes_count: i64,
    untrusted_favourites_count: Option<i64>,
    untrusted_reblogs_count: Option<i64>,
}

impl Attributes {
    fn built() -> Self {
        Self {
            replies_count: 0,
            reblogs_count: 0,
            favourites_count: 0,
            quotes_count: 0,
            untrusted_favourites_count: None,
            untrusted_reblogs_count: None,
        }
    }

    fn of(row: &StatusStat) -> Self {
        Self {
            replies_count: row.replies_count,
            reblogs_count: row.reblogs_count,
            favourites_count: row.favourites_count,
            quotes_count: row.quotes_count,
            untrusted_favourites_count: row.untrusted_favourites_count,
            untrusted_reblogs_count: row.untrusted_reblogs_count,
        }
    }

    fn merge(mut self, changes: Changes) -> Self {
        if let Some(value) = changes.replies_count {
            self.replies_count = value;
        }
        if let Some(value) = changes.reblogs_count {
            self.reblogs_count = value;
        }
        if let Some(value) = changes.favourites_count {
            self.favourites_count = value;
        }
        if let Some(value) = changes.quotes_count {
            self.quotes_count = value;
        }
        if let Some(value) = changes.untrusted_favourites_count {
            self.untrusted_favourites_count = Some(value);
        }
        if let Some(value) = changes.untrusted_reblogs_count {
            self.untrusted_reblogs_count = Some(value);
        }
        self
    }

    fn clamped(mut self) -> Self {
        self.untrusted_favourites_count = clamp_untrusted_count(self.untrusted_favourites_count);
        self.untrusted_reblogs_count = clamp_untrusted_count(self.untrusted_reblogs_count);
        self
    }
}

pub async fn update_status_stat(
    pool: &PgPool,
    status_id: i64,
    changes: Changes,
) -> AppResult<StatusStat> {
    write(pool, status_id, |_| changes).await
}

pub async fn increment_count(
    pool: &PgPool,
    status_id: i64,
    status_local: bool,
    counter: Counter,
) -> AppResult<StatusStat> {
    write(pool, status_id, |current| {
        Changes::from_counter_update(current.increment(counter, status_local))
    })
    .await
}

pub async fn decrement_count(
    pool: &PgPool,
    status_id: i64,
    status_local: bool,
    counter: Counter,
) -> AppResult<StatusStat> {
    write(pool, status_id, |current| {
        Changes::from_counter_update(current.decrement(counter, status_local))
    })
    .await
}

async fn write<F>(pool: &PgPool, status_id: i64, changes_for: F) -> AppResult<StatusStat>
where
    F: FnOnce(&crate::models::status::StatusStat) -> Changes,
{
    let mut transaction = pool.begin().await?;

    let existing = sqlx::query_as::<_, StatusStat>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM status_stats WHERE status_id = $1 FOR UPDATE"
    )))
    .bind(status_id)
    .fetch_optional(&mut *transaction)
    .await?;

    let current = existing
        .as_ref()
        .map_or_else(crate::models::status::StatusStat::default, |row| {
            row.counters()
        });
    let changes = changes_for(&current);

    let row = match existing {
        Some(row) => {
            let before = Attributes::of(&row);
            let next = before.merge(changes).clamped();
            if next == before {
                row
            } else {
                sqlx::query_as::<_, StatusStat>(sqlx::AssertSqlSafe(format!(
                    "UPDATE status_stats SET replies_count = $2, reblogs_count = $3, \
                     favourites_count = $4, quotes_count = $5, \
                     untrusted_favourites_count = $6, untrusted_reblogs_count = $7, \
                     updated_at = (now() AT TIME ZONE 'UTC') \
                     WHERE id = $1 RETURNING {COLUMNS}"
                )))
                .bind(row.id)
                .bind(next.replies_count)
                .bind(next.reblogs_count)
                .bind(next.favourites_count)
                .bind(next.quotes_count)
                .bind(next.untrusted_favourites_count)
                .bind(next.untrusted_reblogs_count)
                .fetch_one(&mut *transaction)
                .await?
            }
        }
        None => {
            let next = Attributes::built().merge(changes).clamped();
            sqlx::query_as::<_, StatusStat>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO status_stats (status_id, replies_count, reblogs_count, \
                 favourites_count, quotes_count, untrusted_favourites_count, \
                 untrusted_reblogs_count, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC')) RETURNING {COLUMNS}"
            )))
            .bind(status_id)
            .bind(next.replies_count)
            .bind(next.reblogs_count)
            .bind(next.favourites_count)
            .bind(next.quotes_count)
            .bind(next.untrusted_favourites_count)
            .bind(next.untrusted_reblogs_count)
            .fetch_one(&mut *transaction)
            .await?
        }
    };

    transaction.commit().await?;
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(untrusted_favourites: Option<i64>, favourites: i64) -> StatusStat {
        StatusStat {
            id: 1,
            status_id: 2,
            replies_count: 0,
            reblogs_count: 0,
            favourites_count: favourites,
            quotes_count: 0,
            untrusted_favourites_count: untrusted_favourites,
            untrusted_reblogs_count: None,
            created_at: NaiveDateTime::default(),
            updated_at: NaiveDateTime::default(),
        }
    }

    #[test]
    fn nil_untrusted_counts_stay_nil_and_present_ones_clamp() {
        assert_eq!(clamp_untrusted_count(None), None);
        assert_eq!(clamp_untrusted_count(Some(-1)), Some(0));
        assert_eq!(clamp_untrusted_count(Some(0)), Some(0));
        assert_eq!(clamp_untrusted_count(Some(5)), Some(5));
        assert_eq!(
            clamp_untrusted_count(Some(MAX_UNTRUSTED_COUNT)),
            Some(MAX_UNTRUSTED_COUNT)
        );
        assert_eq!(
            clamp_untrusted_count(Some(MAX_UNTRUSTED_COUNT + 1)),
            Some(MAX_UNTRUSTED_COUNT)
        );
    }

    #[test]
    fn the_readers_clamp_at_zero_but_the_columns_do_not() {
        let mut record = row(None, -3);
        record.replies_count = -1;
        record.reblogs_count = -2;
        record.quotes_count = -4;

        assert_eq!(record.favourites_count, -3);
        assert_eq!(record.favourites_count(), 0);
        assert_eq!(record.replies_count(), 0);
        assert_eq!(record.reblogs_count(), 0);
        assert_eq!(record.quotes_count(), 0);
    }

    #[test]
    fn a_counter_update_only_touches_its_own_columns() {
        let changes = Changes::from_counter_update(CounterUpdate {
            counter: Counter::Favourites,
            value: 7,
            untrusted: Some(9),
        });
        assert_eq!(changes.favourites_count, Some(7));
        assert_eq!(changes.untrusted_favourites_count, Some(9));
        assert_eq!(changes.reblogs_count, None);
        assert_eq!(changes.untrusted_reblogs_count, None);
        assert_eq!(changes.replies_count, None);
        assert_eq!(changes.quotes_count, None);

        let replies = Changes::from_counter_update(CounterUpdate {
            counter: Counter::Replies,
            value: 3,
            untrusted: None,
        });
        assert_eq!(replies.replies_count, Some(3));
        assert_eq!(replies.untrusted_favourites_count, None);
        assert_eq!(replies.untrusted_reblogs_count, None);
    }

    #[test]
    fn merging_leaves_untouched_attributes_alone_and_clamps_on_save() {
        let record = row(Some(MAX_UNTRUSTED_COUNT + 10), 4);
        let next = Attributes::of(&record)
            .merge(Changes {
                favourites_count: Some(5),
                ..Changes::default()
            })
            .clamped();

        assert_eq!(next.favourites_count, 5);
        assert_eq!(next.replies_count, 0);
        assert_eq!(
            next.untrusted_favourites_count,
            Some(MAX_UNTRUSTED_COUNT),
            "clamp_untrusted_counts runs on every save, not only on the changed column"
        );
    }

    #[test]
    fn a_built_record_starts_at_zero_with_nil_untrusted_counts() {
        let next = Attributes::built().merge(Changes::default()).clamped();
        assert_eq!(next.replies_count, 0);
        assert_eq!(next.reblogs_count, 0);
        assert_eq!(next.favourites_count, 0);
        assert_eq!(next.quotes_count, 0);
        assert_eq!(next.untrusted_favourites_count, None);
        assert_eq!(next.untrusted_reblogs_count, None);
    }
}
