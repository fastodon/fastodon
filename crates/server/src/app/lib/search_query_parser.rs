use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    pub text: String,
    pub offset: usize,
}

impl Slice {
    fn new(text: impl Into<String>, offset: usize) -> Self {
        Self {
            text: text.into(),
            offset,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Slice(Slice),
    Hash(Vec<(&'static str, Node)>),
    Array(Vec<Node>),
    Nil,
}

impl Node {
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Hash(pairs) => pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Node::Slice(s) => Some(&s.text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Extra input after last repetition at line {} char {}.",
            self.line, self.column
        )
    }
}

impl std::error::Error for ParseError {}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

fn is_term_char(c: char) -> bool {
    !is_space(c) && c != '"' && c != ':'
}

fn is_phrase_char(c: char) -> bool {
    !is_space(c) && c != '"'
}

pub fn parse(input: &str) -> Result<Node, ParseError> {
    Parser {
        chars: input.chars().collect(),
    }
    .query()
}

struct Parser {
    chars: Vec<char>,
}

impl Parser {
    fn len(&self) -> usize {
        self.chars.len()
    }

    fn at(&self, pos: usize) -> Option<char> {
        self.chars.get(pos).copied()
    }

    fn slice_text(&self, from: usize, to: usize) -> String {
        self.chars[from..to].iter().collect()
    }

    fn term(&self, pos: usize) -> Option<(Slice, usize)> {
        let mut p = pos;
        while p < self.len() && is_term_char(self.chars[p]) {
            p += 1;
        }
        (p > pos).then(|| (Slice::new(self.slice_text(pos, p), pos), p))
    }

    fn skip_space(&self, pos: usize) -> usize {
        let mut p = pos;
        while p < self.len() && is_space(self.chars[p]) {
            p += 1;
        }
        p
    }

    fn operator(&self, pos: usize) -> Option<(Slice, usize)> {
        match self.at(pos) {
            Some(c @ ('+' | '-')) => Some((Slice::new(c.to_string(), pos), pos + 1)),
            _ => None,
        }
    }

    fn prefix(&self, pos: usize) -> Option<(Slice, usize)> {
        let (slice, p) = self.term(pos)?;
        (self.at(p) == Some(':')).then(|| (slice, p + 1))
    }

    fn shortcode(&self, pos: usize) -> Option<(Node, usize)> {
        if self.at(pos) != Some(':') {
            return None;
        }
        let (slice, mut p) = self.term(pos + 1)?;
        if self.at(p) == Some(':') {
            p += 1;
        }
        Some((Node::Hash(vec![("term", Node::Slice(slice))]), p))
    }

    fn phrase(&self, pos: usize) -> Option<(Node, usize)> {
        if self.at(pos) != Some('"') {
            return None;
        }
        let mut p = pos + 1;
        let mut items = Vec::new();
        loop {
            let start = p;
            while p < self.len() && is_phrase_char(self.chars[p]) {
                p += 1;
            }
            if p == start {
                break;
            }
            items.push(Node::Hash(vec![(
                "term",
                Node::Slice(Slice::new(self.slice_text(start, p), start)),
            )]));
            p = self.skip_space(p);
        }
        if self.at(p) != Some('"') {
            return None;
        }
        p += 1;
        let node = if items.is_empty() {
            Node::Slice(Slice::new(self.slice_text(pos, p), pos))
        } else {
            Node::Array(items)
        };
        Some((node, p))
    }

    fn clause(&self, pos: usize) -> Option<(Node, usize)> {
        let mut p = pos;
        let mut fields: Vec<(&'static str, Node)> = Vec::new();

        if let Some((op, np)) = self.operator(p) {
            fields.push(("operator", Node::Slice(op)));
            p = np;
        }

        match self.prefix(p) {
            Some((t, np)) => {
                fields.push(("prefix", Node::Hash(vec![("term", Node::Slice(t))])));
                p = np;
            }
            None => fields.push(("prefix", Node::Nil)),
        }

        let body = self
            .phrase(p)
            .map(|(n, np)| (("phrase", n), np))
            .or_else(|| self.term(p).map(|(s, np)| (("term", Node::Slice(s)), np)))
            .or_else(|| self.shortcode(p).map(|(n, np)| (("shortcode", n), np)));

        if let Some(((key, value), np)) = body {
            fields.push((key, value));
            return Some((Node::Hash(vec![("clause", Node::Hash(fields))]), np));
        }

        if let Some((t, np)) = self.prefix(pos) {
            return Some((
                Node::Hash(vec![("clause", Node::Hash(vec![("term", Node::Slice(t))]))]),
                np,
            ));
        }

        if self.at(pos) == Some('"') {
            return Some((
                Node::Hash(vec![("junk", Node::Slice(Slice::new("\"", pos)))]),
                pos + 1,
            ));
        }

        None
    }

    fn query(&self) -> Result<Node, ParseError> {
        let mut items = Vec::new();
        let mut p = 0usize;
        while let Some((node, np)) = self.clause(p) {
            debug_assert!(np > p, "clause matched without consuming input");
            items.push(node);
            p = self.skip_space(np);
        }
        if p != self.len() {
            return Err(self.error_at(p));
        }
        Ok(Node::Hash(vec![("query", Node::Array(items))]))
    }

    fn error_at(&self, pos: usize) -> ParseError {
        let line = 1 + self.chars[..pos].iter().filter(|&&c| c == '\n').count();
        let line_start = self.chars[..pos]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |i| i + 1);
        let column = 1 + self.chars[line_start..pos]
            .iter()
            .map(|c| c.len_utf8())
            .sum::<usize>();
        ParseError { line, column }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice(text: &str, offset: usize) -> Node {
        Node::Slice(Slice::new(text, offset))
    }

    fn clauses(tree: &Node) -> &[Node] {
        match tree.get("query") {
            Some(Node::Array(items)) => items,
            other => panic!("expected a query array, got {other:?}"),
        }
    }

    #[test]
    fn rspec_cases_parse() {
        for input in [
            "hello",
            "foo:",
            "+",
            "-",
            ":foo:",
            "\"hello world\"",
            "foo",
            "-foo",
            "foo:bar",
            "-foo:bar",
            "foo:\"hello world\"",
            "-foo:\"hello world\"",
            "\"",
            "hello -world",
            "foo \"hello world\"",
            "foo:bar hello",
            "\"hello\" world \"",
            "foo:bar bar: hello",
        ] {
            if input == "+" || input == "-" {
                assert!(
                    parse(input).is_err(),
                    "{input:?} should not parse as a query"
                );
            } else {
                assert!(parse(input).is_ok(), "{input:?} should parse");
            }
        }
    }

    #[test]
    fn a_bare_term_carries_a_nil_prefix() {
        let tree = parse("hello").unwrap();
        assert_eq!(
            clauses(&tree),
            [Node::Hash(vec![(
                "clause",
                Node::Hash(vec![("prefix", Node::Nil), ("term", slice("hello", 0))]),
            )])]
        );
    }

    #[test]
    fn a_dangling_prefix_falls_to_the_second_alternative() {
        let tree = parse("foo:").unwrap();
        assert_eq!(
            clauses(&tree),
            [Node::Hash(vec![(
                "clause",
                Node::Hash(vec![("term", slice("foo", 0))]),
            )])],
            "no `prefix` key at all -- see clause() alternative 2"
        );
    }

    #[test]
    fn an_empty_phrase_is_a_slice_not_an_array() {
        let tree = parse("\"\"").unwrap();
        let phrase = clauses(&tree)[0]
            .get("clause")
            .unwrap()
            .get("phrase")
            .unwrap();
        assert_eq!(*phrase, slice("\"\"", 0));

        let tree = parse("\"a\"").unwrap();
        let phrase = clauses(&tree)[0]
            .get("clause")
            .unwrap()
            .get("phrase")
            .unwrap();
        assert_eq!(
            *phrase,
            Node::Array(vec![Node::Hash(vec![("term", slice("a", 1))])])
        );
    }

    #[test]
    fn offsets_count_characters_not_bytes() {
        let tree = parse("aé:b").unwrap();
        let clause = clauses(&tree)[0].get("clause").unwrap();
        assert_eq!(
            *clause.get("term").unwrap(),
            slice("b", 3),
            "byte offset would be 4"
        );

        let tree = parse("a😀b:c").unwrap();
        let clause = clauses(&tree)[0].get("clause").unwrap();
        assert_eq!(
            *clause.get("term").unwrap(),
            slice("c", 4),
            "byte offset would be 7"
        );
    }

    #[test]
    fn unicode_spaces_are_term_characters() {
        for sep in [
            '\u{a0}', '\u{2000}', '\u{3000}', '\u{feff}', '\u{85}', '\u{2028}',
        ] {
            let input = format!("a{sep}b");
            let tree = parse(&input).unwrap();
            assert_eq!(clauses(&tree).len(), 1, "{sep:?} must not split the term");
        }
        for sep in [' ', '\t', '\n', '\u{b}', '\u{c}', '\r'] {
            let input = format!("a{sep}b");
            let tree = parse(&input).unwrap();
            assert_eq!(clauses(&tree).len(), 2, "{sep:?} must split the term");
        }
    }

    #[test]
    fn nul_is_an_ordinary_term_character() {
        let tree = parse("a\0b").unwrap();
        let clause = clauses(&tree)[0].get("clause").unwrap();
        assert_eq!(*clause.get("term").unwrap(), slice("a\0b", 0));
    }

    #[test]
    fn a_lone_quote_is_junk() {
        let tree = parse("\"hello\" world \"").unwrap();
        let items = clauses(&tree);
        assert_eq!(items.len(), 3);
        assert_eq!(*items[2].get("junk").unwrap(), slice("\"", 14));
    }

    #[test]
    fn a_whitespace_only_phrase_degrades_to_two_junk_quotes() {
        let tree = parse("\" \"").unwrap();
        let items = clauses(&tree);
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.get("junk").is_some()));
    }

    #[test]
    fn leading_whitespace_fails_but_trailing_is_accepted() {
        assert!(parse(" a").is_err());
        assert!(parse("  ").is_err());
        assert!(parse("\n").is_err());
        assert!(parse("a ").is_ok());
        assert!(parse("a\n").is_ok());
        assert_eq!(
            parse("").unwrap(),
            Node::Hash(vec![("query", Node::Array(vec![]))])
        );
    }

    #[test]
    fn error_columns_are_bytes_within_a_line() {
        assert_eq!(
            parse("é ::").unwrap_err(),
            ParseError { line: 1, column: 4 }
        );
        assert_eq!(
            parse("a\n::").unwrap_err(),
            ParseError { line: 2, column: 1 }
        );
        assert_eq!(
            parse("a\n\n::").unwrap_err(),
            ParseError { line: 3, column: 1 }
        );
        assert_eq!(parse("a::").unwrap_err(), ParseError { line: 1, column: 3 });
        assert_eq!(
            parse(" a").unwrap_err().to_string(),
            "Extra input after last repetition at line 1 char 1."
        );
    }

    #[test]
    fn a_trailing_shortcode_splits_off_its_own_clause() {
        let tree = parse("a:b:c").unwrap();
        let items = clauses(&tree);
        assert_eq!(items.len(), 2);
        let shortcode = items[1].get("clause").unwrap().get("shortcode").unwrap();
        assert_eq!(*shortcode.get("term").unwrap(), slice("c", 4));
    }

    #[test]
    fn colons_are_ordinary_inside_a_phrase() {
        let tree = parse("\":a:\"").unwrap();
        let phrase = clauses(&tree)[0]
            .get("clause")
            .unwrap()
            .get("phrase")
            .unwrap();
        assert_eq!(
            *phrase,
            Node::Array(vec![Node::Hash(vec![("term", slice(":a:", 1))])])
        );
    }

    #[test]
    fn an_operator_does_not_consume_a_following_sign() {
        let tree = parse("--a").unwrap();
        let clause = clauses(&tree)[0].get("clause").unwrap();
        assert_eq!(*clause.get("operator").unwrap(), slice("-", 0));
        assert_eq!(*clause.get("term").unwrap(), slice("-a", 1));
    }
}
