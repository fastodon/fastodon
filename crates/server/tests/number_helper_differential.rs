use std::collections::BTreeMap;

use mastodon::vendor::number_helper::{
    human_options_for_locale, number_to_human, number_to_human_for_locale, number_with_delimiter,
    number_with_delimiter_for_locale, HumanOptions, HumanProfile,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/number_helper.json")).expect("valid JSON")
}

fn human_options(o: &Value) -> HumanOptions {
    let mut units = BTreeMap::new();
    for (k, val) in o["units"].as_object().unwrap() {
        units.insert(k.parse::<i32>().unwrap(), val.as_str().unwrap().to_string());
    }
    HumanOptions {
        precision: o["precision"].as_i64().unwrap(),
        significant: o["significant"].as_bool().unwrap(),
        strip_insignificant_zeros: o["strip_insignificant_zeros"].as_bool().unwrap(),
        format: o["format"].as_str().unwrap().to_string(),
        separator: o["separator"].as_str().unwrap().to_string(),
        delimiter: o["delimiter"].as_str().unwrap().to_string(),
        units,
        plural_units: BTreeMap::new(),
        plural_rule: mastodon::vendor::number_helper::PluralRule::Other,
    }
}

#[test]
fn number_to_human_matches_rails() {
    let fx = fixture();
    for profile in fx["profiles"].as_array().unwrap() {
        let opts = human_options(&profile["human_options"]);
        let loc = profile["locale"].as_str().unwrap();
        let name = profile["profile"].as_str().unwrap();
        let runtime_profile = if name == "significant_true" {
            HumanProfile::Significant
        } else {
            HumanProfile::Default
        };
        let runtime_options =
            human_options_for_locale(loc, runtime_profile).expect("generated locale options");
        assert_eq!(runtime_options.precision, opts.precision);
        assert_eq!(runtime_options.significant, opts.significant);
        assert_eq!(runtime_options.format, opts.format);
        assert_eq!(runtime_options.separator, opts.separator);
        assert_eq!(runtime_options.units, opts.units);
        for case in profile["human"].as_array().unwrap() {
            let n = case["n"].as_i64().unwrap();
            assert_eq!(
                number_to_human(n, &opts),
                case["out"].as_str().unwrap(),
                "number_to_human({n}) locale={loc} profile={name}"
            );
            assert_eq!(
                number_to_human_for_locale(n, loc, runtime_profile).as_deref(),
                case["out"].as_str(),
                "runtime number_to_human({n}) locale={loc} profile={name}"
            );
        }
    }
}

#[test]
fn number_with_delimiter_matches_rails() {
    let fx = fixture();
    for profile in fx["profiles"].as_array().unwrap() {
        let sep = profile["delimiter_options"]["separator"].as_str().unwrap();
        let del = profile["delimiter_options"]["delimiter"].as_str().unwrap();
        for case in profile["delimiter"].as_array().unwrap() {
            let n = case["n"].as_i64().unwrap();
            assert_eq!(
                number_with_delimiter(n, sep, del),
                case["out"].as_str().unwrap(),
                "number_with_delimiter({n})"
            );
            assert_eq!(
                number_with_delimiter_for_locale(n, profile["locale"].as_str().unwrap()).as_deref(),
                case["out"].as_str(),
                "runtime number_with_delimiter({n})"
            );
        }
    }
}

#[test]
fn runtime_options_match_every_rails_locale() {
    let profiles: Value =
        serde_json::from_str(include_str!("fixtures/number_helper_all_locales.json"))
            .expect("valid all-locale fixture");
    let profiles = profiles.as_array().unwrap();
    assert!(profiles.len() > 190, "locale profile table shrank");

    for profile in profiles {
        let locale = profile["locale"].as_str().unwrap();
        let profile_kind = if profile["profile"] == "significant_true" {
            HumanProfile::Significant
        } else {
            HumanProfile::Default
        };
        for value in profile["values"].as_array().unwrap() {
            let number = value["number"].as_i64().unwrap();
            assert_eq!(
                number_to_human_for_locale(number, locale, profile_kind).as_deref(),
                value["human"].as_str(),
                "human locale={locale} number={number}"
            );
            assert_eq!(
                number_with_delimiter_for_locale(number, locale).as_deref(),
                value["delimited"].as_str(),
                "delimited locale={locale} number={number}"
            );
        }
    }
}
