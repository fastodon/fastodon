use chrono::{DateTime, Days, Months, NaiveDate, Utc};
use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use super::CACHE_TTL_SECONDS;
use crate::error::AppResult;

pub const FREQUENCIES: [&str; 2] = ["day", "month"];
pub const DEFAULT_FREQUENCY: &str = "day";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retention {
    pub start_at: NaiveDate,
    pub end_at: NaiveDate,
    pub frequency: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CohortDatum {
    pub date: DateTime<Utc>,
    pub rate: f64,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cohort {
    pub period: DateTime<Utc>,
    pub frequency: String,
    pub data: Vec<CohortDatum>,
}

pub fn normalize_frequency(frequency: Option<&str>) -> String {
    match frequency {
        Some(value) if FREQUENCIES.contains(&value) => value.to_owned(),
        _ => DEFAULT_FREQUENCY.to_owned(),
    }
}

pub fn sql_query_string(frequency: &str) -> String {
    format!(
        "SELECT axis.*, ( \
           WITH new_users AS ( \
             SELECT users.id FROM users \
             WHERE users.account_id >= (date_part('epoch', date_trunc('{frequency}', axis.cohort_period)::date) * 1000)::bigint << 16 \
               AND users.account_id < ((date_part('epoch', date_trunc('{frequency}', axis.cohort_period)::date + ('1 {frequency}')::interval)) * 1000)::bigint << 16 \
           ), \
           retained_users AS ( \
             SELECT users.id FROM users \
             INNER JOIN new_users on new_users.id = users.id \
             WHERE date_trunc('{frequency}', users.current_sign_in_at) >= axis.retention_period \
           ) \
           SELECT (ARRAY[count(*), (count(*))::float / (SELECT GREATEST(count(*), 1) FROM new_users)])::text AS retention_value_and_rate \
           FROM retained_users \
         ) \
         FROM ( \
           WITH cohort_periods AS ( \
             SELECT generate_series(date_trunc('{frequency}', $1::timestamp)::date, date_trunc('{frequency}', $2::timestamp)::date, ('1 {frequency}')::interval) AS cohort_period \
           ), \
           retention_periods AS ( \
             SELECT cohort_period AS retention_period FROM cohort_periods \
           ) \
           SELECT * FROM cohort_periods, retention_periods WHERE retention_period >= cohort_period \
         ) as axis"
    )
}

impl Retention {
    pub fn new(start_at: NaiveDate, end_at: NaiveDate, frequency: Option<&str>) -> Self {
        let frequency = normalize_frequency(frequency);
        let earliest = if frequency == "day" {
            end_at
                .checked_sub_days(Days::new(31))
                .unwrap_or(NaiveDate::MIN)
        } else {
            end_at
                .checked_sub_months(Months::new(12))
                .unwrap_or(NaiveDate::MIN)
        };
        Self {
            start_at: start_at.max(earliest),
            end_at,
            frequency,
        }
    }

    pub fn cache_key(&self) -> String {
        format!(
            "metrics/retention;{};{};{}",
            self.start_at, self.end_at, self.frequency
        )
    }

    pub async fn cohorts(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<Vec<Cohort>> {
        let cached =
            crate::config::cache::fetch_with_expiry(redis, &self.cache_key(), CACHE_TTL_SECONDS, {
                let pool = pool.clone();
                move || async move {
                    let cohorts = self.perform_query(&pool).await?;
                    Ok(encode(&cohorts))
                }
            })
            .await?;
        Ok(decode(&cached))
    }

    pub async fn perform_query(&self, pool: &PgPool) -> AppResult<Vec<Cohort>> {
        let rows: Vec<(DateTime<Utc>, DateTime<Utc>, String)> =
            sqlx::query_as(sqlx::AssertSqlSafe(&*sql_query_string(&self.frequency)))
                .bind(self.start_at)
                .bind(self.end_at)
                .fetch_all(pool)
                .await?;

        let mut cohorts: Vec<Cohort> = Vec::new();
        for (period, retention_period, array) in rows {
            if cohorts.last().is_none_or(|cohort| cohort.period != period) {
                cohorts.push(Cohort {
                    period,
                    frequency: self.frequency.clone(),
                    data: Vec::new(),
                });
            }
            let (value, rate) = split_value_and_rate(&array);
            cohorts
                .last_mut()
                .expect("a cohort was just pushed")
                .data
                .push(CohortDatum {
                    date: retention_period,
                    rate,
                    value,
                });
        }
        Ok(cohorts)
    }
}

pub fn split_value_and_rate(array: &str) -> (String, f64) {
    let trimmed: String = array.chars().filter(|c| *c != '{' && *c != '}').collect();
    let mut parts = trimmed.splitn(2, ',');
    let value = parts.next().unwrap_or_default().to_owned();
    let rate = parts
        .next()
        .map(crate::vendor::ruby_coerce::to_f)
        .unwrap_or_default();
    (value, rate)
}

fn encode(cohorts: &[Cohort]) -> Value {
    Value::Array(
        cohorts
            .iter()
            .map(|cohort| {
                json!({
                    "period": cohort.period.timestamp(),
                    "frequency": cohort.frequency,
                    "data": cohort
                        .data
                        .iter()
                        .map(|datum| json!({
                            "date": datum.date.timestamp(),
                            "rate": datum.rate,
                            "value": datum.value,
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn decode(value: &Value) -> Vec<Cohort> {
    value
        .as_array()
        .map(|cohorts| {
            cohorts
                .iter()
                .filter_map(|cohort| {
                    Some(Cohort {
                        period: DateTime::from_timestamp(cohort["period"].as_i64()?, 0)?,
                        frequency: cohort["frequency"].as_str()?.to_owned(),
                        data: cohort["data"]
                            .as_array()?
                            .iter()
                            .filter_map(|datum| {
                                Some(CohortDatum {
                                    date: DateTime::from_timestamp(datum["date"].as_i64()?, 0)?,
                                    rate: datum["rate"].as_f64()?,
                                    value: datum["value"].as_str()?.to_owned(),
                                })
                            })
                            .collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        value.parse().expect("a date")
    }

    #[test]
    fn the_frequency_falls_back_to_day() {
        assert_eq!(normalize_frequency(Some("month")), "month");
        assert_eq!(normalize_frequency(Some("day")), "day");
        assert_eq!(normalize_frequency(Some("week")), "day");
        assert_eq!(normalize_frequency(None), "day");
    }

    #[test]
    fn the_cache_key_joins_dates_and_frequency() {
        let retention = Retention::new(date("2026-07-20"), date("2026-07-30"), Some("day"));
        assert_eq!(
            retention.cache_key(),
            "metrics/retention;2026-07-20;2026-07-30;day"
        );
    }

    #[test]
    fn the_frequency_is_interpolated_into_every_date_trunc() {
        let sql = sql_query_string("month");
        assert_eq!(sql.matches("date_trunc('month'").count(), 5);
        assert!(sql.contains("('1 month')::interval"));
        assert!(!sql.contains("':frequency'"));
    }

    #[test]
    fn the_postgres_array_splits_into_a_value_and_a_rate() {
        assert_eq!(split_value_and_rate("{0,0}"), ("0".to_owned(), 0.0));
        assert_eq!(split_value_and_rate("{3,0.75}"), ("3".to_owned(), 0.75));
        assert_eq!(split_value_and_rate("{12,1}"), ("12".to_owned(), 1.0));
    }

    #[test]
    fn cohorts_round_trip_through_the_cache_encoding() {
        let cohorts = vec![Cohort {
            period: DateTime::from_timestamp(1_753_920_000, 0).unwrap(),
            frequency: "day".to_owned(),
            data: vec![CohortDatum {
                date: DateTime::from_timestamp(1_753_920_000, 0).unwrap(),
                rate: 0.5,
                value: "2".to_owned(),
            }],
        }];
        assert_eq!(decode(&encode(&cohorts)), cohorts);
    }
}
