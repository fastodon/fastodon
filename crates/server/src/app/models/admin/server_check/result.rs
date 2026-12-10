//! `Admin::ServerCheck::Result`: what a runner found.

use serde_json::{Map, Value};

use crate::models::admin_server_check::{Severity, Status};

#[derive(Debug, Clone, PartialEq)]
pub struct CheckResult {
    pub status: Status,
    pub data: Map<String, Value>,
    pub severity: Severity,
}

impl CheckResult {
    /// `Result.new(status:, data: {}, severity: :critical)`.
    pub fn new(status: Status) -> Self {
        Self {
            status,
            data: Map::new(),
            severity: Severity::Critical,
        }
    }

    pub fn ok() -> Self {
        Self::new(Status::Ok)
    }

    pub fn pending() -> Self {
        Self::new(Status::Pending)
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(Status::Error).data([("error", Value::String(message.into()))])
    }

    pub fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn data<'a>(mut self, pairs: impl IntoIterator<Item = (&'a str, Value)>) -> Self {
        for (key, value) in pairs {
            self.data.insert(key.to_owned(), value);
        }
        self
    }

    pub fn is_ok(&self) -> bool {
        self.status == Status::Ok
    }

    pub fn is_pending(&self) -> bool {
        self.status == Status::Pending
    }

    pub fn is_error(&self) -> bool {
        self.status == Status::Error
    }
}
