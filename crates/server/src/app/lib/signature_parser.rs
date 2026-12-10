use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsingError {
    Malformed,
    DuplicateKey(String),
}

impl std::fmt::Display for ParsingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed => f.write_str("Error parsing signature"),
            Self::DuplicateKey(_) => f.write_str("Error parsing signature with duplicate keys"),
        }
    }
}

impl std::error::Error for ParsingError {}

fn param_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        const TOKEN: &str = r"[0-9a-zA-Z!#$%&'*+.^_`|~-]+";
        const QUOTED_STRING: &str = r#""([^\\"]|(\\.))*""#;
        Regex::new(&format!(
            r#"^(?<key>{TOKEN})\s*=\s*((?<value>{TOKEN})|(?<quoted_value>{QUOTED_STRING}))"#
        ))
        .expect("param regex is valid")
    })
}

fn separator_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*,\s*").expect("separator regex is valid"))
}

pub fn parse(raw_signature: &str) -> Result<BTreeMap<String, String>, ParsingError> {
    let mut rest = raw_signature
        .strip_prefix("Signature ")
        .unwrap_or(raw_signature);

    let mut params: BTreeMap<String, String> = BTreeMap::new();

    while let Some(captures) = param_regex().captures(rest) {
        let matched = captures.get(0).expect("group 0 always matches");
        let key = captures["key"].to_string();

        if params.contains_key(&key) {
            return Err(ParsingError::DuplicateKey(key));
        }

        let value = match captures.name("value") {
            Some(value) => value.as_str().to_string(),
            None => {
                let quoted = &captures["quoted_value"];
                quoted[1..quoted.len() - 1].to_string()
            }
        };

        params.insert(key, value);

        rest = &rest[matched.end()..];

        rest = rest.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
        if rest.is_empty() {
            return Ok(params);
        }

        match separator_regex().find(rest) {
            Some(separator) => rest = &rest[separator.end()..],
            None => return Err(ParsingError::Malformed),
        }
    }

    Err(ParsingError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(header: &str) -> BTreeMap<String, String> {
        parse(header).expect("header parses")
    }

    #[test]
    fn rspec_parity_conforming_header() {
        let header = r#"keyId = "https://remote.domain/users/bob#main-key,",algorithm=  rsa-sha256 ,  headers="host date digest (request-target)",signature="gmhMjgMROGElJU3fpehV2acD5kMHeELi8EFP2UPHOdQ54H0r55AxIpji+J3lPe+N2qSb/4H1KXIh6f0lRu8TGSsu12OQmg5hiO8VA9flcA/mh9Lpk+qwlQZIPRqKP9xUEfqD+Z7ti5wPzDKrWAUK/7FIqWgcT/mlqB1R1MGkpMFc/q4CIs2OSNiWgA4K+Kp21oQxzC2kUuYob04gAZ7cyE/FTia5t08uv6lVYFdRsn4XNPn1MsHgFBwBMRG79ng3SyhoG4PrqBEi5q2IdLq3zfre/M6He3wlCpyO2VJNdGVoTIzeZ0Zz8jUscPV3XtWUchpGclLGSaKaq/JyNZeiYQ==""#;

        let params = parsed(header);
        assert_eq!(
            params.get("keyId").map(String::as_str),
            Some("https://remote.domain/users/bob#main-key,")
        );
        assert_eq!(
            params.get("algorithm").map(String::as_str),
            Some("rsa-sha256")
        );
        assert_eq!(
            params.get("headers").map(String::as_str),
            Some("host date digest (request-target)")
        );
        assert!(params["signature"].ends_with("NZeiYQ=="));
        assert_eq!(params.len(), 4);
    }

    #[test]
    fn rspec_parity_malformed_header() {
        assert_eq!(
            parse("hello this is malformed!"),
            Err(ParsingError::Malformed)
        );
    }

    #[test]
    fn strips_the_node_http_signature_prefix() {
        assert_eq!(parsed(r#"Signature keyId="x""#)["keyId"], "x");
        assert_eq!(parsed(r#"keyId="Signature x""#)["keyId"], "Signature x");
    }

    #[test]
    fn accepts_both_quoted_and_bare_values() {
        let params = parsed(r#"a=bare,b="quoted""#);
        assert_eq!(params["a"], "bare");
        assert_eq!(params["b"], "quoted");
    }

    #[test]
    fn tolerates_uneven_whitespace() {
        let params = parsed(r#"a  =  1 ,   b="2"  "#);
        assert_eq!(params["a"], "1");
        assert_eq!(params["b"], "2");
    }

    #[test]
    fn quoted_values_may_contain_commas_and_escapes() {
        assert_eq!(parsed(r#"a="x,y""#)["a"], "x,y");
        assert_eq!(parsed(r#"a="x\"y""#)["a"], r#"x\"y"#);
    }

    #[test]
    fn rejects_structurally_broken_headers() {
        for header in [
            "",
            "   ",
            "a",
            "a=",
            "=1",
            r#"a="unterminated"#,
            r#"a="1","#,
            r#"a="1" b="2""#,
            r#",a="1""#,
        ] {
            assert_eq!(
                parse(header),
                Err(ParsingError::Malformed),
                "expected {header:?} to be rejected"
            );
        }
    }

    #[test]
    fn duplicate_keys_are_a_parsing_error_unlike_upstream() {
        assert_eq!(
            parse(r#"keyId="a",keyId="b""#),
            Err(ParsingError::DuplicateKey("keyId".to_string()))
        );
        assert_eq!(
            parse("algorithm=rsa,algorithm=hs2019"),
            Err(ParsingError::DuplicateKey("algorithm".to_string()))
        );
        assert!(parse(r#"a="1",b="2",a="3""#).is_err());
    }
}
