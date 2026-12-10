use mastodon::app::lib::annual_report_archetype::{archetype, Archetype};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
}

fn parse_archetype(name: &str) -> Archetype {
    match name {
        "lurker" => Archetype::Lurker,
        "booster" => Archetype::Booster,
        "pollster" => Archetype::Pollster,
        "replier" => Archetype::Replier,
        "oracle" => Archetype::Oracle,
        other => panic!("unknown archetype {other:?}"),
    }
}

#[test]
fn archetype_matches_ruby() {
    let corpus = rows("annual_report_archetype.tsv");
    assert!(corpus.len() > 100, "corpus shrank to {}", corpus.len());

    let mut seen = std::collections::HashSet::new();

    for row in &corpus {
        let standalone: i64 = row[0].parse().expect("standalone_count");
        let replies: i64 = row[1].parse().expect("replies_count");
        let reblogs: i64 = row[2].parse().expect("reblogs_count");
        let polls: i64 = row[3].parse().expect("polls_count");
        let expected = parse_archetype(&row[4]);

        let got = archetype(standalone, replies, reblogs, polls);
        assert_eq!(
            got, expected,
            "archetype(standalone={standalone}, replies={replies}, reblogs={reblogs}, polls={polls}): \
             got {got:?}, ruby said {expected:?}"
        );

        seen.insert(expected);
    }

    for expected in [
        Archetype::Lurker,
        Archetype::Booster,
        Archetype::Pollster,
        Archetype::Replier,
        Archetype::Oracle,
    ] {
        assert!(seen.contains(&expected), "no corpus row hit {expected:?}");
    }
}

#[test]
fn lurker_takes_precedence_regardless_of_ratios() {
    assert_eq!(archetype(0, 0, 112, 1000), Archetype::Lurker);
    assert_eq!(archetype(0, 0, 113, 1000), Archetype::Booster);
}

#[test]
fn every_boundary_is_strict() {
    assert_eq!(archetype(50, 0, 100, 0), Archetype::Oracle);
    assert_eq!(archetype(50, 0, 101, 0), Archetype::Booster);

    assert_eq!(archetype(200, 0, 0, 20), Archetype::Oracle);
    assert_eq!(archetype(200, 0, 0, 21), Archetype::Pollster);

    assert_eq!(archetype(50, 100, 0, 0), Archetype::Oracle);
    assert_eq!(archetype(50, 101, 0, 0), Archetype::Replier);

    assert_eq!(archetype(38, 38, 37, 0), Archetype::Oracle);
    assert_eq!(archetype(37, 38, 37, 0), Archetype::Lurker);
}

#[test]
fn the_tenth_comparison_uses_the_same_float_imprecision_as_ruby() {
    assert_eq!(3.0_f64 * 0.1, 0.30000000000000004);
    assert_eq!(7.0_f64 * 0.1, 0.7000000000000001);

    assert_eq!(archetype(113, 0, 0, 11), Archetype::Oracle);
    assert_eq!(archetype(113, 0, 0, 12), Archetype::Pollster);
}

#[test]
fn branch_order_precedence_matches_ruby() {
    assert_eq!(archetype(50, 101, 101, 6), Archetype::Booster);

    assert_eq!(archetype(50, 101, 50, 6), Archetype::Pollster);
}

#[test]
fn zero_standalone_only_reaches_pollster_via_precedence() {
    assert_eq!(archetype(0, 0, 113, 0), Archetype::Booster);
    assert_eq!(archetype(0, 113, 0, 0), Archetype::Replier);
    assert_eq!(archetype(0, 113, 0, 1), Archetype::Pollster);
}
