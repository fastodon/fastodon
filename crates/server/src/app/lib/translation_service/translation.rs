#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Translation {
    pub text: serde_json::Value,
    pub detected_source_language: Option<serde_json::Value>,
    pub provider: serde_json::Value,
}

impl Translation {
    pub fn text(&self) -> Option<&str> {
        self.text.as_str()
    }

    pub fn detected_source_language(&self) -> Option<&str> {
        self.detected_source_language
            .as_ref()
            .and_then(serde_json::Value::as_str)
    }

    pub fn provider(&self) -> Option<&str> {
        self.provider.as_str()
    }
}
