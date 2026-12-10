use serde_json::Value;

pub fn decorate_current_span(payload: &Value) {
    let Some(payload) = payload.as_object() else {
        return;
    };
    let span = tracing::Span::current();
    if let Some(id) = payload
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    {
        span.record("activitypub.activity.id", id);
    }
    if let Some(kind) = payload
        .get("type")
        .and_then(Value::as_str)
        .filter(|kind| !kind.is_empty())
    {
        span.record("activitypub.activity.type", kind);
    }
}
