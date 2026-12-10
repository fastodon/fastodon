use crate::support::corpus::unhex;
use mastodon::vendor::addressable_uri::{
    encode_component, normalize_component, normalize_path, unencode, CharClass, Components, Error,
    Uri,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(&format!("{FIXTURES}{name}"))
}

fn render(result: &Result<Option<Vec<u8>>, Error>) -> String {
    match result {
        Err(Error::InvalidUri) => "E_INVALID_URI".to_owned(),
        Err(Error::InvalidEncoding) => "E_ARG".to_owned(),
        Ok(None) => "NIL".to_owned(),
        Ok(Some(bytes)) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
    }
}

fn ok(bytes: Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
    Ok(Some(bytes))
}

fn opt(value: Option<String>) -> Result<Option<Vec<u8>>, Error> {
    Ok(value.map(String::into_bytes))
}

/// The class and the characters to leave encoded that `normalize_component` gets, and those
/// `unencode` gets.
fn class_by_name(name: &str) -> (CharClass, &'static [u8], &'static [u8]) {
    match name {
        "SCHEME" => (CharClass::Scheme, b"", b""),
        "UNRESERVED" => (CharClass::Unreserved, b"", b""),
        "PCHAR" => (CharClass::Pchar, b"", b""),
        "HOST" => (CharClass::Host, b"", b""),
        "FRAGMENT" => (CharClass::Fragment, b"", b""),
        "QUERY" => (CharClass::Query, b"+", b"+"),
        "REG_NAME" => (CharClass::RegName, b"", b""),
        "POSITION_PCHAR" => (CharClass::PositionPchar, b"%", b"%"),
        "POSITION_QUERY_NAME" => (CharClass::PositionQueryPair, b"&;+=%", b"&;+=%"),
        "POSITION_QUERY_VALUE" => (CharClass::PositionQueryPair, b"&;+%", b"&;+%"),
        "POSITION_FRAGMENT" => (CharClass::PositionFragment, b"%", b"%"),
        // A `String` class gains `%`, as do the characters to leave encoded.
        "REQUEST_QUERY" => (CharClass::PositionQueryPair, b"+,%", b"+,"),
        other => panic!("unknown character class {other:?} in the fixture"),
    }
}

#[test]
fn normalize_component_matches_ruby() {
    let rows = rows("addressable_component.tsv");
    assert!(
        rows.len() > 300,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let (class, leave, unencode_leave) = class_by_name(&row[0]);
        let input = unhex(&row[1]);

        let normalized = render(&ok(normalize_component(&input, class, leave)));
        if normalized != row[2] {
            divergences.push(format!(
                "normalize_component({:?}, {}) => {} but Ruby says {}",
                String::from_utf8_lossy(&input),
                row[0],
                normalized,
                row[2]
            ));
        }

        let unencoded = render(&unencode(&input, unencode_leave).map(Some));
        if unencoded != row[3] {
            divergences.push(format!(
                "unencode({:?}, {:?}) => {} but Ruby says {}",
                String::from_utf8_lossy(&input),
                String::from_utf8_lossy(unencode_leave),
                unencoded,
                row[3]
            ));
        }

        let encoded = render(&ok(encode_component(
            &input,
            CharClass::ReservedAndUnreserved,
            b"",
        )));
        if encoded != row[4] {
            divergences.push(format!(
                "encode_component({:?}) => {} but Ruby says {}",
                String::from_utf8_lossy(&input),
                encoded,
                row[4]
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} of {} component cases diverge:\n{}",
        divergences.len(),
        rows.len() * 3,
        divergences.join("\n")
    );
}

#[test]
fn normalize_path_matches_ruby() {
    let rows = rows("addressable_path.tsv");
    assert!(
        rows.len() > 40,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let input = String::from_utf8(unhex(&row[0])).expect("path corpus is UTF-8");
        let actual = render(&ok(normalize_path(&input).into_bytes()));

        if actual != row[1] {
            divergences.push(format!(
                "normalize_path({input:?}) => {actual} but Ruby says {}",
                row[1]
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} of {} path cases diverge:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}

fn component_columns(uri: &Uri) -> Vec<Result<Option<Vec<u8>>, Error>> {
    vec![
        opt(uri.scheme().map(str::to_owned)),
        opt(uri.user().map(str::to_owned)),
        opt(uri.password().map(str::to_owned)),
        opt(uri.host().map(str::to_owned)),
        Ok(uri.port().map(|p| format!("I{p}").into_bytes())),
        ok(uri.path().as_bytes().to_vec()),
        opt(uri.query().map(str::to_owned)),
        opt(uri.fragment().map(str::to_owned)),
        ok(uri.to_s().into_bytes()),
    ]
}

fn render_column(index: usize, value: &Result<Option<Vec<u8>>, Error>) -> String {
    if index == 4 {
        if let Ok(Some(bytes)) = value {
            return String::from_utf8(bytes.clone()).expect("the port column is ASCII");
        }
    }

    render(value)
}

fn check_uri_corpus(name: &str, transform: fn(Uri) -> Result<Uri, Error>) -> (usize, Vec<String>) {
    let rows = rows(name);
    let mut divergences = Vec::new();

    for row in &rows {
        let input = unhex(&row[0]);
        let display = String::from_utf8_lossy(&input).into_owned();
        let produced = Uri::parse(&input).and_then(transform);

        let columns: Vec<String> = match &produced {
            Ok(uri) => component_columns(uri)
                .iter()
                .enumerate()
                .map(|(index, value)| render_column(index, value))
                .collect(),
            Err(err) => {
                let rendered = render(&Err(err.clone()));
                vec![rendered; 9]
            }
        };

        for (index, actual) in columns.iter().enumerate() {
            let expected = &row[index + 1];
            if actual != expected {
                divergences.push(format!(
                    "{name} {display:?} column {index} => {actual} but Ruby says {expected}"
                ));
            }
        }
    }

    (rows.len(), divergences)
}

#[test]
fn parse_matches_ruby() {
    let (count, divergences) = check_uri_corpus("addressable_parse.tsv", Ok);
    assert!(count > 100, "corpus looks truncated: {count} rows");

    assert!(
        divergences.is_empty(),
        "{} divergences over {count} parse cases:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

#[test]
fn normalize_matches_ruby() {
    let (count, divergences) = check_uri_corpus("addressable_normalize.tsv", |uri| uri.normalize());
    assert!(count > 100, "corpus looks truncated: {count} rows");

    assert!(
        divergences.is_empty(),
        "{} divergences over {count} normalize cases:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

#[test]
fn join_matches_ruby() {
    let rows = rows("addressable_join.tsv");
    assert!(
        rows.len() > 400,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let base_bytes = unhex(&row[0]);
        let ref_bytes = unhex(&row[1]);
        let base_display = String::from_utf8_lossy(&base_bytes).into_owned();
        let ref_display = String::from_utf8_lossy(&ref_bytes).into_owned();

        let joined = Uri::parse(&base_bytes)
            .and_then(|base| Uri::parse(&ref_bytes).and_then(|reference| base.join(&reference)));

        let columns: Vec<String> = match &joined {
            Ok(uri) => vec![
                render(&ok(uri.to_s().into_bytes())),
                render(&opt(uri.host().map(str::to_owned))),
                render(&opt(uri.scheme().map(str::to_owned))),
            ],
            Err(err) => vec![render(&Err(err.clone())); 3],
        };

        for (index, actual) in columns.iter().enumerate() {
            let expected = &row[index + 2];
            if actual != expected {
                divergences.push(format!(
                    "{base_display:?} + {ref_display:?} column {index} => {actual} \
                     but Ruby says {expected}"
                ));
            }
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergences over {} join cases:\n{}",
        divergences.len(),
        rows.len(),
        divergences.join("\n")
    );
}

#[test]
fn the_components_constructor_validates_like_the_setters() {
    assert_eq!(
        Uri::new(Components {
            port: Some("80".to_owned()),
            ..Components::default()
        }),
        Err(Error::InvalidUri)
    );

    assert_eq!(
        Uri::new(Components {
            scheme: Some("http".to_owned()),
            ..Components::default()
        }),
        Err(Error::InvalidUri)
    );

    let uri = Uri::new(Components {
        host: Some("example.com".to_owned()),
        path: Some("a/b".to_owned()),
        ..Components::default()
    })
    .expect("constructs");
    assert_eq!(uri.path(), "/a/b");

    assert_eq!(
        Uri::new(Components {
            path: Some("a:b".to_owned()),
            ..Components::default()
        }),
        Err(Error::InvalidUri)
    );
}
