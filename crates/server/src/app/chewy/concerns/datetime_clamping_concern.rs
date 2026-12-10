use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

pub fn minimum() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(0, 1, 1)
        .unwrap()
        .and_time(NaiveTime::MIN)
}

pub fn maximum() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(9999, 12, 31)
        .unwrap()
        .and_hms_opt(23, 59, 59)
        .unwrap()
}

pub fn clamp_date(datetime: NaiveDateTime) -> NaiveDateTime {
    datetime.clamp(minimum(), maximum())
}

pub fn iso8601(datetime: NaiveDateTime) -> String {
    clamp_date(datetime)
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string()
}

pub fn json_time(datetime: NaiveDateTime) -> String {
    clamp_date(datetime)
        .format("%Y-%m-%dT%H:%M:%S.000Z")
        .to_string()
}
