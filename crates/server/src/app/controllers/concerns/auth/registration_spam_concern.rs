use chrono::{DateTime, Utc};

use crate::support::action_dispatch::session::Session;

pub const SESSION_KEY: &str = "registration_form_time";

pub fn set_registration_form_time(session: &mut Session, now: DateTime<Utc>) {
    session.set(
        SESSION_KEY,
        serde_json::Value::String(crate::vendor::ruby_datetime::json_time(now)),
    );
}

pub fn registration_form_time(session: &Session) -> Option<DateTime<Utc>> {
    let raw = session.get_str(SESSION_KEY)?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}
