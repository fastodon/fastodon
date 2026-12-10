use crate::support::corpus::unhex_text;
use mastodon::app::lib::plain_text_formatter::to_plain_text;

const FIXTURE: &str = include_str!("fixtures/plain_text_formatter.tsv");

const DEVIATIONS: &[(&str, &str, &str)] = &[
    ("x<math>SECRET</math>y", "xSECRETy", "xy"),
    ("x<svg>SECRET</svg>y", "xSECRETy", "xy"),
    ("x<svg><script>SECRET</script></svg>y", "xSECRETy", "xy"),
    ("x<math><style>SECRET</style></math>y", "xSECRETy", "xy"),
    ("x<svg><iframe>SECRET</iframe></svg>y", "xSECRETy", "xy"),
    ("<svg><desc>d</desc></svg>", "d", ""),
    ("<math><mi>m</mi></math>", "m", ""),
    ("<p><svg>in-p</svg></p>", "in-p", ""),
    (
        "<svg>a<foreignObject><p>b</p></foreignObject>c</svg>",
        "ab\nc",
        "",
    ),
    ("x<math>SECRET", "xSECRET", "x"),
    ("x<svg>SECRET", "xSECRET", "x"),
    ("x<math attr='v'>SECRET</math>y", "xSECRETy", "xy"),
    ("x<svg attr='v'>SECRET</svg>y", "xSECRETy", "xy"),
    ("x<math><mtext>SECRET</mtext></math>y", "xSECRETy", "xy"),
    ("x<svg><desc>SECRET</desc></svg>y", "xSECRETy", "xy"),
    (
        "x<svg><foreignObject><p>SECRET</p></foreignObject></svg>y",
        "xSECRET\ny",
        "xy",
    ),
    ("x<SVG>SECRET</SVG>y", "xSECRETy", "xy"),
    ("x<MATH>SECRET</MATH>y", "xSECRETy", "xy"),
];

#[test]
fn matches_ruby_except_for_declared_deviations() {
    let mut checked = 0;
    let mut mismatches = Vec::new();
    let mut deviations_seen = vec![false; DEVIATIONS.len()];

    for (line_number, line) in FIXTURE.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }

        let mut columns = line.split('\t');
        let local = columns.next().expect("local column") == "1";
        let input = unhex_text(columns.next().expect("input column"));
        let expected = unhex_text(columns.next().expect("output column"));

        assert!(
            !expected.starts_with("!ERROR:"),
            "line {}: Ruby raised for {input:?}: {expected}",
            line_number + 1
        );

        let actual = to_plain_text(&input, local);
        checked += 1;

        if actual == expected {
            continue;
        }

        let declared = DEVIATIONS.iter().position(|(deviation_input, ruby, ours)| {
            !local && *deviation_input == input && *ruby == expected && *ours == actual
        });

        match declared {
            Some(index) => deviations_seen[index] = true,
            None => mismatches.push(format!(
                "  local={local} input {input:?}\n    ruby: {expected:?}\n    rust: {actual:?}"
            )),
        }
    }

    assert!(checked > 150, "fixture looks truncated: {checked} cases");

    assert!(
        mismatches.is_empty(),
        "{} of {checked} cases diverge from Ruby without being declared:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );

    let stale: Vec<_> = DEVIATIONS
        .iter()
        .zip(&deviations_seen)
        .filter(|(_, seen)| !**seen)
        .map(|((input, _, _), _)| *input)
        .collect();

    assert!(
        stale.is_empty(),
        "declared deviations no longer occur (remove them): {stale:?}"
    );

    eprintln!(
        "verified {checked} cases against Ruby ({} declared deviations)",
        DEVIATIONS.len()
    );
}
