use mastodon::app::lib::webhooks_payload_renderer::{
    is_property_char, parse_path, scan, DocumentError, GetError, PayloadRenderer, Segment,
};
use mastodon::vendor::ruby_json::{self, Node};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/payload_renderer.json")).expect("valid JSON")
}

fn codepoints() -> impl Iterator<Item = u32> {
    (0..=0x10FFFFu32).filter(|codepoint| !(0xD800..=0xDFFF).contains(codepoint))
}

#[test]
fn the_expression_regexp_is_the_one_this_scanner_reproduces() {
    let f = fixture();
    assert_eq!(
        f["expression_regexp_source"].as_str().unwrap(),
        "\n    \\{\\{\n      [a-z_]+\n      (\\.\n        ([a-z_]+|[0-9]+)\n      )*\n    \\}\\}\n  "
    );
    assert_eq!(f["expression_regexp_options"].as_i64().unwrap(), 3);
    assert_eq!(f["int_regex_source"].as_str().unwrap(), "[0-9]+");
}

#[test]
fn the_case_insensitive_property_class_is_the_measured_codepoint_set() {
    let f = fixture();
    let expected: Vec<u32> = f["property_name_codepoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_u64().unwrap() as u32)
        .collect();
    let actual: Vec<u32> = codepoints()
        .filter(|codepoint| is_property_char(char::from_u32(*codepoint).unwrap()))
        .collect();
    assert_eq!(actual, expected);
    assert!(expected.contains(&0x017F) && expected.contains(&0x212A));
}

#[test]
fn the_case_insensitive_index_class_is_ascii_digits_only() {
    let f = fixture();
    let expected: Vec<u32> = f["array_index_codepoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_u64().unwrap() as u32)
        .collect();
    let actual: Vec<u32> = codepoints()
        .filter(|codepoint| char::from_u32(*codepoint).unwrap().is_ascii_digit())
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn every_expression_scan_matches_ruby_gsub() {
    let f = fixture();
    for case in f["regex_cases"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let expected: Vec<(usize, String)> = case["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["begin"].as_u64().unwrap() as usize,
                    entry["text"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let actual: Vec<(usize, String)> = scan(input)
            .into_iter()
            .map(|found| (found.begin, found.text))
            .collect();
        assert_eq!(actual, expected, "scan({input:?})");
    }
}

#[test]
fn every_parse_path_matches_ruby() {
    let f = fixture();
    for case in f["path_cases"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let expected: Vec<Segment> = case["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| match entry.get("int") {
                Some(value) => {
                    let value = value.as_str().unwrap().to_owned();
                    let as_long = value.parse::<i64>().ok();
                    Segment::Index { value, as_long }
                }
                None => Segment::Name(entry["str"].as_str().unwrap().to_owned()),
            })
            .collect();
        assert_eq!(parse_path(input), expected, "parse_path({input:?})");
    }
}

#[test]
fn every_json_scalar_round_trips_through_the_gems_generator() {
    let f = fixture();
    for case in f["json_cases"].as_array().unwrap() {
        let literal = case["literal"].as_str().unwrap();
        let expected = case["generated"]["ok"].as_str().unwrap();
        let node = ruby_json::parse(literal).unwrap_or_else(|e| panic!("parse({literal:?}): {e}"));
        assert_eq!(
            ruby_json::generate(&node).unwrap(),
            expected,
            "generate(parse({literal:?}))"
        );
    }
}

#[test]
fn every_float_bit_pattern_matches_the_gems_fpconv_writer() {
    let f = fixture();
    let rows = f["float_sweep"].as_array().unwrap();
    assert!(rows.len() > 20_000, "sweep is {} rows", rows.len());
    for case in rows {
        let bits = u64::from_str_radix(case["bits"].as_str().unwrap(), 16).unwrap();
        let expected = case["generated"].as_str().unwrap();
        assert_eq!(
            ruby_json::float_to_json(f64::from_bits(bits)),
            expected,
            "float_to_json(bits {:016x})",
            bits
        );
    }
}

#[test]
fn every_control_character_escapes_the_way_the_gem_escapes_it() {
    let f = fixture();
    for case in f["escape_sweep"].as_array().unwrap() {
        let codepoint = case["codepoint"].as_u64().unwrap() as u32;
        let expected = case["generated"].as_str().unwrap();
        let node = Node::Str(char::from_u32(codepoint).unwrap().to_string());
        assert_eq!(
            ruby_json::generate(&node).unwrap(),
            expected,
            "escape U+{codepoint:04X}"
        );
    }
}

#[test]
fn every_parse_probe_agrees_including_the_nesting_and_syntax_refusals() {
    let f = fixture();
    for case in f["parse_probes"].as_array().unwrap() {
        let literal = case["literal"].as_str().unwrap();
        let result = ruby_json::parse(literal).and_then(|node| {
            ruby_json::generate(&node).map_err(|e| ruby_json::ParseError::Parser(e.to_string()))
        });
        match case["result"]["ok"].as_str() {
            Some(expected) => assert_eq!(
                result.as_deref().unwrap_or_else(|_| panic!(
                    "parse({literal:?}) should have succeeded: {result:?}"
                )),
                expected
            ),
            None => assert!(
                result.is_err(),
                "parse({literal:?}) should have failed: {result:?}"
            ),
        }
    }
}

#[test]
fn only_a_json_object_constructs_a_renderer() {
    let f = fixture();
    for case in f["document_cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let json = case["json"].as_str().unwrap();
        let built = PayloadRenderer::new(json);
        match case["construct"]["ok"].as_str() {
            Some(_) => assert!(built.is_ok(), "{name} should construct: {built:?}"),
            None => {
                let error = built.expect_err(&format!("{name} should not construct"));
                let message = case["construct"]["message"].as_str().unwrap();
                match case["construct"]["error"].as_str().unwrap() {
                    "NoMethodError" => assert_eq!(
                        error,
                        DocumentError::NotAnObject(
                            message.rsplit_once(" for ").unwrap().1.to_string().leak()
                        ),
                        "{name}"
                    ),
                    "JSON::ParserError" => {
                        assert!(matches!(error, DocumentError::Parse(_)), "{name}")
                    }
                    other => panic!("{name}: unexpected error class {other}"),
                }
            }
        }
    }
}

fn traverser_for(f: &Value, name: &str) -> PayloadRenderer {
    let json = f["document_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == name)
        .unwrap()["json"]
        .as_str()
        .unwrap();
    PayloadRenderer::new(json).expect("document constructs")
}

#[test]
fn every_get_matches_ruby_including_the_five_raises() {
    let f = fixture();
    let mut raises = 0;
    for case in f["get_cases"].as_array().unwrap() {
        let document = case["document"].as_str().unwrap();
        let path = case["path"].as_str().unwrap();
        let renderer = traverser_for(&f, document);
        let actual = renderer.traverser().get(path);
        match case["result"]["ok"].as_str() {
            Some(expected) => assert_eq!(
                actual.as_deref().unwrap(),
                expected,
                "{document}.get({path:?})"
            ),
            None => {
                raises += 1;
                let message = case["result"]["message"].as_str().unwrap();
                let error = actual.expect_err(&format!("{document}.get({path:?}) should raise"));
                assert_eq!(error.to_string(), message, "{document}.get({path:?})");
            }
        }
    }
    assert_eq!(raises, 35);
}

#[test]
fn every_render_matches_ruby_where_ruby_survives() {
    let f = fixture();
    let mut crashes = 0;
    for case in f["render_cases"].as_array().unwrap() {
        let document = case["document"].as_str().unwrap();
        let template = case["template"].as_str().unwrap();
        let renderer = traverser_for(&f, document);
        let actual = renderer.render(template);
        match case["result"]["ok"].as_str() {
            Some(expected) => assert_eq!(actual, expected, "{document}.render({template:?})"),
            None => {
                crashes += 1;
                assert_eq!(
                    actual, "null",
                    "{document}.render({template:?}) is the fixed value"
                );
            }
        }
    }
    assert_eq!(crashes, 9);
}

#[test]
fn a_template_whose_path_upstream_cannot_dig_renders_a_miss_not_a_crash() {
    let renderer = PayloadRenderer::new(
        r#"{"object":{"username":"alice","id":109,"bot":false,"fields":[{"name":"a"}]}}"#,
    )
    .unwrap();

    assert_eq!(
        renderer.render("before {{object.username.x}} after"),
        "before null after"
    );
    assert_eq!(
        renderer.render("{{object.fields.name}}|{{object.fields.0.name}}"),
        "null|a"
    );
    assert_eq!(renderer.render("{{object.id.x}}"), "null");
    assert_eq!(renderer.render("{{object.bot.x}}"), "null");
    assert_eq!(
        renderer.render("{{object.fields.99999999999999999999}}"),
        "null"
    );

    assert_eq!(
        renderer.traverser().get("object.username.x"),
        Err(GetError::NotDiggable("String"))
    );
    assert_eq!(
        renderer.traverser().get("object.fields.name"),
        Err(GetError::ArrayNameIndex)
    );
    assert_eq!(
        renderer
            .traverser()
            .get("object.fields.99999999999999999999"),
        Err(GetError::ArrayBignumIndex)
    );
    assert_eq!(renderer.traverser().get(""), Err(GetError::EmptyPath));
}

#[test]
fn a_document_that_is_not_a_json_object_is_refused_instead_of_crashing_the_worker() {
    assert!(matches!(
        PayloadRenderer::new("[1,2]"),
        Err(DocumentError::NotAnObject("an instance of Array"))
    ));
    assert!(matches!(
        PayloadRenderer::new("null"),
        Err(DocumentError::NotAnObject("nil"))
    ));
    assert!(matches!(
        PayloadRenderer::new("{"),
        Err(DocumentError::Parse(_))
    ));
}
