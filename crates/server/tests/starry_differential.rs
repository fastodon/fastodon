use mastodon::vendor::starry::{
    self, Dictionary, InnerList, Input, Item, Member, Parameters, Value,
};
use serde_json::Value as Json;

fn fixture() -> Json {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/starry.json"
    ))
    .expect("fixture missing — run the gen_starry_fixture.rb generator");
    serde_json::from_str(&raw).expect("fixture is not valid JSON")
}

fn encode_value(value: &Value) -> Json {
    match value {
        Value::Integer(n) => serde_json::json!({ "i": n.to_string() }),
        Value::Decimal(f) => serde_json::json!({ "f": ruby_float_to_s(*f) }),
        Value::Token(t) => serde_json::json!({ "t": t }),
        Value::String(s) => serde_json::json!({ "s": s }),
        Value::ByteSequence(b) => {
            serde_json::json!({ "b": mastodon::vendor::base64::strict_encode64(b) })
        }
        Value::Boolean(b) => serde_json::json!({ "q": b }),
    }
}

fn ruby_float_to_s(x: f64) -> String {
    let mut s = format!("{x}");
    if !s.contains('.') {
        s.push_str(".0");
    }
    s
}

fn encode_parameters(params: &Parameters) -> Json {
    Json::Array(
        params
            .iter()
            .map(|(k, v)| Json::Array(vec![Json::String(k.clone()), encode_value(v)]))
            .collect(),
    )
}

fn encode_member(member: &Member) -> Json {
    match member {
        Member::InnerList(list) => serde_json::json!({
            "inner_list": list.value.iter().map(|i| encode_member(&Member::Item(i.clone()))).collect::<Vec<_>>(),
            "params": encode_parameters(&list.parameters),
        }),
        Member::Item(item) => serde_json::json!({
            "item": encode_value(&item.value),
            "params": encode_parameters(&item.parameters),
        }),
        Member::Bare(value) => serde_json::json!({ "bare": encode_value(value) }),
    }
}

fn encode_dictionary(dict: &Dictionary) -> Json {
    serde_json::json!({
        "dictionary": dict
            .iter()
            .map(|(k, v)| Json::Array(vec![Json::String(k.clone()), encode_member(v)]))
            .collect::<Vec<_>>(),
    })
}

fn encode_serialized(input: &Input) -> Json {
    match starry::serialize(input) {
        Ok(Some(text)) => serde_json::json!({ "ok": text }),
        Ok(None) => serde_json::json!({ "nil": true }),
        Err(_) => serde_json::json!({ "serialize_error": true }),
    }
}

fn parse_error() -> Json {
    serde_json::json!({ "parse_error": true })
}

fn dictionary_result(input: &str) -> Json {
    match starry::parse_dictionary(input) {
        Err(_) => parse_error(),
        Ok(dict) => serde_json::json!({
            "parsed": encode_dictionary(&dict),
            "serialized": encode_serialized(&Input::Dictionary(dict.clone())),
        }),
    }
}

fn list_result(input: &str) -> Json {
    match starry::parse_list(input) {
        Err(_) => parse_error(),
        Ok(list) => serde_json::json!({
            "parsed": { "list": list.iter().map(encode_member).collect::<Vec<_>>() },
            "serialized": encode_serialized(&Input::List(list.clone())),
        }),
    }
}

fn item_result(input: &str) -> Json {
    match starry::parse_item(input) {
        Err(_) => parse_error(),
        Ok(item) => serde_json::json!({
            "parsed": encode_member(&Member::Item(item.clone())),
            "serialized": encode_serialized(&Input::Item(item)),
        }),
    }
}

#[test]
fn matches_the_starry_gem_over_the_whole_corpus() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases array");
    assert!(cases.len() >= 100, "corpus shrank: {} cases", cases.len());

    let mut divergences = Vec::new();
    for case in cases {
        let input = case["input"].as_str().expect("input string");
        for (kind, actual) in [
            ("dictionary", dictionary_result(input)),
            ("list", list_result(input)),
            ("item", item_result(input)),
        ] {
            let expected = &case[kind];
            if &actual != expected {
                divergences.push(format!(
                    "{input:?} as {kind}:\n  ruby: {expected}\n  rust: {actual}"
                ));
            }
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergence(s):\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

fn bare_item_result(value: &Value) -> Json {
    match starry::serialize_bare_item(value) {
        Ok(text) => serde_json::json!({ "ok": text }),
        Err(_) => serde_json::json!({ "serialize_error": true }),
    }
}

#[test]
fn matches_the_gem_on_the_serialize_only_corpus() {
    let fixture = fixture();
    let corpus = &fixture["serialize"];
    let mut divergences = Vec::new();

    let floats = corpus["floats"].as_array().expect("floats");
    assert!(floats.len() >= 25);
    for case in floats {
        let bits = u64::from_str_radix(case["bits"].as_str().unwrap(), 16).unwrap();
        let value = Value::Decimal(f64::from_bits(bits));
        let actual = bare_item_result(&value);
        if actual != case["result"] {
            divergences.push(format!(
                "float {} ({}): ruby {} vs rust {actual}",
                case["literal"], case["bits"], case["result"]
            ));
        }
    }

    for (key, build) in [
        (
            "symbols",
            (|s: &str| Value::Token(s.to_string())) as fn(&str) -> Value,
        ),
        ("integers", |s: &str| {
            Value::Integer(s.parse::<i64>().expect("integer literal"))
        }),
    ] {
        for case in corpus[key].as_array().expect("array") {
            let input = case["input"].as_str().unwrap();
            let actual = bare_item_result(&build(input));
            if actual != case["result"] {
                divergences.push(format!(
                    "{key} {input:?}: ruby {} vs rust {actual}",
                    case["result"]
                ));
            }
        }
    }

    for case in corpus["keys"].as_array().expect("keys") {
        let input = case["input"].as_str().unwrap();
        let actual = match starry::serialize_key(input) {
            Ok(text) => serde_json::json!({ "ok": text }),
            Err(_) => serde_json::json!({ "serialize_error": true }),
        };
        if actual != case["result"] {
            divergences.push(format!(
                "key {input:?}: ruby {} vs rust {actual}",
                case["result"]
            ));
        }
    }

    assert!(
        divergences.is_empty(),
        "{} divergence(s):\n{}",
        divergences.len(),
        divergences.join("\n")
    );
}

#[test]
fn serializes_the_shapes_only_the_signature_path_builds() {
    let mut dict = Dictionary::new();
    dict.insert(
        "sig1".to_string(),
        Member::Bare(Value::ByteSequence(b"raw-signature".to_vec())),
    );
    assert_eq!(
        starry::serialize(&Input::Dictionary(dict))
            .unwrap()
            .unwrap(),
        "sig1=:cmF3LXNpZ25hdHVyZQ==:"
    );

    let mut params = Parameters::new();
    params.insert("created".to_string(), Value::Integer(1700000000));
    params.insert("keyid".to_string(), Value::String("k".to_string()));
    let list = InnerList {
        value: vec![
            Item::bare(Value::String("@method".to_string())),
            Item::bare(Value::String("content-digest".to_string())),
        ],
        parameters: params,
    };
    assert_eq!(
        starry::serialize(&Input::List(vec![Member::InnerList(list)]))
            .unwrap()
            .unwrap(),
        r#"("@method" "content-digest");created=1700000000;keyid="k""#
    );
}
