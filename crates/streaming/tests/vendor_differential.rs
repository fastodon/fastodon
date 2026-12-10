use std::collections::BTreeMap;

use mastodon_streaming::dotenv;
use mastodon_streaming::pg_connection_string::{self, Ssl};

fn decode(hex: &str) -> String {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("valid hex"))
        .collect();
    String::from_utf8(bytes).expect("fixture columns are UTF-8")
}

fn rows(fixture: &str) -> impl Iterator<Item = (usize, Vec<&str>)> {
    fixture.lines().enumerate().filter_map(|(index, line)| {
        if line.trim().is_empty() || line.starts_with('#') {
            return None;
        }
        Some((index + 1, line.split('\t').collect()))
    })
}

#[test]
fn dotenv_parse_matches_the_real_package() {
    let fixture = include_str!("fixtures/dotenv.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let input = decode(columns[0]);
        let expected_json = decode(columns[1]);
        checked += 1;

        let expected: BTreeMap<String, String> =
            serde_json::from_str(&expected_json).expect("fixture JSON");

        let mut actual: BTreeMap<String, String> = BTreeMap::new();
        for (key, value) in dotenv::parse(&input) {
            actual.insert(key, value);
        }

        if actual != expected {
            mismatches.push(format!(
                "  line {line}: {input:?}\n    js:   {expected:?}\n    rust: {actual:?}"
            ));
        }
    }

    assert!(checked > 50, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} .env documents parse differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[derive(Debug, serde::Deserialize)]
struct JsSsl {
    kind: String,
    value: Option<serde_json::Value>,
    cert: Option<String>,
    key: Option<String>,
    ca: Option<String>,
    #[serde(rename = "rejectUnauthorized")]
    reject_unauthorized: Option<bool>,
}

#[derive(Debug, serde::Deserialize)]
struct JsParsed {
    user: Option<String>,
    password: Option<String>,
    host: Option<String>,
    port: Option<String>,
    database: Option<String>,
    options: Option<String>,
    client_encoding: Option<String>,
    ssl: Option<JsSsl>,
}

type SslShape = (
    String,
    Option<bool>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<bool>,
);

fn describe_ssl(ssl: &Option<Ssl>) -> Option<SslShape> {
    match ssl {
        None => None,
        Some(Ssl::Bool(value)) => Some(("bool".into(), Some(*value), None, None, None, None)),
        Some(Ssl::Raw(value)) => Some(("raw".into(), None, Some(value.clone()), None, None, None)),
        Some(Ssl::Object(object)) => Some((
            "object".into(),
            None,
            object.cert.clone(),
            object.key.clone(),
            object.ca.clone(),
            object.reject_unauthorized,
        )),
    }
}

#[test]
fn pg_connection_string_parse_matches_the_real_package() {
    let fixture = include_str!("fixtures/pg_connection_string.tsv");
    let mut checked = 0;
    let mut mismatches = Vec::new();

    for (line, columns) in rows(fixture) {
        let use_libpq_compat = columns[0] == "1";
        let input = decode(columns[1]);
        let expected_json = decode(columns[2]);
        checked += 1;

        let actual = pg_connection_string::parse(&input, use_libpq_compat);

        match (&actual, expected_json.strip_prefix("!ERROR:")) {
            (Err(_), Some(_)) => {}
            (Ok(parsed), None) => {
                let js: JsParsed = serde_json::from_str(&expected_json).expect("fixture JSON");

                let mut differences = Vec::new();
                let mut compare = |field: &str, ours: &Option<String>, theirs: &Option<String>| {
                    if ours != theirs {
                        differences.push(format!("{field}: js={theirs:?} rust={ours:?}"));
                    }
                };
                compare("user", &parsed.user, &js.user);
                compare("password", &parsed.password, &js.password);
                compare("host", &parsed.host, &js.host);
                compare("port", &parsed.port, &js.port);
                compare("database", &parsed.database, &js.database);
                compare("options", &parsed.options, &js.options);
                compare("client_encoding", &parsed.client_encoding, &js.client_encoding);

                let ours = describe_ssl(&parsed.ssl);
                let theirs = js.ssl.as_ref().map(|ssl| {
                    (
                        ssl.kind.clone(),
                        ssl.value.as_ref().and_then(serde_json::Value::as_bool),
                        match ssl.kind.as_str() {
                            "raw" => ssl.value.as_ref().and_then(|v| v.as_str().map(String::from)),
                            _ => ssl.cert.clone(),
                        },
                        ssl.key.clone(),
                        ssl.ca.clone(),
                        ssl.reject_unauthorized,
                    )
                });
                if ours != theirs {
                    differences.push(format!("ssl: js={theirs:?} rust={ours:?}"));
                }

                if !differences.is_empty() {
                    mismatches.push(format!(
                        "  line {line} (libpq={use_libpq_compat}): {input:?}\n    {}",
                        differences.join("\n    ")
                    ));
                }
            }
            (Ok(parsed), Some(message)) => mismatches.push(format!(
                "  line {line} (libpq={use_libpq_compat}): {input:?} js threw {message}, rust returned {parsed:?}"
            )),
            (Err(err), None) => mismatches.push(format!(
                "  line {line} (libpq={use_libpq_compat}): {input:?} js parsed it, rust failed: {err:?}"
            )),
        }
    }

    assert!(checked > 60, "fixture looks truncated: {checked} cases");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} connection strings parse differently:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
