use crate::error::AppError;

pub const GUARDED_SOURCE: &str = "SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,COALESCE($19,(now() AT TIME ZONE 'UTC')),(now() AT TIME ZONE 'UTC') FROM statuses AS reblogged WHERE reblogged.id=$9 AND reblogged.deleted_at IS NULL";

pub const VALUES_SOURCE: &str = "VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,COALESCE($19,(now() AT TIME ZONE 'UTC')),(now() AT TIME ZONE 'UTC'))";

pub const GUARDED_SOURCE_WITH_ID: &str = "SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,COALESCE($19,(now() AT TIME ZONE 'UTC')),(now() AT TIME ZONE 'UTC'),$20 FROM statuses AS reblogged WHERE reblogged.id=$9 AND reblogged.deleted_at IS NULL";

pub const VALUES_SOURCE_WITH_ID: &str = "VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,COALESCE($19,(now() AT TIME ZONE 'UTC')),(now() AT TIME ZONE 'UTC'),$20)";

pub fn source(reblog_of_id: Option<i64>) -> &'static str {
    if reblog_of_id.is_some() {
        GUARDED_SOURCE
    } else {
        VALUES_SOURCE
    }
}

pub fn source_with_id(reblog_of_id: Option<i64>, assigned_id: Option<i64>) -> &'static str {
    match (reblog_of_id.is_some(), assigned_id.is_some()) {
        (true, true) => GUARDED_SOURCE_WITH_ID,
        (true, false) => GUARDED_SOURCE,
        (false, true) => VALUES_SOURCE_WITH_ID,
        (false, false) => VALUES_SOURCE,
    }
}

pub fn missing_reblog_error(reblog_of_id: i64) -> AppError {
    AppError::Internal(format!(
        "(reblog_of_id)=({reblog_of_id}) is not present in table \"statuses\""
    ))
}
