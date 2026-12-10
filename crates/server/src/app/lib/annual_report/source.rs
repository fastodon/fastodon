use chrono::{TimeZone, Utc};

use crate::error::{AppError, AppResult};

pub fn year_as_snowflake_range(year: i32) -> AppResult<(i64, i64)> {
    let invalid = || AppError::Validation("Year is invalid".to_owned());

    let next_year = year.checked_add(1).ok_or_else(invalid)?;
    let start = Utc
        .with_ymd_and_hms(year, 1, 1, 0, 0, 0)
        .single()
        .ok_or_else(invalid)?;
    let next_start = Utc
        .with_ymd_and_hms(next_year, 1, 1, 0, 0, 0)
        .single()
        .ok_or_else(invalid)?;

    let first = crate::support::snowflake::id_at_seconds(start.timestamp());
    let last = crate::support::snowflake::id_at_seconds(next_start.timestamp())
        .checked_sub(1)
        .ok_or_else(invalid)?;

    Ok((first, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_starts_at_the_first_id_of_the_year() {
        let (first, _) = year_as_snowflake_range(2024).unwrap();
        let start = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).single().unwrap();
        assert_eq!(
            first,
            crate::support::snowflake::id_at_seconds(start.timestamp())
        );
        assert_eq!(
            crate::support::snowflake::to_time_seconds(first),
            start.timestamp()
        );
    }

    #[test]
    fn the_range_ends_one_id_below_the_next_year() {
        let (_, last) = year_as_snowflake_range(2024).unwrap();
        let next = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0).single().unwrap();
        let boundary = crate::support::snowflake::id_at_seconds(next.timestamp());
        assert_eq!(last, boundary - 1);
        assert!(last < boundary);
        assert_eq!(
            year_as_snowflake_range(2025).unwrap().0,
            boundary,
            "consecutive years must tile without a gap or an overlap"
        );
    }

    #[test]
    fn every_id_of_the_final_millisecond_is_inside_the_range() {
        let (_, last) = year_as_snowflake_range(2024).unwrap();
        let final_millisecond_start = (last >> 16) << 16;
        assert!(final_millisecond_start <= last);
        assert_eq!(last - final_millisecond_start, 0xFFFF);
    }

    #[test]
    fn a_year_at_the_edge_of_the_calendar_is_refused_rather_than_wrapping() {
        assert!(year_as_snowflake_range(i32::MAX).is_err());
        assert!(year_as_snowflake_range(2024).is_ok());
    }
}
