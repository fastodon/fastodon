use mastodon::support::color_extractor as ce;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/color_extractor.json")).expect("valid JSON")
}

fn rgb(v: &Value) -> ce::Rgb {
    let a = v.as_array().unwrap();
    ce::Rgb::new(f(&a[0]), f(&a[1]), f(&a[2]))
}

fn f(v: &Value) -> f64 {
    v.as_str().unwrap().parse().unwrap()
}

fn i(v: &Value) -> i64 {
    v.as_i64().unwrap()
}

#[test]
fn between_is_bit_exact() {
    for case in fixture()["between"].as_array().unwrap() {
        let got = ce::color_diff_between(&rgb(&case["a"]), &rgb(&case["b"]));
        assert_eq!(
            got,
            f(&case["d"]),
            "between({:?}, {:?})",
            case["a"],
            case["b"]
        );
    }
}

#[test]
fn contrast_is_bit_exact() {
    for case in fixture()["contrast"].as_array().unwrap() {
        let got = ce::w3c_contrast(&rgb(&case["a"]), &rgb(&case["b"]));
        assert_eq!(
            got,
            f(&case["c"]),
            "contrast({:?}, {:?})",
            case["a"],
            case["b"]
        );
    }
}

#[test]
fn rgb_to_hsl_matches() {
    for case in fixture()["rgb_to_hsl"].as_array().unwrap() {
        let c = rgb(&case["rgb"]);
        let got = ce::rgb_to_hsl(c.r, c.g, c.b);
        let exp = case["hsl"].as_array().unwrap();
        assert_eq!(
            got,
            [i(&exp[0]), i(&exp[1]), i(&exp[2])],
            "rgb_to_hsl({:?})",
            case["rgb"]
        );
    }
}

#[test]
fn hsl_to_rgb_matches() {
    for case in fixture()["hsl_to_rgb"].as_array().unwrap() {
        let hsl = case["hsl"].as_array().unwrap();
        let got = ce::hsl_to_rgb(i(&hsl[0]) as f64, i(&hsl[1]) as f64, i(&hsl[2]) as f64);
        let exp = case["rgb"].as_array().unwrap();
        assert_eq!(
            got,
            [i(&exp[0]), i(&exp[1]), i(&exp[2])],
            "hsl_to_rgb({:?})",
            case["hsl"]
        );
    }
}

#[test]
fn lighten_or_darken_matches() {
    for case in fixture()["lighten_or_darken"].as_array().unwrap() {
        let expected = rgb(&case["result"]);
        let c = rgb(&case["rgb"]);
        let by = i(&case["by"]);
        let hsl = ce::rgb_to_hsl(c.r, c.g, c.b);
        let light = if hsl[2] < 50 {
            100.min(hsl[2] + by)
        } else {
            0.max(hsl[2] - by)
        };
        let out = ce::hsl_to_rgb(hsl[0] as f64, hsl[1] as f64, light as f64);
        assert_eq!(
            [out[0] as f64, out[1] as f64, out[2] as f64],
            [expected.r, expected.g, expected.b],
            "lighten_or_darken({:?}, {})",
            case["rgb"],
            by
        );
    }
}

#[test]
fn rgb_to_hex_matches() {
    for case in fixture()["rgb_to_hex"].as_array().unwrap() {
        assert_eq!(
            ce::rgb_to_hex(&rgb(&case["rgb"])),
            case["hex"].as_str().unwrap(),
            "rgb_to_hex({:?})",
            case["rgb"]
        );
    }
}

#[test]
fn rgb_from_hist_xy_matches() {
    for case in fixture()["rgb_from_hist_xy"].as_array().unwrap() {
        let got = ce::rgb_from_hist_xy(i(&case["x"]), i(&case["y"]));
        let exp = rgb(&case["rgb"]);
        assert_eq!(
            [got.r, got.g, got.b],
            [exp.r, exp.g, exp.b],
            "hist_xy {:?}",
            case
        );
    }
}

#[test]
fn make_decision_matches() {
    for case in fixture()["make"].as_array().unwrap() {
        let bg: Vec<ce::Rgb> = case["background_palette"]
            .as_array()
            .unwrap()
            .iter()
            .map(rgb)
            .collect();
        let fg: Vec<ce::Rgb> = case["foreground_palette"]
            .as_array()
            .unwrap()
            .iter()
            .map(rgb)
            .collect();
        let got = ce::extract_colors(&bg, &fg);
        match &case["colors"] {
            Value::Null => assert!(got.is_none(), "expected no colors for {:?}", case),
            Value::Object(o) => {
                let c = got.expect("expected colors");
                assert_eq!(
                    c.background,
                    o["background"].as_str().unwrap(),
                    "background"
                );
                assert_eq!(
                    c.foreground,
                    o["foreground"].as_str().unwrap(),
                    "foreground"
                );
                assert_eq!(c.accent, o["accent"].as_str().unwrap(), "accent");
            }
            other => panic!("unexpected colors {other:?}"),
        }
    }
}
