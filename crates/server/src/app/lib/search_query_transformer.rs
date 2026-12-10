use std::collections::HashSet;

use crate::app::lib::search_query_parser::Node;

pub const SUPPORTED_PREFIXES: [&str; 8] = [
    "has", "is", "language", "from", "before", "after", "during", "in",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json {
    Str(String),
    Int(i64),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn obj1(key: &str, value: Json) -> Json {
        Json::Obj(vec![(key.to_string(), value)])
    }

    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Str(s) => {
                out.push('"');
                for c in s.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 => {
                            out.push_str(&format!("\\u{:04x}", c as u32));
                        }
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Json::Int(n) => out.push_str(&n.to_string()),
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Obj(pairs) => {
                out.push('{');
                for (i, (key, value)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    Json::Str(key.clone()).write(out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Must,
    MustNot,
    Filter,
    Flag,
}

impl Operator {
    fn from_str(op: Option<&str>) -> Operator {
        match op {
            Some("+") | None => Operator::Must,
            Some("-") => Operator::MustNot,
            other => unreachable!("the grammar admits only + and -, got {other:?}"),
        }
    }
}

pub trait Context {
    fn find_remote_account(&self, username: Option<&str>, domain: Option<&str>) -> Option<i64>;

    fn current_account_id(&self) -> Option<i64>;

    fn is_local_domain(&self, domain: Option<&str>) -> bool;

    fn user_time_zone(&self) -> Option<String>;

    fn supported_locales(&self) -> &HashSet<String>;

    fn statuses_index_name(&self) -> &str;
    fn public_statuses_index_name(&self) -> &str;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDate(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indexes {
    StatusesOnly,
    PublicOnly,
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClauseKind {
    Term(String),
    Phrase(String),
    Prefix {
        negated: bool,
        filter: String,
        kind: PrefixKind,
    },
    Flag {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrefixKind {
    Term(Json),
    Range(Vec<(String, Json)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    pub operator: Operator,
    kind: ClauseKind,
}

impl Clause {
    pub fn to_query(&self) -> Option<Json> {
        match &self.kind {
            ClauseKind::Term(term) => Some(if term.starts_with('#') {
                Json::obj1(
                    "match",
                    Json::obj1(
                        "tags",
                        Json::Obj(vec![
                            ("query".into(), Json::Str(term.clone())),
                            ("operator".into(), Json::Str("and".into())),
                        ]),
                    ),
                )
            } else {
                Json::obj1(
                    "multi_match",
                    Json::Obj(vec![
                        ("type".into(), Json::Str("most_fields".into())),
                        ("query".into(), Json::Str(term.clone())),
                        (
                            "fields".into(),
                            Json::Arr(vec![
                                Json::Str("text".into()),
                                Json::Str("text.stemmed".into()),
                            ]),
                        ),
                        ("operator".into(), Json::Str("and".into())),
                    ]),
                )
            }),
            ClauseKind::Phrase(phrase) => Some(Json::obj1(
                "match_phrase",
                Json::obj1("text", Json::obj1("query", Json::Str(phrase.clone()))),
            )),
            ClauseKind::Prefix {
                negated,
                filter,
                kind,
            } => {
                let (type_name, body) = match kind {
                    PrefixKind::Term(value) => ("term", value.clone()),
                    PrefixKind::Range(pairs) => ("range", Json::Obj(pairs.clone())),
                };
                let inner = Json::obj1(type_name, Json::obj1(filter, body));
                Some(if *negated {
                    Json::obj1("bool", Json::obj1("must_not", inner))
                } else {
                    inner
                })
            }
            ClauseKind::Flag { .. } => None,
        }
    }

    pub fn flag_value(&self) -> Option<&str> {
        match &self.kind {
            ClauseKind::Flag { value } => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub indexes: Vec<String>,
    pub default_filter: Json,
    pub must: Vec<Json>,
    pub must_not: Vec<Json>,
    pub filters: Vec<Json>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub clauses: Vec<Clause>,
}

impl Query {
    pub fn request(&self, context: &dyn Context) -> SearchRequest {
        let indexes = match self.indexes() {
            Indexes::StatusesOnly => vec![context.statuses_index_name().to_owned()],
            Indexes::PublicOnly => vec![context.public_statuses_index_name().to_owned()],
            Indexes::Both => vec![
                context.public_statuses_index_name().to_owned(),
                context.statuses_index_name().to_owned(),
            ],
        };
        let collect = |operator| {
            self.clauses
                .iter()
                .filter(|clause| clause.operator == operator)
                .filter_map(Clause::to_query)
                .collect()
        };
        SearchRequest {
            indexes,
            default_filter: self.default_filter(context),
            must: collect(Operator::Must),
            must_not: collect(Operator::MustNot),
            filters: collect(Operator::Filter),
        }
    }

    /// `Query#validate_clauses!`: at least one clause must be a positive keyword or phrase
    /// match, unless the search is within the library (`in:library`, or `from:` the searching
    /// account). The error is `SearchQueryTransformer::QueryError`'s message.
    pub fn validate_clauses(&self, context: &dyn Context) -> Result<(), &'static str> {
        if self.indexes() == Indexes::StatusesOnly {
            return Ok(());
        }
        let own_id = context.current_account_id();
        let from_self = self.filter_clauses().any(|clause| match &clause.kind {
            ClauseKind::Prefix {
                negated: false,
                filter,
                kind: PrefixKind::Term(Json::Int(id)),
            } => filter == "account_id" && Some(*id) == own_id,
            _ => false,
        });
        if from_self {
            return Ok(());
        }
        // `PhraseClause < TermClause`; `term.present?`.
        let positive = self
            .must_clauses()
            .chain(self.filter_clauses())
            .any(|clause| match &clause.kind {
                ClauseKind::Term(term) | ClauseKind::Phrase(term) => {
                    !crate::vendor::ruby_string::is_blank(term)
                }
                _ => false,
            });
        if positive {
            Ok(())
        } else {
            Err("At least one keyword or phrase is required")
        }
    }

    pub fn must_clauses(&self) -> impl Iterator<Item = &Clause> {
        self.clauses.iter().filter(|c| c.operator == Operator::Must)
    }

    pub fn must_not_clauses(&self) -> impl Iterator<Item = &Clause> {
        self.clauses
            .iter()
            .filter(|c| c.operator == Operator::MustNot)
    }

    pub fn filter_clauses(&self) -> impl Iterator<Item = &Clause> {
        self.clauses
            .iter()
            .filter(|c| c.operator == Operator::Filter)
    }

    pub fn indexes(&self) -> Indexes {
        let flag = self
            .clauses
            .iter()
            .filter_map(Clause::flag_value)
            .next_back();
        match flag {
            Some("library") => Indexes::StatusesOnly,
            Some("public") => Indexes::PublicOnly,
            _ => Indexes::Both,
        }
    }

    pub fn default_filter(&self, context: &dyn Context) -> Json {
        let searchable_by = context.current_account_id().unwrap_or(0);
        Json::obj1(
            "bool",
            Json::Obj(vec![
                (
                    "should".into(),
                    Json::Arr(vec![
                        Json::obj1(
                            "term",
                            Json::obj1(
                                "_index",
                                Json::Str(context.public_statuses_index_name().to_string()),
                            ),
                        ),
                        Json::obj1(
                            "bool",
                            Json::obj1(
                                "must",
                                Json::Arr(vec![
                                    Json::obj1(
                                        "term",
                                        Json::obj1(
                                            "_index",
                                            Json::Str(context.statuses_index_name().to_string()),
                                        ),
                                    ),
                                    Json::obj1(
                                        "term",
                                        Json::obj1("searchable_by", Json::Int(searchable_by)),
                                    ),
                                ]),
                            ),
                        ),
                    ]),
                ),
                ("minimum_should_match".into(), Json::Int(1)),
            ]),
        )
    }
}

pub struct Transformer<'a> {
    context: &'a dyn Context,
}

impl<'a> Transformer<'a> {
    pub fn new(context: &'a dyn Context) -> Self {
        Self { context }
    }

    pub fn transform(&self, text: &str, tree: &Node) -> Result<Query, InvalidDate> {
        let Some(Node::Array(items)) = tree.get("query") else {
            return Ok(Query {
                clauses: Vec::new(),
            });
        };

        let chars: Vec<char> = text.chars().collect();
        let mut clauses = Vec::new();
        for item in items {
            let Some(clause) = item.get("clause") else {
                continue;
            };
            if let Some(clause) = self.transform_clause(&chars, clause)? {
                clauses.push(clause);
            }
        }
        Ok(Query { clauses })
    }

    fn transform_clause(
        &self,
        chars: &[char],
        clause: &Node,
    ) -> Result<Option<Clause>, InvalidDate> {
        let prefix = clause
            .get("prefix")
            .and_then(|p| p.get("term"))
            .and_then(Node::text)
            .map(str::to_lowercase);
        let operator_str = clause.get("operator").and_then(Node::text);

        let phrase = clause.get("phrase");
        let term = match phrase {
            Some(Node::Array(terms)) => terms
                .iter()
                .filter_map(|t| t.get("term").and_then(Node::text))
                .collect::<Vec<_>>()
                .join(" "),
            Some(Node::Slice(_)) => String::new(),
            _ => clause
                .get("term")
                .and_then(Node::text)
                .unwrap_or("")
                .to_string(),
        };

        if let Some(prefix) = prefix {
            if SUPPORTED_PREFIXES.contains(&prefix.as_str()) {
                return self.prefix_clause(&prefix, operator_str, &term).map(Some);
            }
            return Ok(Some(Clause {
                operator: Operator::from_str(operator_str),
                kind: ClauseKind::Term(format!("{prefix} {term}")),
            }));
        }

        if clause.get("term").is_some() {
            return Ok(Some(Clause {
                operator: Operator::from_str(operator_str),
                kind: ClauseKind::Term(term),
            }));
        }

        if phrase.is_some() {
            return Ok(Some(Clause {
                operator: Operator::from_str(operator_str),
                kind: ClauseKind::Phrase(term),
            }));
        }

        if let Some(shortcode) = clause.get("shortcode") {
            let literal = shortcode
                .get("term")
                .and_then(|t| match t {
                    Node::Slice(slice) => Some(slice),
                    _ => None,
                })
                .map(|slice| {
                    let start = slice.offset.saturating_sub(1);
                    let after = slice.offset + slice.text.chars().count();
                    let end = if chars.get(after) == Some(&':') {
                        after + 1
                    } else {
                        after
                    };
                    chars[start..end.min(chars.len())]
                        .iter()
                        .collect::<String>()
                })
                .unwrap_or_default();
            return Ok(Some(Clause {
                operator: Operator::from_str(operator_str),
                kind: ClauseKind::Term(literal),
            }));
        }

        Ok(None)
    }

    fn prefix_clause(
        &self,
        prefix: &str,
        operator: Option<&str>,
        term: &str,
    ) -> Result<Clause, InvalidDate> {
        let negated = operator == Some("-");
        let time_zone = self
            .context
            .user_time_zone()
            .filter(|z| !z.trim().is_empty())
            .unwrap_or_else(|| "UTC".to_string());

        let kind = match prefix {
            "has" | "is" => ClauseKind::Prefix {
                negated,
                filter: "properties".into(),
                kind: PrefixKind::Term(Json::Str(term.to_string())),
            },
            "language" => ClauseKind::Prefix {
                negated,
                filter: "language".into(),
                kind: PrefixKind::Term(Json::Str(self.language_code_from_term(term))),
            },
            "from" => ClauseKind::Prefix {
                negated,
                filter: "account_id".into(),
                kind: PrefixKind::Term(Json::Int(self.account_id_from_term(term))),
            },
            "before" | "after" | "during" => {
                let date = date_from_term(term)?;
                let mut pairs = match prefix {
                    "before" => vec![("lt".to_string(), Json::Str(date))],
                    "after" => vec![("gt".to_string(), Json::Str(date))],
                    _ => vec![
                        ("gte".to_string(), Json::Str(date.clone())),
                        ("lte".to_string(), Json::Str(date)),
                    ],
                };
                pairs.push(("time_zone".to_string(), Json::Str(time_zone)));
                ClauseKind::Prefix {
                    negated,
                    filter: "created_at".into(),
                    kind: PrefixKind::Range(pairs),
                }
            }
            "in" => {
                return Ok(Clause {
                    operator: Operator::Flag,
                    kind: ClauseKind::Flag {
                        value: term.to_string(),
                    },
                });
            }
            other => unreachable!("unsupported prefix reached prefix_clause: {other}"),
        };

        Ok(Clause {
            operator: Operator::Filter,
            kind,
        })
    }

    fn language_code_from_term(&self, term: &str) -> String {
        let locales = self.context.supported_locales();
        if locales.contains(term) {
            return term.to_string();
        }
        let lowered = term.to_lowercase();
        if locales.contains(&lowered) {
            return lowered;
        }
        let head = term.split(['_', '-']).next().unwrap_or("").to_lowercase();
        if !head.is_empty() && locales.contains(&head) {
            return head;
        }
        term.to_string()
    }

    fn account_id_from_term(&self, term: &str) -> i64 {
        if term == "me" {
            return self.context.current_account_id().unwrap_or(-1);
        }
        let stripped = term.strip_prefix('@').unwrap_or(term);
        let parts: Vec<&str> = split_ruby(stripped, '@');
        let username = parts.first().copied();
        let mut domain = parts.get(1).copied();
        if self.context.is_local_domain(domain) {
            domain = None;
        }
        self.context
            .find_remote_account(username, domain)
            .unwrap_or(-1)
    }
}

fn split_ruby(s: &str, sep: char) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<&str> = s.split(sep).collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

pub fn date_from_term(term: &str) -> Result<String, InvalidDate> {
    if !term.is_empty() && term.chars().all(|c| c.is_ascii_digit()) {
        return Ok(term.to_string());
    }
    if iso8601_valid(term) {
        Ok(term.to_string())
    } else {
        Err(InvalidDate(term.to_string()))
    }
}

fn iso8601_valid(s: &str) -> bool {
    let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if s.is_empty() {
        return false;
    }
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (date, time) = match body.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (body, None),
    };
    if !iso8601_date_valid(date) {
        return false;
    }
    match time {
        None => true,
        Some(time) => iso8601_time_valid(time),
    }
}

fn digits(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

fn year_valid(y: &str) -> bool {
    digits(y) && y.len() >= 2
}

fn iso8601_date_valid(s: &str) -> bool {
    if let Some(week_at) = s.find(['W', 'w']) {
        let (year, week) = s.split_at(week_at);
        let year = year.strip_suffix('-').unwrap_or(year);
        let week = &week[1..];
        if !year_valid(year) {
            return false;
        }
        let (number, day) = match week.split_once('-') {
            Some((number, day)) => (number, day),
            None if week.len() == 3 => (&week[..2], &week[2..]),
            None => return false,
        };
        if number.len() != 2 || !digits(number) || day.len() != 1 || !digits(day) {
            return false;
        }
        let number: u32 = number.parse().unwrap_or(0);
        let day: u32 = day.parse().unwrap_or(0);
        return (1..=weeks_in_year(year.parse().unwrap_or(0))).contains(&number)
            && (1..=7).contains(&day);
    }

    let parts: Vec<&str> = s.split('-').collect();
    match parts.len() {
        3 => {
            let (y, m, d) = (parts[0], parts[1], parts[2]);
            year_valid(y)
                && m.len() == 2
                && digits(m)
                && d.len() == 2
                && digits(d)
                && valid_ymd(
                    y.parse().unwrap_or(0),
                    m.parse().unwrap_or(0),
                    d.parse().unwrap_or(0),
                )
        }
        2 => {
            let (y, rest) = (parts[0], parts[1]);
            if rest.is_empty() {
                return year_valid(y);
            }
            if !year_valid(y) || !digits(rest) {
                return false;
            }
            let year: i64 = y.parse().unwrap_or(0);
            match rest.len() {
                2 => (1..=12).contains(&rest.parse::<u32>().unwrap_or(0)),
                3 => (1..=days_in_year(year)).contains(&rest.parse::<u32>().unwrap_or(0)),
                _ => false,
            }
        }
        1 => {
            let t = parts[0];
            digits(t)
                && match t.len() {
                    6 => valid_ymd(
                        t[..2].parse().unwrap_or(0),
                        t[2..4].parse().unwrap_or(0),
                        t[4..].parse().unwrap_or(0),
                    ),
                    7 => (1..=days_in_year(t[..4].parse().unwrap_or(0)))
                        .contains(&t[4..].parse::<u32>().unwrap_or(0)),
                    8 => valid_ymd(
                        t[..4].parse().unwrap_or(0),
                        t[4..6].parse().unwrap_or(0),
                        t[6..].parse().unwrap_or(0),
                    ),
                    _ => false,
                }
        }
        _ => false,
    }
}

fn weeks_in_year(year: i64) -> u32 {
    let jan1 = day_of_week(year, 1, 1);
    if jan1 == 4 || (is_leap(year) && jan1 == 3) {
        53
    } else {
        52
    }
}

fn day_of_week(year: i64, month: u32, day: u32) -> u32 {
    const OFFSETS: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let index = (y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize] + i64::from(day))
        .rem_euclid(7);
    if index == 0 {
        7
    } else {
        index as u32
    }
}

fn days_in_year(year: i64) -> u32 {
    if is_leap(year) {
        366
    } else {
        365
    }
}

fn iso8601_time_valid(s: &str) -> bool {
    let body = match s.find(['Z', 'z']) {
        Some(i) if i == s.len() - 1 => &s[..i],
        Some(_) => return false,
        None => match s.rfind(['+', '-']) {
            Some(i) => {
                let zone = &s[i + 1..];
                let zone_ok = match zone.len() {
                    2 | 4 => zone.chars().all(|c| c.is_ascii_digit()),
                    5 => {
                        zone.as_bytes()[2] == b':'
                            && zone[..2].chars().all(|c| c.is_ascii_digit())
                            && zone[3..].chars().all(|c| c.is_ascii_digit())
                    }
                    _ => false,
                };
                if !zone_ok {
                    return false;
                }
                &s[..i]
            }
            None => s,
        },
    };

    let body = match body.split_once(['.', ',']) {
        Some((head, frac)) if digits(frac) => head,
        Some(_) => return false,
        None => body,
    };

    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    if !parts
        .iter()
        .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_digit()))
    {
        return false;
    }
    let hour: u32 = parts[0].parse().unwrap_or(99);
    let minute: u32 = parts[1].parse().unwrap_or(99);
    let second: u32 = parts.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
    hour <= 24 && minute <= 59 && second <= 60
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn valid_ymd(year: i64, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) {
        return false;
    }
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    };
    (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::lib::search_query_parser::parse;

    struct TestContext {
        locales: HashSet<String>,
    }

    impl TestContext {
        fn new() -> Self {
            let locales = ["en", "de", "zh-CN", "pt", "zh", "xx"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            Self { locales }
        }
    }

    impl Context for TestContext {
        fn find_remote_account(
            &self,
            username: Option<&str>,
            _domain: Option<&str>,
        ) -> Option<i64> {
            match username {
                Some("bob") => Some(7),
                _ => None,
            }
        }
        fn current_account_id(&self) -> Option<i64> {
            Some(42)
        }
        fn is_local_domain(&self, domain: Option<&str>) -> bool {
            domain == Some("local.example")
        }
        fn user_time_zone(&self) -> Option<String> {
            None
        }
        fn supported_locales(&self) -> &HashSet<String> {
            &self.locales
        }
        fn statuses_index_name(&self) -> &str {
            "statuses"
        }
        fn public_statuses_index_name(&self) -> &str {
            "public_statuses"
        }
    }

    fn run(query: &str) -> Result<Query, InvalidDate> {
        let context = TestContext::new();
        let tree = parse(query).expect("parses");
        Transformer::new(&context).transform(query, &tree)
    }

    fn queries(query: &str) -> Vec<String> {
        run(query)
            .expect("no date error")
            .clauses
            .iter()
            .filter_map(|c| c.to_query().map(|q| q.to_json_string()))
            .collect()
    }

    #[test]
    fn an_empty_phrase_no_longer_crashes() {
        assert_eq!(
            queries("\"\""),
            [r#"{"match_phrase":{"text":{"query":""}}}"#]
        );
    }

    #[test]
    fn a_shortcode_no_longer_crashes_and_keeps_the_typed_text() {
        assert_eq!(
            queries(":foo:"),
            [
                r#"{"multi_match":{"type":"most_fields","query":":foo:","fields":["text","text.stemmed"],"operator":"and"}}"#
            ]
        );
        assert_eq!(
            queries(":foo"),
            [
                r#"{"multi_match":{"type":"most_fields","query":":foo","fields":["text","text.stemmed"],"operator":"and"}}"#
            ]
        );

        let followed = queries(":foo bar");
        assert_eq!(followed.len(), 2);
        assert!(followed[0].contains(r#""query":":foo""#), "{followed:?}");
        assert!(followed[1].contains(r#""query":"bar""#), "{followed:?}");

        let midquery = queries("hi :smile: there");
        assert_eq!(midquery.len(), 3);
        assert!(midquery[1].contains(r#""query":":smile:""#), "{midquery:?}");
    }

    #[test]
    fn a_timestamp_query_no_longer_crashes() {
        let queries = queries("12:30:45");
        assert_eq!(queries.len(), 2);
        assert!(queries[0].contains(r#""query":"12 30""#), "{queries:?}");
        assert!(queries[1].contains(r#""query":":45""#), "{queries:?}");
    }

    #[test]
    fn a_lone_separator_language_no_longer_crashes() {
        for query in ["language:-", "language:_"] {
            let queries = queries(query);
            assert_eq!(queries.len(), 1, "{query}");
            assert!(
                queries[0].contains(r#""language":"#),
                "{query}: {queries:?}"
            );
        }
    }

    #[test]
    fn terms_and_phrases_match_the_ruby_shapes() {
        assert_eq!(
            queries("hello"),
            [
                r#"{"multi_match":{"type":"most_fields","query":"hello","fields":["text","text.stemmed"],"operator":"and"}}"#
            ]
        );
        assert_eq!(
            queries("#tag"),
            [r##"{"match":{"tags":{"query":"#tag","operator":"and"}}}"##]
        );
        assert_eq!(
            queries("\"a b\""),
            [r#"{"match_phrase":{"text":{"query":"a b"}}}"#]
        );
    }

    #[test]
    fn operators_route_clauses_to_the_right_bucket() {
        let query = run("a -b is:reply").expect("ok");
        assert_eq!(query.must_clauses().count(), 1);
        assert_eq!(query.must_not_clauses().count(), 1);
        assert_eq!(query.filter_clauses().count(), 1);

        let context = TestContext::new();
        let request = query.request(&context);
        assert_eq!(request.indexes, ["public_statuses", "statuses"]);
        assert_eq!(request.must.len(), 1);
        assert_eq!(request.must_not.len(), 1);
        assert_eq!(request.filters.len(), 1);
        assert!(request
            .default_filter
            .to_json_string()
            .contains(r#""searchable_by":42"#));
    }

    #[test]
    fn an_unsupported_prefix_folds_back_into_the_search_text() {
        assert!(queries("unknown:x")[0].contains(r#""query":"unknown x""#));
    }

    #[test]
    fn negated_prefixes_wrap_in_bool_must_not() {
        assert_eq!(
            queries("-is:reply"),
            [r#"{"bool":{"must_not":{"term":{"properties":"reply"}}}}"#]
        );
    }

    #[test]
    fn from_me_uses_the_current_account_and_missing_accounts_use_minus_one() {
        assert!(queries("from:me")[0].contains(r#""account_id":42"#));
        assert!(queries("from:@bob@x.com")[0].contains(r#""account_id":7"#));
        assert!(queries("from:nobody")[0].contains(r#""account_id":-1"#));
    }

    #[test]
    fn language_falls_back_through_case_then_region() {
        assert!(queries("language:en")[0].contains(r#""language":"en""#));
        assert!(queries("language:EN")[0].contains(r#""language":"en""#));
        assert!(queries("language:zh-CN")[0].contains(r#""language":"zh-CN""#));
        assert!(queries("language:zh_CN")[0].contains(r#""language":"zh""#));
        assert!(queries("language:nonsense")[0].contains(r#""language":"nonsense""#));
    }

    #[test]
    fn date_prefixes_build_ranges_and_reject_malformed_dates() {
        assert_eq!(
            queries("before:2022-01-01"),
            [r#"{"range":{"created_at":{"lt":"2022-01-01","time_zone":"UTC"}}}"#]
        );
        assert_eq!(
            queries("during:2022-01-01"),
            [
                r#"{"range":{"created_at":{"gte":"2022-01-01","lte":"2022-01-01","time_zone":"UTC"}}}"#
            ]
        );
        assert!(queries("after:12345")[0].contains(r#""gt":"12345""#));
        assert_eq!(run("before:abc"), Err(InvalidDate("abc".into())));
    }

    #[test]
    fn the_in_flag_picks_the_indexes_and_never_serializes() {
        assert_eq!(run("in:library").unwrap().indexes(), Indexes::StatusesOnly);
        assert_eq!(run("in:public").unwrap().indexes(), Indexes::PublicOnly);
        assert_eq!(run("in:other").unwrap().indexes(), Indexes::Both);
        assert_eq!(run("hello").unwrap().indexes(), Indexes::Both);
        assert!(
            queries("in:library").is_empty(),
            "flags produce no query body"
        );
    }

    #[test]
    fn junk_clauses_are_dropped() {
        assert_eq!(queries("\"hello\" world \"").len(), 2);
    }

    #[test]
    fn ruby_split_drops_only_trailing_empty_fields() {
        assert_eq!(split_ruby("a@b", '@'), ["a", "b"]);
        assert_eq!(split_ruby("a@", '@'), ["a"]);
        assert_eq!(split_ruby("@a", '@'), ["", "a"]);
        assert!(split_ruby("", '@').is_empty());
        assert_eq!(split_ruby("a@b@c", '@'), ["a", "b", "c"]);
    }
}
