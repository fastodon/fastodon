use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer};
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::marker::{Marker, StaleError, TimelineAction, TIMELINES};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/markers", get(index).post(create))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:statuses"])?;

    let timelines = parse_timeline_param(raw.as_deref());
    let markers = Marker::for_user_and_timelines(state.writing(), user.user_id, &timelines).await?;
    let pairs: Vec<(String, Marker)> = markers
        .into_iter()
        .map(|marker| (marker.timeline.clone(), marker))
        .collect();

    Ok(Json(serialize_map(&pairs)))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:statuses"])?;
    let body = Value::Object(
        crate::vendor::action_controller::Parameters::from_request(request)
            .await?
            .value,
    );

    let mut requested: Vec<(String, TimelineAction)> = Vec::new();
    for timeline in TIMELINES {
        if let Some(action) = timeline_action(&body, timeline)? {
            requested.push((timeline.to_owned(), action));
        }
    }

    match Marker::create_or_update(state.writing(), user.user_id, &requested).await? {
        Ok(markers) => Ok(Json(serialize_map(&markers)).into_response()),
        Err(StaleError) => Ok((
            StatusCode::CONFLICT,
            Json(json!({ "error": "Conflict during update, please try again" })),
        )
            .into_response()),
    }
}

fn parse_timeline_param(raw: Option<&str>) -> Vec<String> {
    let mut array_values: Vec<String> = Vec::new();
    let mut scalar_value: Option<String> = None;

    for pair in raw
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
    {
        let mut parts = pair.splitn(2, '=');
        let key = crate::vendor::rack::unescape(parts.next().unwrap_or_default());
        let value = crate::vendor::rack::unescape(parts.next().unwrap_or_default());

        if key == "timeline[]" {
            array_values.push(value);
        } else if key == "timeline" {
            scalar_value = Some(value);
        }
    }

    if !array_values.is_empty() {
        array_values
    } else {
        scalar_value.into_iter().collect()
    }
}

fn timeline_action(body: &Value, key: &str) -> AppResult<Option<TimelineAction>> {
    let Some(Value::Object(fields)) = body.get(key) else {
        return Ok(None);
    };

    match fields.get("last_read_id") {
        None => Ok(Some(TimelineAction::NoOp)),
        Some(value) => match cast_last_read_id(value) {
            Some(id) => Ok(Some(TimelineAction::Set(id))),
            None => Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    "marker",
                    "last_read_id",
                    "blank",
                ),
            ])),
        },
    }
}

fn cast_last_read_id(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(true) => Some(1),
        Value::Bool(false) => Some(0),
        Value::Null => Some(0),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float.trunc() as i64)),
        Value::String(text) => {
            if text.trim().is_empty() {
                None
            } else {
                Some(crate::vendor::ruby_coerce::to_i(text))
            }
        }
        Value::Object(_) | Value::Array(_) => None,
    }
}

fn serialize(marker: &Marker) -> Value {
    let dto = rest_serializer::Marker {
        last_read_id: Some(marker.last_read_id),
        version: i64::from(marker.lock_version),
        updated_at: Some(marker.updated_at.and_utc()),
    };
    ap_serializer::render_rest(&rest_serializer::marker(&dto))
}

fn serialize_map(markers: &[(String, Marker)]) -> Value {
    let mut map = serde_json::Map::with_capacity(markers.len());
    for (timeline, marker) in markers {
        map.insert(timeline.clone(), serialize(marker));
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bracketed_timeline_array() {
        let timelines =
            parse_timeline_param(Some("timeline%5B%5D=home&timeline%5B%5D=notifications"));
        assert_eq!(
            timelines,
            vec!["home".to_owned(), "notifications".to_owned()]
        );
    }

    #[test]
    fn parses_literal_brackets() {
        let timelines = parse_timeline_param(Some("timeline[]=home&timeline[]=notifications"));
        assert_eq!(
            timelines,
            vec!["home".to_owned(), "notifications".to_owned()]
        );
    }

    #[test]
    fn bare_scalar_wraps_to_one_element() {
        let timelines = parse_timeline_param(Some("timeline=home"));
        assert_eq!(timelines, vec!["home".to_owned()]);
    }

    #[test]
    fn repeated_bare_scalar_last_one_wins() {
        let timelines = parse_timeline_param(Some("timeline=home&timeline=notifications"));
        assert_eq!(timelines, vec!["notifications".to_owned()]);
    }

    #[test]
    fn absent_param_is_empty() {
        assert!(parse_timeline_param(None).is_empty());
    }

    #[test]
    fn cast_blank_string_is_none() {
        assert_eq!(cast_last_read_id(&Value::String("   ".to_owned())), None);
    }

    #[test]
    fn cast_garbage_string_is_zero_like_ruby_to_i() {
        assert_eq!(cast_last_read_id(&Value::String("abc".to_owned())), Some(0));
        assert_eq!(
            cast_last_read_id(&Value::String("123abc".to_owned())),
            Some(123)
        );
    }

    #[test]
    fn cast_null_is_zero() {
        assert_eq!(cast_last_read_id(&Value::Null), Some(0));
    }

    #[test]
    fn cast_numeric_string_round_trips() {
        assert_eq!(
            cast_last_read_id(&Value::String("123456".to_owned())),
            Some(123_456)
        );
    }

    #[test]
    fn timeline_action_ignores_unknown_and_non_object_values() {
        let body = json!({ "home": "not-an-object", "bogus": { "last_read_id": "1" } });
        assert!(timeline_action(&body, "home").unwrap().is_none());
        assert!(timeline_action(&body, "notifications").unwrap().is_none());
    }

    #[test]
    fn timeline_action_noop_without_last_read_id() {
        let body = json!({ "home": {} });
        assert!(matches!(
            timeline_action(&body, "home").unwrap(),
            Some(TimelineAction::NoOp)
        ));
    }

    #[test]
    fn timeline_action_set_with_last_read_id() {
        let body = json!({ "home": { "last_read_id": "42" } });
        assert!(matches!(
            timeline_action(&body, "home").unwrap(),
            Some(TimelineAction::Set(42))
        ));
    }

    #[test]
    fn timeline_action_blank_last_read_id_is_validation_error() {
        let body = json!({ "home": { "last_read_id": "" } });
        assert!(timeline_action(&body, "home").is_err());
    }
}
