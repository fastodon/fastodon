use std::fmt::Write as _;

use super::uri::Uri;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Term {
    Iri(String),
    Node(String),
    Literal {
        value: String,
        datatype: Option<String>,
        language: Option<String>,
    },
}

impl Term {
    pub fn iri(value: impl Into<String>) -> Self {
        Term::Iri(value.into())
    }

    pub fn node(id: impl Into<String>) -> Self {
        Term::Node(id.into())
    }

    pub fn plain_literal(value: impl Into<String>) -> Self {
        Term::Literal {
            value: value.into(),
            datatype: None,
            language: None,
        }
    }

    pub fn is_node(&self) -> bool {
        matches!(self, Term::Node(_))
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Term::Iri(value) => is_valid_iri(value),
            Term::Node(_) => true,
            Term::Literal {
                datatype, language, ..
            } => {
                datatype.as_deref().is_none_or(is_valid_iri)
                    && language.as_deref().is_none_or(is_valid_language)
            }
        }
    }

    pub fn to_ntriples(&self) -> String {
        match self {
            Term::Iri(value) => format!("<{}>", escape_iri(value)),
            Term::Node(id) => format!("_:{id}"),
            Term::Literal {
                value,
                datatype,
                language,
            } => {
                let mut out = format!("\"{}\"", escape_literal(value));
                if let Some(language) = language {
                    let _ = write!(out, "@{language}");
                }
                if let Some(datatype) = datatype {
                    let _ = write!(out, "^^<{}>", escape_iri(datatype));
                }
                out
            }
        }
    }
}

impl Term {
    pub fn is_valid_strict(&self) -> bool {
        match self {
            Term::Iri(value) => is_valid_iri(value),
            Term::Node(_) => true,
            Term::Literal {
                value,
                datatype,
                language,
            } => {
                if let Some(language) = language {
                    if !super::literal::language_tag_valid(language) {
                        return false;
                    }
                }
                match datatype {
                    None => true,
                    Some(datatype) => {
                        is_valid_iri(datatype)
                            && super::literal::datatype_lexical_form_valid(datatype, value)
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Statement {
    pub subject: Term,
    pub predicate: Term,
    pub object: Term,
    pub graph_name: Option<Term>,
}

impl Statement {
    pub fn new(subject: Term, predicate: Term, object: Term, graph_name: Option<Term>) -> Self {
        Statement {
            subject,
            predicate,
            object,
            graph_name,
        }
    }

    pub fn terms(&self) -> Vec<&Term> {
        let mut terms = vec![&self.subject, &self.predicate, &self.object];
        if let Some(graph_name) = &self.graph_name {
            terms.push(graph_name);
        }
        terms
    }

    pub fn has_blank_nodes(&self) -> bool {
        self.terms().iter().any(|term| term.is_node())
    }

    pub fn is_valid_extended(&self) -> bool {
        let is_resource = |term: &Term| !matches!(term, Term::Literal { .. });
        is_resource(&self.subject)
            && is_resource(&self.predicate)
            && self.graph_name.as_ref().is_none_or(is_resource)
            && self.terms().iter().all(|term| term.is_valid())
    }

    pub fn is_valid_strict(&self) -> bool {
        matches!(self.predicate, Term::Iri(_))
            && !matches!(self.subject, Term::Literal { .. })
            && self
                .graph_name
                .as_ref()
                .is_none_or(|term| !matches!(term, Term::Literal { .. }))
            && self.terms().iter().all(|term| term.is_valid_strict())
    }

    pub fn to_nquads(&self) -> String {
        let mut out = format!(
            "{} {} {}",
            self.subject.to_ntriples(),
            self.predicate.to_ntriples(),
            self.object.to_ntriples()
        );
        if let Some(graph_name) = &self.graph_name {
            let _ = write!(out, " {}", graph_name.to_ntriples());
        }
        out.push_str(" .\n");
        out
    }
}

pub fn escape_literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) <= 0x1F || (c as u32) == 0x7F => out.push_str(&escape_uchar(c)),
            c if (c as u32) == 0xFFFE || (c as u32) == 0xFFFF => out.push_str(&escape_uchar(c)),
            c => out.push(c),
        }
    }
    out
}

pub fn escape_iri(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch as u32 {
            0x00..=0x20 => out.push_str(&escape_uchar(ch)),
            0x22 | 0x3c | 0x3e | 0x5c | 0x5e | 0x60 | 0x7b | 0x7c | 0x7d => {
                out.push_str(&escape_uchar(ch));
            }
            _ => out.push(ch),
        }
    }
    out
}

fn escape_uchar(ch: char) -> String {
    let code = ch as u32;
    if code <= 0xFFFF {
        format!("\\u{code:04X}")
    } else {
        format!("\\U{code:08X}")
    }
}

pub fn is_valid_iri(value: &str) -> bool {
    let uri = Uri::new(value);
    let Some(scheme) = uri.scheme() else {
        return false;
    };
    if scheme.is_empty() {
        return false;
    }
    let mut chars = scheme.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return false;
    }

    let authority = uri.authority().unwrap_or("");

    if !authority
        .chars()
        .all(|c| is_iri_char(c) || matches!(c, '[' | ']'))
    {
        return false;
    }
    if !valid_escapes(authority) {
        return false;
    }

    for part in [uri.path(), uri.query(), uri.fragment()]
        .into_iter()
        .flatten()
    {
        if !part.chars().all(is_iri_char) || !valid_escapes(part) {
            return false;
        }
    }
    true
}

fn is_iri_char(ch: char) -> bool {
    !matches!(
        ch as u32,
        0x00..=0x20 | 0x7F | 0x22 | 0x3c | 0x3e | 0x5c | 0x5e | 0x60 | 0x7b | 0x7c | 0x7d
    )
}

fn valid_escapes(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn is_valid_language(value: &str) -> bool {
    let mut parts = value.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    if first.is_empty() || !first.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

pub fn canonical_double(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-INF"
        } else {
            "INF"
        }
        .to_owned();
    }
    if value == 0.0 {
        return "0.0E0".to_owned();
    }

    let formatted = format!("{value:.15E}");
    let (mantissa, exponent) = formatted.split_once('E').unwrap_or((&formatted, "0"));
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut fraction = format!("{fraction:0<15}");
    fraction.truncate(15);

    let fraction = fraction.trim_end_matches('0');
    let fraction = if fraction.is_empty() { "0" } else { fraction };

    let exponent: i64 = exponent.parse().unwrap_or(0);
    format!("{integer}.{fraction}E{exponent}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_escape_the_echar_set_and_pass_unicode_through() {
        assert_eq!(escape_literal("a\"b\\c\nd\te"), "a\\\"b\\\\c\\nd\\te");
        assert_eq!(escape_literal("héllo → ok"), "héllo → ok");
        assert_eq!(escape_literal("\u{0}\u{1f}\u{7f}"), "\\u0000\\u001F\\u007F");
    }

    #[test]
    fn iris_escape_the_iriref_excluded_set() {
        assert_eq!(escape_iri("http://x/a b"), "http://x/a\\u0020b");
        assert_eq!(escape_iri("http://x/a<b>"), "http://x/a\\u003Cb\\u003E");
    }

    #[test]
    fn iri_validity_rejects_what_the_writer_would_have_to_escape() {
        assert!(is_valid_iri("https://example.com/a/b?c#d"));
        assert!(is_valid_iri("https://example.com/%C3%A9"));
        assert!(is_valid_iri("https://[2001:db8::1]:80/a"));
        assert!(!is_valid_iri("https://example.com/a b"));
        assert!(!is_valid_iri("relative/path"));
        assert!(!is_valid_iri("https://example.com/%zz"));
        assert!(!is_valid_iri("https://example.com/a<b"));
    }

    #[test]
    fn doubles_use_the_xsd_canonical_form() {
        assert_eq!(canonical_double(0.0), "0.0E0");
        assert_eq!(canonical_double(1.5), "1.5E0");
        assert_eq!(canonical_double(-2.0), "-2.0E0");
        assert_eq!(canonical_double(1e21), "1.0E21");
        assert_eq!(canonical_double(0.001), "1.0E-3");
    }

    #[test]
    fn statements_serialize_as_nquads() {
        let statement = Statement::new(
            Term::iri("https://a.example/1"),
            Term::iri("https://a.example/p"),
            Term::plain_literal("x"),
            None,
        );
        assert_eq!(
            statement.to_nquads(),
            "<https://a.example/1> <https://a.example/p> \"x\" .\n"
        );
    }
}
