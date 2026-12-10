use chrono::{DateTime, SecondsFormat, Utc};

use crate::app::serializers::ap_serializer::Doc;

#[derive(Debug, Clone)]
pub struct EventPresenter {
    pub kind: String,
    pub created_at: DateTime<Utc>,
    pub object: Option<Doc>,
}

impl EventPresenter {
    pub fn new(kind: impl Into<String>, object: Option<Doc>) -> Self {
        Self {
            kind: kind.into(),
            created_at: Utc::now(),
            object,
        }
    }

    pub fn doc(&self) -> Doc {
        crate::app::serializers::rest_serializer::admin_webhook_event(
            &self.kind,
            &self.created_at.to_rfc3339_opts(SecondsFormat::Millis, true),
            self.object.clone(),
        )
    }

    pub fn body(&self) -> String {
        crate::app::serializers::ap_serializer::render_rest(&self.doc()).to_string()
    }
}
