use axum::http::HeaderValue;
use axum::response::Response;

pub fn deprecation_timestamp(date: chrono::NaiveDate) -> String {
    format!(
        "@{}",
        date.and_hms_opt(0, 0, 0)
            .expect("midnight is a time")
            .and_utc()
            .timestamp()
    )
}

pub fn deprecate_api(
    response: &mut Response,
    date: chrono::NaiveDate,
    sunset: Option<chrono::NaiveDate>,
) {
    tracing::Span::current().record("app.endpoint.deprecated", true);
    if let Ok(value) = HeaderValue::from_str(&deprecation_timestamp(date)) {
        response.headers_mut().insert("deprecation", value);
    }
    if let Some(sunset) = sunset {
        let midnight = sunset
            .and_hms_opt(0, 0, 0)
            .expect("midnight is a time")
            .and_utc();
        let httpdate = httpdate::fmt_http_date(std::time::SystemTime::from(midnight));
        if let Ok(value) = HeaderValue::from_str(&httpdate) {
            response.headers_mut().insert("sunset", value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timestamp_is_the_epoch_seconds_of_midnight_utc() {
        assert_eq!(
            deprecation_timestamp(chrono::NaiveDate::from_ymd_opt(2022, 3, 30).unwrap()),
            "@1648598400"
        );
    }
}
