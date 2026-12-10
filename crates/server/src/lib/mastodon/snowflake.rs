use std::future::Future;

use openssl::rand::rand_bytes;
use sqlx::{Executor, PgConnection, Postgres, Row};

pub fn id_at_seconds(seconds: i64) -> i64 {
    seconds.saturating_mul(1000).saturating_mul(1 << 16)
}

pub fn id_at_seconds_random(seconds: i64) -> i64 {
    id_at_seconds_random_parts(
        seconds,
        crate::vendor::secure_random::uniform_below(1000) as i64,
        crate::vendor::secure_random::uniform_below(1 << 16) as i64,
    )
}

pub fn id_at_seconds_random_parts(seconds: i64, ms_jitter: i64, seq: i64) -> i64 {
    seconds
        .saturating_mul(1000)
        .saturating_add(ms_jitter)
        .saturating_mul(1 << 16)
        .saturating_add(seq)
}

pub fn to_time_seconds(id: i64) -> i64 {
    (id >> 16).div_euclid(1000)
}

pub fn backdated_id(
    created_at: Option<chrono::NaiveDateTime>,
    updated_at: Option<chrono::NaiveDateTime>,
    override_timestamps: bool,
    now: chrono::NaiveDateTime,
) -> Option<i64> {
    match created_at {
        None => None,
        Some(created) if created >= now || Some(created) == updated_at || override_timestamps => {
            None
        }
        Some(created) => Some(id_at_seconds_random(created.and_utc().timestamp())),
    }
}

pub trait UniqueViolation {
    fn is_unique_violation(&self) -> bool;
}

impl UniqueViolation for sqlx::Error {
    fn is_unique_violation(&self) -> bool {
        crate::error::is_unique_violation(self)
    }
}

pub async fn insert_with_snowflake<T, E, F, Fut>(
    assigned_id: Option<i64>,
    mut insert: F,
) -> Result<T, E>
where
    E: UniqueViolation,
    F: FnMut(Option<i64>) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let Some(mut id) = assigned_id else {
        return insert(None).await;
    };

    let mut tries = 0;
    loop {
        match insert(Some(id)).await {
            Ok(value) => return Ok(value),
            Err(err) if err.is_unique_violation() => {
                if tries > 100 {
                    return Err(err);
                }
                tries += 1;
                id += crate::vendor::secure_random::uniform_below(100) as i64;
            }
            Err(err) => return Err(err),
        }
    }
}

pub async fn timestamp_id_defined<'e, E>(executor: E) -> Result<bool, sqlx::Error>
where
    E: Executor<'e, Database = Postgres>,
{
    let row = sqlx::query("SELECT EXISTS(SELECT 1 FROM pg_proc WHERE proname = 'timestamp_id')")
        .fetch_one(executor)
        .await?;
    Ok(row.get::<bool, _>(0))
}

pub async fn define_timestamp_id(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    if timestamp_id_defined(&mut *connection).await? {
        return Ok(());
    }
    reinstall_timestamp_id(connection).await
}

pub async fn reinstall_timestamp_id<'e, E>(executor: E) -> Result<(), sqlx::Error>
where
    E: Executor<'e, Database = Postgres>,
{
    executor
        .execute(sqlx::AssertSqlSafe(timestamp_id_sql(&generate_salt())))
        .await?;
    Ok(())
}

pub async fn ensure_id_sequences_exist(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let rows = sqlx::query(
        "SELECT (regexp_match(pg_get_expr(d.adbin, d.adrelid), \
                 'timestamp_id\\(''(\\w+)'''))[1] AS seq_prefix \
         FROM pg_attribute a \
         JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
         JOIN pg_class c ON c.oid = a.attrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE a.attname = 'id' AND c.relkind = 'r' AND n.nspname = 'public' \
           AND pg_get_expr(d.adbin, d.adrelid) LIKE 'timestamp_id(%'",
    )
    .fetch_all(&mut *connection)
    .await?;

    for row in rows {
        let prefix: Option<String> = row.get(0);
        let Some(prefix) = prefix else { continue };
        let sql = format!("CREATE SEQUENCE IF NOT EXISTS \"{prefix}_id_seq\"");
        connection.execute(sqlx::AssertSqlSafe(sql)).await?;
    }
    Ok(())
}

fn timestamp_id_sql(salt: &str) -> String {
    format!(
        "CREATE OR REPLACE FUNCTION timestamp_id(table_name text)\n\
         RETURNS bigint AS\n\
         $$\n\
         \x20 DECLARE\n\
         \x20   time_part bigint;\n\
         \x20   sequence_base bigint;\n\
         \x20   tail bigint;\n\
         \x20 BEGIN\n\
         \x20   time_part := (\n\
         \x20     -- Get the time in milliseconds\n\
         \x20     ((date_part('epoch', now()) * 1000))::bigint\n\
         \x20     -- And shift it over two bytes\n\
         \x20     << 16);\n\
         \n\
         \x20   sequence_base := (\n\
         \x20     'x' ||\n\
         \x20     -- Take the first two bytes (four hex characters)\n\
         \x20     substr(\n\
         \x20       -- Of the MD5 hash of the data we documented\n\
         \x20       md5(table_name || '{salt}' || time_part::text),\n\
         \x20       1, 4\n\
         \x20     )\n\
         \x20   -- And turn it into a bigint\n\
         \x20   )::bit(16)::bigint;\n\
         \n\
         \x20   -- Finally, add our sequence number to our base, and chop\n\
         \x20   -- it to the last two bytes\n\
         \x20   tail := (\n\
         \x20     (sequence_base + nextval(table_name || '_id_seq'))\n\
         \x20     & 65535);\n\
         \n\
         \x20   -- Return the time part and the sequence part. OR appears\n\
         \x20   -- faster here than addition, but they're equivalent:\n\
         \x20   -- time_part has no trailing two bytes, and tail is only\n\
         \x20   -- the last two bytes.\n\
         \x20   RETURN time_part | tail;\n\
         \x20 END\n\
         $$ LANGUAGE plpgsql VOLATILE;\n"
    )
}

fn generate_salt() -> String {
    let mut bytes = [0u8; 16];
    rand_bytes(&mut bytes).expect("openssl CSPRNG");
    crate::vendor::hex::lower(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn id_at_matches_ruby() {
        assert_eq!(id_at_seconds(0), 0);
        assert_eq!(id_at_seconds(1), 65_536_000);
        assert_eq!(id_at_seconds(1_000), 65_536_000_000);
        assert_eq!(id_at_seconds(1_700_000_000), 111_411_200_000_000_000);
        assert_eq!(id_at_seconds(-1), -65_536_000);
    }

    #[test]
    fn id_at_is_a_shift_not_a_multiply_by_a_power_of_ten() {
        for seconds in [1i64, 12_345, 1_700_000_000] {
            assert_eq!(id_at_seconds(seconds), (seconds * 1000) << 16);
        }
    }

    #[test]
    fn id_at_random_arithmetic_matches_ruby() {
        assert_eq!(id_at_seconds_random_parts(0, 0, 0), 0);
        assert_eq!(id_at_seconds_random_parts(0, 0, 1), 1);
        assert_eq!(id_at_seconds_random_parts(0, 1, 0), 65_536);
        assert_eq!(
            id_at_seconds_random_parts(1_700_000_000, 999, 65_535),
            ((1_700_000_000i64 * 1000 + 999) << 16) + 65_535
        );
        let id = id_at_seconds_random_parts(1_700_000_000, 999, 65_535);
        assert_eq!(to_time_seconds(id), 1_700_000_000);
    }

    #[test]
    fn to_time_inverts_id_at() {
        for seconds in [0i64, 1, 1_700_000_000, 4_102_444_800] {
            assert_eq!(to_time_seconds(id_at_seconds(seconds)), seconds);
        }
        let base = id_at_seconds(1_700_000_000);
        assert_eq!(to_time_seconds(base + 65_535), 1_700_000_000);
    }

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> chrono::NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap()
    }

    #[test]
    fn backdated_id_reproduces_the_around_create_branch() {
        let now = dt(2024, 1, 1, 12, 0, 0);
        let past = dt(2020, 6, 1, 0, 0, 0);
        let future = dt(2030, 1, 1, 0, 0, 0);

        assert_eq!(backdated_id(None, None, false, now), None);
        assert_eq!(backdated_id(Some(future), None, false, now), None);
        assert_eq!(backdated_id(Some(past), Some(past), false, now), None);
        assert_eq!(backdated_id(Some(past), Some(now), true, now), None);
        let id = backdated_id(Some(past), Some(now), false, now).expect("backdated");
        assert_eq!(to_time_seconds(id), past.and_utc().timestamp());
        assert_eq!(backdated_id(Some(now), Some(past), false, now), None);
    }

    #[derive(Debug)]
    struct FakeUnique;
    impl UniqueViolation for FakeUnique {
        fn is_unique_violation(&self) -> bool {
            true
        }
    }
    #[derive(Debug)]
    struct FakeOther;
    impl UniqueViolation for FakeOther {
        fn is_unique_violation(&self) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn insert_none_inserts_once_with_the_default() {
        let mut calls = Vec::new();
        let result: Result<i64, FakeUnique> = insert_with_snowflake(None, |id| {
            calls.push(id);
            async move { Ok(7) }
        })
        .await;
        assert_eq!(result.unwrap(), 7);
        assert_eq!(calls, vec![None]);
    }

    #[tokio::test]
    async fn insert_retries_on_unique_then_succeeds_with_bumped_ids() {
        let mut seen: Vec<i64> = Vec::new();
        let mut remaining_conflicts = 3;
        let result: Result<(), FakeUnique> = insert_with_snowflake(Some(1_000), |id| {
            let id = id.expect("backdated path always supplies an id");
            seen.push(id);
            let conflict = remaining_conflicts > 0;
            remaining_conflicts -= 1;
            async move {
                if conflict {
                    Err(FakeUnique)
                } else {
                    Ok(())
                }
            }
        })
        .await;
        assert!(result.is_ok());
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0], 1_000);
        for window in seen.windows(2) {
            assert!(window[1] >= window[0], "id must not decrease on retry");
        }
    }

    #[tokio::test]
    async fn insert_gives_up_after_101_retries() {
        let mut attempts = 0;
        let result: Result<(), FakeUnique> = insert_with_snowflake(Some(1), |_id| {
            attempts += 1;
            async { Err(FakeUnique) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts, 102);
    }

    #[tokio::test]
    async fn insert_propagates_a_non_unique_error_immediately() {
        let mut attempts = 0;
        let result: Result<(), FakeOther> = insert_with_snowflake(Some(1), |_id| {
            attempts += 1;
            async { Err(FakeOther) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts, 1);
    }

    #[test]
    fn timestamp_id_sql_embeds_the_salt_and_is_create_or_replace() {
        let sql = timestamp_id_sql("deadbeef");
        assert!(sql.contains("CREATE OR REPLACE FUNCTION timestamp_id(table_name text)"));
        assert!(sql.contains("md5(table_name || 'deadbeef' || time_part::text)"));
        assert!(sql.contains("LANGUAGE plpgsql VOLATILE;"));
    }

    #[test]
    fn generated_salt_is_32_hex_chars() {
        let salt = generate_salt();
        assert_eq!(salt.len(), 32);
        assert!(salt
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
