use indexmap::{IndexMap, IndexSet};
use serde_json::Value;

use crate::support::action_dispatch::session::Session;

pub const KEY: &str = "flash";
pub const ALERT: &str = "alert";
pub const NOTICE: &str = "notice";

#[derive(Debug, Clone, Default)]
pub struct FlashHash {
    flashes: IndexMap<String, Value>,
    discard: IndexSet<String>,
}

impl FlashHash {
    pub fn from_session(session: &Session) -> Self {
        let Some(Value::Object(value)) = session.get(KEY) else {
            return Self::default();
        };
        let Some(Value::Object(flashes)) = value.get("flashes") else {
            return Self::default();
        };
        let mut flashes: IndexMap<String, Value> = flashes
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if let Some(Value::Array(discard)) = value.get("discard") {
            for key in discard.iter().filter_map(Value::as_str) {
                flashes.shift_remove(key);
            }
        }
        let discard = flashes.keys().cloned().collect();
        Self { flashes, discard }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.flashes.get(key)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.flashes.get(key).and_then(Value::as_str)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.discard.shift_remove(key);
        self.flashes.insert(key.to_owned(), value);
    }

    pub fn set_now(&mut self, key: &str, value: Value) {
        self.flashes.insert(key.to_owned(), value);
        self.discard.insert(key.to_owned());
    }

    pub fn delete(&mut self, key: &str) -> Option<Value> {
        self.discard.shift_remove(key);
        self.flashes.shift_remove(key)
    }

    pub fn keys(&self) -> Vec<&str> {
        self.flashes.keys().map(String::as_str).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.flashes.is_empty()
    }

    pub fn keep(&mut self, key: Option<&str>) {
        match key {
            Some(key) => {
                self.discard.shift_remove(key);
            }
            None => self.discard.clear(),
        }
    }

    pub fn discard(&mut self, key: Option<&str>) {
        match key {
            Some(key) => {
                self.discard.insert(key.to_owned());
            }
            None => {
                self.discard = self.flashes.keys().cloned().collect();
            }
        }
    }

    pub fn sweep(&mut self) {
        for key in self.discard.iter() {
            self.flashes.shift_remove(key);
        }
        self.discard = self.flashes.keys().cloned().collect();
    }

    pub fn to_session_value(&self) -> Option<Value> {
        let kept: serde_json::Map<String, Value> = self
            .flashes
            .iter()
            .filter(|(key, _)| !self.discard.contains(*key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if kept.is_empty() {
            return None;
        }
        Some(serde_json::json!({ "discard": [], "flashes": kept }))
    }

    pub fn commit(&self, session: &mut Session) {
        if self.flashes.is_empty() && session.get(KEY).is_none() {
            return;
        }
        match self.to_session_value() {
            Some(value) => session.set(KEY, value),
            None => {
                session.delete(KEY);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.flashes
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }

    pub fn to_map(&self) -> serde_json::Map<String, Value> {
        self.flashes
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flash_survives_exactly_one_more_request() {
        let mut session = Session::default();
        let mut flash = FlashHash::default();
        flash.set(NOTICE, Value::String("saved".to_owned()));
        flash.commit(&mut session);

        let next = FlashHash::from_session(&session);
        assert_eq!(next.get_str(NOTICE), Some("saved"));
        next.commit(&mut session);
        assert_eq!(FlashHash::from_session(&session).get_str(NOTICE), None);

        let mut now = FlashHash::default();
        now.set_now(ALERT, Value::String("transient".to_owned()));
        let mut session = Session::default();
        now.commit(&mut session);
        assert_eq!(session.get(KEY), None);
    }
}
