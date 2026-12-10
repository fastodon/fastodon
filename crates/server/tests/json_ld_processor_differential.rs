use serde_json::Value;

use mastodon::vendor::json_ld::context::{DocumentLoader, NoRemoteContexts, Options};
use mastodon::vendor::json_ld::error::Result as JsonLdResult;
use mastodon::vendor::json_ld::expand;

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing fixture {path}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn documents() -> Vec<(String, Value)> {
    let value = fixture("json_ld_documents.json");
    value
        .as_object()
        .expect("documents object")
        .iter()
        .map(|(name, document)| (name.clone(), document.clone()))
        .collect()
}

struct RefusingLoader;

impl DocumentLoader for RefusingLoader {
    fn load(&self, url: &str) -> JsonLdResult<Value> {
        NoRemoteContexts.load(url)
    }

    fn boxed(&self) -> Box<dyn DocumentLoader> {
        Box::new(RefusingLoader)
    }
}

fn error_name(error: &mastodon::vendor::json_ld::JsonLdError) -> &'static str {
    use mastodon::vendor::json_ld::JsonLdError as E;
    match error {
        E::ContextOverflow(_) => "ContextOverflow",
        E::CyclicIriMapping(_) => "CyclicIRIMapping",
        E::InvalidBaseDirection(_) => "InvalidBaseDirection",
        E::InvalidBaseIri(_) => "InvalidBaseIRI",
        E::InvalidContainerMapping(_) => "InvalidContainerMapping",
        E::InvalidContextEntry(_) => "InvalidContextEntry",
        E::InvalidContextNullification(_) => "InvalidContextNullification",
        E::InvalidDefaultLanguage(_) => "InvalidDefaultLanguage",
        E::InvalidImportValue(_) => "InvalidImportValue",
        E::InvalidIriMapping(_) => "InvalidIRIMapping",
        E::InvalidKeywordAlias(_) => "InvalidKeywordAlias",
        E::InvalidLanguageMapping(_) => "InvalidLanguageMapping",
        E::InvalidLocalContext(_) => "InvalidLocalContext",
        E::InvalidNestValue(_) => "InvalidNestValue",
        E::InvalidPrefixValue(_) => "InvalidPrefixValue",
        E::InvalidPropagateValue(_) => "InvalidPropagateValue",
        E::InvalidRemoteContext(_) => "InvalidRemoteContext",
        E::InvalidReverseProperty(_) => "InvalidReverseProperty",
        E::InvalidScopedContext(_) => "InvalidScopedContext",
        E::InvalidTermDefinition(_) => "InvalidTermDefinition",
        E::InvalidTypeMapping(_) => "InvalidTypeMapping",
        E::InvalidVersionValue(_) => "InvalidVersionValue",
        E::InvalidVocabMapping(_) => "InvalidVocabMapping",
        E::IriConfusedWithPrefix(_) => "IRIConfusedWithPrefix",
        E::KeywordRedefinition(_) => "KeywordRedefinition",
        E::LoadingDocumentFailed(_) => "LoadingDocumentFailed",
        E::LoadingRemoteContextFailed(_) => "LoadingRemoteContextFailed",
        E::ProcessingModeConflict(_) => "ProcessingModeConflict",
        E::ProtectedTermRedefinition(_) => "ProtectedTermRedefinition",
        E::CollidingKeywords(_) => "CollidingKeywords",
        E::InvalidIdValue(_) => "InvalidIdValue",
        E::InvalidIndexValue(_) => "InvalidIndexValue",
        E::InvalidLanguageTaggedString(_) => "InvalidLanguageTaggedString",
        E::InvalidLanguageTaggedValue(_) => "InvalidLanguageTaggedValue",
        E::InvalidReverseValue(_) => "InvalidReverseValue",
        E::InvalidSetOrListObject(_) => "InvalidSetOrListObject",
        E::InvalidTypeValue(_) => "InvalidTypeValue",
        E::InvalidTypedValue(_) => "InvalidTypedValue",
        E::InvalidValueObject(_) => "InvalidValueObject",
        E::InvalidValueObjectValue(_) => "InvalidValueObjectValue",
        E::ListOfLists(_) => "ListOfLists",
        E::JsonParse(_) => "JsonParse",
        E::NormalizationLimit(_) => "MaxCallsExceeded",
        E::Unclassified(_) => "JsonLdError",
        E::WriterError(_) => "WriterError",
    }
}

const FIXED_UPSTREAM_DEFECTS: [(&str, &str); 1] = [("reverse", "InvalidIRIMapping")];

#[test]
fn expansion_matches_json_ld() {
    let expected = fixture("json_ld_expand.json");
    let expected = expected.as_object().expect("expand object");
    let mut compared = 0;
    let mut mismatches: Vec<String> = Vec::new();

    for (name, document) in documents() {
        let row = expected
            .get(&name)
            .unwrap_or_else(|| panic!("no row {name}"));

        if let Some((_, class)) = FIXED_UPSTREAM_DEFECTS
            .iter()
            .find(|(fixed, _)| *fixed == name)
        {
            assert_eq!(
                row.get("error").and_then(Value::as_str),
                Some(*class),
                "{name}: upstream no longer raises {class} — re-check the fix"
            );
            compared += 1;
            continue;
        }
        let actual = expand::expand_document(&document, None, &RefusingLoader, Options::default());

        match (row.get("ok"), row.get("error")) {
            (Some(ok), _) => match actual {
                Ok(values) => {
                    let actual = Value::Array(values);
                    if &actual != ok {
                        mismatches.push(format!(
                            "{name}:\n  ruby: {}\n  port: {}",
                            serde_json::to_string(ok).unwrap(),
                            serde_json::to_string(&actual).unwrap()
                        ));
                    }
                }
                Err(error) => mismatches.push(format!(
                    "{name}: port raised {} where ruby returned a value",
                    error_name(&error)
                )),
            },
            (None, Some(Value::String(class))) => match actual {
                Ok(values) => mismatches.push(format!(
                    "{name}: ruby raised {class}, port returned {}",
                    serde_json::to_string(&values).unwrap()
                )),
                Err(error) => {
                    if error_name(&error) != class {
                        mismatches.push(format!(
                            "{name}: ruby raised {class}, port raised {}",
                            error_name(&error)
                        ));
                    }
                }
            },
            _ => panic!("malformed row {name}"),
        }
        compared += 1;
    }

    assert!(compared > 40, "corpus shrank: {compared} documents");
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn reverse_terms_defined_with_a_compact_iri_expand_rather_than_raising() {
    let documents = documents();
    let (_, document) = documents
        .iter()
        .find(|(name, _)| name == "reverse")
        .expect("the reverse row");

    let expected = fixture("json_ld_expand.json");
    assert_eq!(
        expected
            .get("reverse")
            .and_then(|row| row.get("error"))
            .and_then(Value::as_str),
        Some("InvalidIRIMapping")
    );

    let expanded = expand::expand_document(document, None, &RefusingLoader, Options::default())
        .expect("the port expands it");
    let expected_absolute: Value = serde_json::from_str(
        r#"[{"@id":"https://a.example/1","@reverse":{"https://www.w3.org/ns/activitystreams#attributedTo":[{"@id":"https://a.example/2"}]}}]"#,
    )
    .unwrap();
    assert_eq!(Value::Array(expanded), expected_absolute);
}

#[test]
fn compaction_matches_json_ld() {
    use mastodon::vendor::json_ld::compact;

    let expected = fixture("json_ld_compact.json");
    let expected = expected.as_object().expect("compact object");
    let full_context = fixture("json_ld_full_context.json");
    let mut compared = 0;
    let mut mismatches: Vec<String> = Vec::new();

    for (name, document) in documents() {
        let row = expected
            .get(&name)
            .unwrap_or_else(|| panic!("no row {name}"));

        let mut stripped = document.clone();
        if let Some(object) = stripped.as_object_mut() {
            object.shift_remove("signature");
        }

        if FIXED_UPSTREAM_DEFECTS
            .iter()
            .any(|(fixed, _)| *fixed == name)
        {
            compared += 1;
            continue;
        }

        let actual = compact::compact_document(
            &stripped,
            &full_context,
            &RefusingLoader,
            Options::default(),
        );

        match (row.get("ok"), row.get("error")) {
            (Some(ok), _) => match actual {
                Ok(value) => {
                    let left = serde_json::to_string(&value).unwrap();
                    let right = serde_json::to_string(ok).unwrap();
                    if left != right {
                        mismatches.push(format!("{name}:\n  ruby: {right}\n  port: {left}"));
                    }
                }
                Err(error) => mismatches.push(format!(
                    "{name}: port raised {} where ruby returned a value",
                    error_name(&error)
                )),
            },
            (None, Some(Value::String(class))) => match actual {
                Ok(value) => mismatches.push(format!(
                    "{name}: ruby raised {class}, port returned {}",
                    serde_json::to_string(&value).unwrap()
                )),
                Err(error) => {
                    if error_name(&error) != class {
                        mismatches.push(format!(
                            "{name}: ruby raised {class}, port raised {}",
                            error_name(&error)
                        ));
                    }
                }
            },
            _ => panic!("malformed row {name}"),
        }
        compared += 1;
    }

    assert!(compared > 40, "corpus shrank: {compared} documents");
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
}

#[test]
fn canonicalization_matches_rdf_normalize() {
    use mastodon::vendor::json_ld::to_rdf;

    let expected = fixture("json_ld_canonicalize.json");
    let expected = expected.as_object().expect("canonicalize object");
    let mut compared = 0;
    let mut mismatches: Vec<String> = Vec::new();

    for (name, document) in documents() {
        let row = expected
            .get(&name)
            .unwrap_or_else(|| panic!("no row {name}"));

        if FIXED_UPSTREAM_DEFECTS
            .iter()
            .any(|(fixed, _)| *fixed == name)
        {
            compared += 1;
            continue;
        }

        // The fixture comes from `JsonLdHelper#canonicalize`, which converts in safe mode.
        let actual = to_rdf::canonicalize(
            &document,
            &RefusingLoader,
            Options {
                safe: true,
                ..Options::default()
            },
        );

        match (row.get("ok"), row.get("error")) {
            (Some(Value::String(ok)), _) => match actual {
                Ok(nquads) => {
                    if nquads != *ok {
                        mismatches
                            .push(format!("{name}:\n--- ruby ---\n{ok}--- port ---\n{nquads}"));
                    }
                }
                Err(error) => mismatches.push(format!(
                    "{name}: port raised {} where ruby returned n-quads",
                    error_name(&error)
                )),
            },
            (None, Some(Value::String(class))) => match actual {
                Ok(nquads) => mismatches.push(format!(
                    "{name}: ruby raised {class}, port returned:\n{nquads}"
                )),
                Err(error) => {
                    if error_name(&error) != class {
                        mismatches.push(format!(
                            "{name}: ruby raised {class}, port raised {}",
                            error_name(&error)
                        ));
                    }
                }
            },
            _ => panic!("malformed row {name}"),
        }
        compared += 1;
    }

    assert!(compared > 40, "corpus shrank: {compared} documents");
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
}

#[test]
fn json_ld_helper_compact_and_canonicalize_match_rails() {
    use mastodon::app::helpers::json_ld_helper;

    assert_eq!(
        serde_json::to_string(&mastodon::app::lib::activitypub::full_context()).unwrap(),
        serde_json::to_string(&fixture("json_ld_full_context.json")).unwrap()
    );

    let compact_rows = fixture("json_ld_compact.json");
    let canonicalize_rows = fixture("json_ld_canonicalize.json");
    let mut checked = 0;

    for (name, document) in documents() {
        if FIXED_UPSTREAM_DEFECTS
            .iter()
            .any(|(fixed, _)| *fixed == name)
        {
            continue;
        }

        if let Some(Value::String(expected)) =
            canonicalize_rows.get(&name).and_then(|r| r.get("ok"))
        {
            let actual = json_ld_helper::canonicalize(&document, &RefusingLoader)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(&actual, expected, "canonicalize {name}");
            checked += 1;
        }

        if let Some(expected) = compact_rows.get(&name).and_then(|r| r.get("ok")) {
            let actual = json_ld_helper::compact(&document, &RefusingLoader)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let mut trimmed = actual.clone();
            let signature = trimmed
                .as_object_mut()
                .and_then(|object| object.shift_remove("signature"));
            assert_eq!(
                serde_json::to_string(&trimmed).unwrap(),
                serde_json::to_string(expected).unwrap(),
                "compact {name}"
            );
            assert_eq!(
                signature.unwrap_or(Value::Null),
                document.get("signature").cloned().unwrap_or(Value::Null),
                "signature round-trip for {name}"
            );
            checked += 1;
        }
    }

    assert!(checked > 80, "corpus shrank: {checked} comparisons");
}

struct ServingLoader {
    contexts: Value,
}

impl DocumentLoader for ServingLoader {
    fn load(&self, url: &str) -> JsonLdResult<Value> {
        self.contexts
            .get(url)
            .cloned()
            .ok_or_else(|| NoRemoteContexts.load(url).unwrap_err())
    }

    fn boxed(&self) -> Box<dyn DocumentLoader> {
        Box::new(ServingLoader {
            contexts: self.contexts.clone(),
        })
    }
}

#[test]
fn remote_contexts_resolve_the_way_json_ld_resolves_them() {
    use mastodon::app::helpers::json_ld_helper;
    use mastodon::vendor::json_ld::expand;

    let fixture = fixture("json_ld_remote_contexts.json");
    let loader = ServingLoader {
        contexts: fixture["contexts"].clone(),
    };
    let documents = fixture["documents"].as_object().expect("documents");
    let rows = fixture["rows"].as_object().expect("rows");
    assert!(documents.len() >= 6, "corpus shrank");

    for (name, document) in documents {
        let row = &rows[name];

        match row["expand"].get("ok") {
            Some(expected) => {
                let actual = expand::expand_document(document, None, &loader, Options::default())
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(&Value::Array(actual), expected, "expand {name}");
            }
            None => {
                let error = expand::expand_document(document, None, &loader, Options::default())
                    .expect_err(&format!("{name} should have failed"));
                assert_eq!(
                    error_name(&error),
                    row["expand"]["error"].as_str().unwrap(),
                    "expand {name}"
                );
            }
        }

        match row["canonicalize"].get("ok") {
            Some(Value::String(expected)) => {
                let actual = json_ld_helper::canonicalize(document, &loader)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(&actual, expected, "canonicalize {name}");
            }
            _ => {
                let error = json_ld_helper::canonicalize(document, &loader)
                    .expect_err(&format!("{name} should have failed"));
                assert_eq!(
                    error_name(&error),
                    row["canonicalize"]["error"].as_str().unwrap(),
                    "canonicalize {name}"
                );
            }
        }
    }
}
