use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Env(HashMap<String, String>);

impl Env {
    pub fn from_process() -> Self {
        Self(std::env::vars().collect())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn nullish_or<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        self.get(key).unwrap_or(fallback)
    }

    pub fn falsy_or<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str {
        match self.get(key) {
            Some(value) if !value.is_empty() => value,
            _ => fallback,
        }
    }

    pub fn set_if_absent(&mut self, key: String, value: String) {
        self.0.entry(key).or_insert(value);
    }

    pub fn has_non_empty(&self, key: &str) -> bool {
        matches!(self.get(key), Some(value) if !value.is_empty())
    }
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for Env {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        Self(
            iter.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        [("SET", "value"), ("EMPTY", "")].into_iter().collect()
    }

    #[test]
    fn nullish_keeps_empty_string() {
        assert_eq!(env().nullish_or("SET", "fallback"), "value");
        assert_eq!(env().nullish_or("EMPTY", "fallback"), "");
        assert_eq!(env().nullish_or("UNSET", "fallback"), "fallback");
    }

    #[test]
    fn falsy_replaces_empty_string() {
        assert_eq!(env().falsy_or("SET", "fallback"), "value");
        assert_eq!(env().falsy_or("EMPTY", "fallback"), "fallback");
        assert_eq!(env().falsy_or("UNSET", "fallback"), "fallback");
    }

    #[test]
    fn has_non_empty_rejects_empty_string() {
        assert!(env().has_non_empty("SET"));
        assert!(!env().has_non_empty("EMPTY"));
        assert!(!env().has_non_empty("UNSET"));
    }
}
