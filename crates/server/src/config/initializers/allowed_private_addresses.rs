use super::env::{self, Env};
use crate::vendor::cidr::{Cidr, ParseError};

pub fn resolve(env: &Env) -> Result<Vec<Cidr>, ParseError> {
    split(env::fetch(env, "ALLOWED_PRIVATE_ADDRESSES", ""))
        .into_iter()
        .map(Cidr::parse)
        .collect()
}

pub fn from_process() -> Result<Vec<Cidr>, ParseError> {
    resolve(env::process())
}

fn split(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut fields = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < bytes.len() {
        let Some(length) = separator(bytes, index) else {
            index += 1;
            continue;
        };
        fields.push(&raw[start..index]);
        index += length;
        start = index;
    }

    if start < bytes.len() {
        fields.push(&raw[start..]);
    } else if start > 0 && start == bytes.len() {
        fields.push("");
    }

    while fields.last() == Some(&"") {
        fields.pop();
    }
    fields
}

fn separator(bytes: &[u8], index: usize) -> Option<usize> {
    let mut cursor = index;
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }

    if bytes.get(cursor) == Some(&b',') {
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        return Some(cursor - index);
    }

    if cursor > index {
        return Some(cursor - index);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    fn env_with(value: &str) -> Env {
        [("ALLOWED_PRIVATE_ADDRESSES".to_owned(), value.to_owned())]
            .into_iter()
            .collect()
    }

    #[test]
    fn an_unset_variable_yields_no_exceptions() {
        assert!(resolve(&Env::new()).unwrap().is_empty());
        assert!(resolve(&env_with("")).unwrap().is_empty());
    }

    #[test]
    fn commas_and_whitespace_both_separate() {
        let ranges = resolve(&env_with("10.0.0.0/8, 192.168.1.1  172.16.0.0/12")).unwrap();
        assert_eq!(ranges.len(), 3);
        assert!(ranges[0].contains("10.1.2.3".parse::<IpAddr>().unwrap()));
        assert!(ranges[1].contains("192.168.1.1".parse::<IpAddr>().unwrap()));
        assert!(ranges[2].contains("172.20.0.1".parse::<IpAddr>().unwrap()));
    }

    #[test]
    fn a_trailing_separator_adds_no_field() {
        assert_eq!(resolve(&env_with("10.0.0.0/8, ")).unwrap().len(), 1);
        assert_eq!(resolve(&env_with("10.0.0.0/8  ")).unwrap().len(), 1);
    }

    #[test]
    fn a_leading_separator_keeps_the_empty_field() {
        assert!(resolve(&env_with(" 10.0.0.0/8")).is_err());
    }

    #[test]
    fn an_unparseable_address_is_refused() {
        assert!(resolve(&env_with("not-an-address")).is_err());
    }
}
