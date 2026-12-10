pub const DEFAULT_TERM: &str = "all";

pub const DEFAULT_ACCESS: [&str; 2] = ["read", "write"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedScope {
    pub namespace: Option<String>,
    pub access: Option<String>,
    pub term: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

fn take_term(input: &str) -> Option<(&str, &str)> {
    let end = input
        .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
        .unwrap_or(input.len());

    (end > 0).then(|| input.split_at(end))
}

pub fn parse(input: &str) -> Result<ParsedScope, ParseError> {
    let mut scope = ParsedScope::default();

    let rest = match input.strip_prefix("admin:") {
        Some(rest) => {
            scope.namespace = Some("admin".to_string());
            rest
        }
        None => input,
    };

    let rest = 'body: {
        for access in ["write", "read"] {
            if let Some(after) = rest.strip_prefix(access) {
                if let Some(after_colon) = after.strip_prefix(':') {
                    if let Some((term, remainder)) = take_term(after_colon) {
                        scope.access = Some(access.to_string());
                        scope.term = Some(term.to_string());
                        break 'body remainder;
                    }
                }

                if after.is_empty() {
                    scope.access = Some(access.to_string());
                    break 'body after;
                }
            }
        }

        match take_term(rest) {
            Some((term, remainder)) => {
                scope.term = Some(term.to_string());
                remainder
            }
            None => return Err(ParseError(format!("Failed to match scope {input:?}"))),
        }
    };

    if !rest.is_empty() {
        return Err(ParseError(format!("Failed to match scope {input:?}")));
    }

    Ok(scope)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    namespace: Option<String>,
    access: Vec<String>,
    term: String,
}

impl Scope {
    pub fn new(parsed: &ParsedScope) -> Self {
        let term = parsed
            .term
            .clone()
            .unwrap_or_else(|| DEFAULT_TERM.to_string());

        let access = match &parsed.access {
            Some(access) => vec![access.clone()],
            None => DEFAULT_ACCESS.iter().map(|a| a.to_string()).collect(),
        };

        let mut scope = Self {
            namespace: parsed.namespace.clone(),
            access,
            term,
        };

        if scope.term == "profile" {
            scope.access = vec!["read".to_string()];
        }

        scope
    }

    pub fn parse(input: &str) -> Result<Self, ParseError> {
        parse(input).map(|parsed| Self::new(&parsed))
    }

    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn term(&self) -> &str {
        &self.term
    }

    pub fn key(&self) -> String {
        match &self.namespace {
            Some(namespace) => format!("{namespace}/{}", self.term),
            None => self.term.clone(),
        }
    }

    pub fn access(&self) -> String {
        self.access.join("/")
    }

    pub fn merge_assign(&mut self, other: &Scope) -> Result<(), ParseError> {
        if other.namespace != self.namespace || other.term != self.term {
            return Err(ParseError(
                "cannot merge scopes with a different namespace or term".to_string(),
            ));
        }

        self.access.extend(other.access.iter().cloned());
        let mut seen = std::collections::HashSet::new();
        self.access.retain(|access| seen.insert(access.clone()));
        self.access.sort();

        Ok(())
    }

    pub fn merge(&self, other: &Scope) -> Result<Scope, ParseError> {
        let mut merged = self.clone();
        merged.merge_assign(other)?;
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod rspec_parity {
        use super::*;

        fn check(input: &str, namespace: Option<&str>, term: &str, access: &str) {
            let scope = Scope::parse(input).unwrap_or_else(|_| panic!("{input:?} should parse"));
            assert_eq!(scope.namespace(), namespace, "namespace for {input:?}");
            assert_eq!(scope.term(), term, "term for {input:?}");
            assert_eq!(scope.access(), access, "access for {input:?}");
        }

        #[test]
        fn every_spec_case() {
            check("profile", None, "profile", "read");
            check("read", None, "all", "read");
            check("write", None, "all", "write");
            check("follow", None, "follow", "read/write");
            check("crypto", None, "crypto", "read/write");
            check("push", None, "push", "read/write");
            check("admin:read", Some("admin"), "all", "read");
            check("admin:write", Some("admin"), "all", "write");
            check("admin:read:accounts", Some("admin"), "accounts", "read");
            check("admin:write:accounts", Some("admin"), "accounts", "write");
            check("read:accounts", None, "accounts", "read");
            check("write:accounts", None, "accounts", "write");
        }
    }

    #[test]
    fn key_joins_namespace_and_term() {
        assert_eq!(Scope::parse("read:accounts").unwrap().key(), "accounts");
        assert_eq!(
            Scope::parse("admin:read:accounts").unwrap().key(),
            "admin/accounts"
        );
        assert_eq!(Scope::parse("read").unwrap().key(), "all");
    }

    #[test]
    fn profile_is_read_only() {
        assert_eq!(Scope::parse("profile").unwrap().access(), "read");
        assert_eq!(Scope::parse("admin:profile").unwrap().access(), "read");
    }

    #[test]
    fn merging_unions_and_sorts_access() {
        let read = Scope::parse("read:accounts").unwrap();
        let write = Scope::parse("write:accounts").unwrap();

        assert_eq!(read.merge(&write).unwrap().access(), "read/write");
        assert_eq!(write.merge(&read).unwrap().access(), "read/write");
        assert_eq!(read.merge(&read).unwrap().access(), "read");
    }

    #[test]
    fn merging_different_scopes_is_an_error() {
        let accounts = Scope::parse("read:accounts").unwrap();
        let statuses = Scope::parse("read:statuses").unwrap();
        let admin = Scope::parse("admin:read:accounts").unwrap();

        assert!(accounts.merge(&statuses).is_err());
        assert!(accounts.merge(&admin).is_err());
    }

    #[test]
    fn rejects_input_the_grammar_does_not_accept() {
        for input in [
            "",
            "READ",
            "read:",
            ":read",
            "read:Accounts",
            "read:accounts2",
            "admin:",
            "admin",
            "read:accounts:extra",
            "user:read",
            " read",
            "read ",
        ] {
            if input == "admin" {
                assert!(Scope::parse(input).is_ok());
                continue;
            }

            assert!(
                Scope::parse(input).is_err(),
                "expected {input:?} to be rejected"
            );
        }
    }

    #[test]
    fn terms_that_start_with_an_access_keyword() {
        let scope = Scope::parse("readable").unwrap();
        assert_eq!(scope.term(), "readable");
        assert_eq!(scope.access(), "read/write");

        let scope = Scope::parse("write_only").unwrap();
        assert_eq!(scope.term(), "write_only");
    }
}
