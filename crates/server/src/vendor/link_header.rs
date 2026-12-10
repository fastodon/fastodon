use std::sync::OnceLock;

use regex::Regex;

const TOKEN: &str = r#"([^()<>@,;:"\[\]?={} \t\r\n\x0c\x0b]+)"#;
const QUOTED: &str = r#""((?:[^"\\]|\\.)*)""#;

fn href_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^ *< *([^>]*) *> *;? *").expect("valid href pattern"))
}

fn attr_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(&format!("^{TOKEN} *= *(?:{TOKEN}|{QUOTED}) *")).expect("valid attr pattern")
    })
}

fn semi_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^; *").expect("valid semi pattern"))
}

fn comma_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^, *").expect("valid comma pattern"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub href: String,
    pub attr_pairs: Vec<(String, String)>,
}

impl std::fmt::Display for Link {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "<{}>", self.href)?;
        for (name, value) in &self.attr_pairs {
            write!(formatter, "; {name}=\"{}\"", value.replace('"', "\\\""))?;
        }
        Ok(())
    }
}

impl std::fmt::Display for LinkHeader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rendered: Vec<String> = self.links.iter().map(Link::to_string).collect();
        formatter.write_str(&rendered.join(", "))
    }
}

impl Link {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attr_pairs
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkHeader {
    pub links: Vec<Link>,
}

impl LinkHeader {
    pub fn find_link(&self, attr_pairs: &[(&str, &str)]) -> Option<&Link> {
        self.links.iter().find(|link| {
            attr_pairs.iter().all(|(name, value)| {
                link.attr_pairs
                    .iter()
                    .any(|(other_name, other_value)| other_name == name && other_value == value)
            })
        })
    }
}

pub fn parse(link_header: &str) -> LinkHeader {
    let mut rest = link_header;
    let mut links = Vec::new();

    while let Some(captures) = href_regex().captures(rest) {
        let href = captures
            .get(1)
            .map(|group| group.as_str().to_owned())
            .unwrap_or_default();
        rest = &rest[captures.get(0).expect("whole match").end()..];

        let mut attr_pairs = Vec::new();
        while let Some(captures) = attr_regex().captures(rest) {
            let name = captures
                .get(1)
                .map(|group| group.as_str().to_owned())
                .unwrap_or_default();
            let value = match (captures.get(2), captures.get(3)) {
                (Some(token), _) => token.as_str().to_owned(),
                (None, Some(quoted)) => quoted.as_str().replace("\\\"", "\""),
                (None, None) => String::new(),
            };
            attr_pairs.push((name, value));
            rest = &rest[captures.get(0).expect("whole match").end()..];

            match semi_regex().find(rest) {
                Some(matched) => rest = &rest[matched.end()..],
                None => break,
            }
        }

        links.push(Link { href, attr_pairs });

        match comma_regex().find(rest) {
            Some(matched) => rest = &rest[matched.end()..],
            None => break,
        }
    }

    LinkHeader { links }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(link: &Link) -> Vec<(&str, &str)> {
        link.attr_pairs
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect()
    }

    #[test]
    fn two_links_with_quoted_and_bare_attributes() {
        let header =
            parse(r#"<http://example.com/foo>; rel="self", <http://example.com/>; rel = up"#);

        assert_eq!(header.links.len(), 2);
        assert_eq!(header.links[0].href, "http://example.com/foo");
        assert_eq!(pairs(&header.links[0]), [("rel", "self")]);
        assert_eq!(header.links[1].href, "http://example.com/");
        assert_eq!(pairs(&header.links[1]), [("rel", "up")]);
    }

    #[test]
    fn only_the_leading_bracket_padding_is_eaten() {
        let header = parse("< http://example.com/a >; rel=next");

        assert_eq!(header.links[0].href, "http://example.com/a ");
    }

    #[test]
    fn escaped_quotes_survive_the_value() {
        let header = parse(r#"<u>; title="a \"b\" c""#);

        assert_eq!(pairs(&header.links[0]), [("title", "a \"b\" c")]);
    }

    #[test]
    fn find_link_requires_every_pair() {
        let header = parse(
            r#"<a>; rel="alternate"; type="text/html", <b>; rel="alternate"; type="application/activity+json""#,
        );

        assert_eq!(
            header
                .find_link(&[("rel", "alternate"), ("type", "application/activity+json")])
                .map(|link| link.href.as_str()),
            Some("b")
        );
        assert_eq!(
            header.find_link(&[("rel", "alternate"), ("type", "application/ld+json")]),
            None
        );
    }

    #[test]
    fn parsing_stops_at_the_first_unparsable_segment() {
        let header = parse("<a>; rel=next bogus, <b>; rel=prev");

        assert_eq!(header.links.len(), 1);
        assert_eq!(header.links[0].href, "a");
    }

    #[test]
    fn an_empty_header_yields_no_links() {
        assert_eq!(parse("").links, Vec::new());
    }
}
