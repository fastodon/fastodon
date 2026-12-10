use crate::support::corpus::boolean;
use mastodon::app::lib::activitypub_tag_manager as tm;
use mastodon::app::lib::tag_manager::TagManager;
use mastodon::models::status::Visibility;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn all_rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
}

fn rows(name: &str) -> Vec<Vec<String>> {
    all_rows(name)
        .into_iter()
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .collect()
}

fn render(addressed: &[tm::Addressed]) -> Vec<String> {
    addressed
        .iter()
        .map(|entry| match entry.recipient {
            tm::Recipient::Public => tm::PUBLIC_COLLECTION.to_owned(),
            tm::Recipient::Actor(id) => format!("acct:{id}"),
            tm::Recipient::Followers(id) => format!("followers:{id}"),
        })
        .collect()
}

fn expected_list(cell: &str) -> Vec<String> {
    serde_json::from_str::<Value>(cell)
        .unwrap_or_else(|error| panic!("{cell:?}: {error}"))
        .as_array()
        .expect("an array")
        .iter()
        .map(|value| value.as_str().expect("a string").to_owned())
        .collect()
}

#[test]
fn public_collection_matches_ruby() {
    let header = all_rows("ap_tag_public_collection.tsv");
    assert_eq!(header[0][1], tm::CONTEXT);
    assert_eq!(header[1][1], tm::PUBLIC_COLLECTION);

    for row in rows("ap_tag_public_collection.tsv") {
        let uri = (row[0] != "<nil>").then(|| row[0].as_str());

        assert_eq!(
            tm::public_collection(uri),
            boolean(&row[1]),
            "public_collection?({:?})",
            row[0]
        );
    }
}

#[test]
fn the_audience_matches_ruby() {
    let corpus = rows("ap_tag_audience.tsv");
    assert_eq!(corpus.len(), 120, "the sweep is no longer exhaustive");

    let mentions = [
        tm::AudienceAccount {
            id: 11,
            group: false,
        },
        tm::AudienceAccount {
            id: 12,
            group: true,
        },
    ];

    let subset = |ids: &str| -> Vec<tm::AudienceAccount> {
        if ids.is_empty() {
            return Vec::new();
        }

        ids.split('|')
            .map(|id| {
                let id: i64 = id.parse().expect("an id");
                *mentions
                    .iter()
                    .find(|account| account.id == id)
                    .expect("a mentioned account")
            })
            .collect()
    };

    let mut public_in_cc = 0;

    for row in &corpus {
        let followers = subset(&row[3]);
        let requesters = subset(&row[4]);

        let status = tm::StatusAudience {
            visibility: Visibility::from_name(&row[0]).expect("a visibility"),
            account_id: 1,
            account_silenced: boolean(&row[1]),
            reblog_account_id: boolean(&row[2]).then_some(2),
            mentions: &mentions,
            silenced_followers: &followers,
            follow_requesters: &requesters,
        };

        let context = format!(
            "{} silenced={} reblog={} followers=[{}] requests=[{}]",
            row[0], row[1], row[2], row[3], row[4]
        );

        assert_eq!(
            render(&tm::to(&status)),
            expected_list(&row[5]),
            "to — {context}"
        );
        assert_eq!(
            render(&tm::cc(&status)),
            expected_list(&row[6]),
            "cc — {context}"
        );

        if expected_list(&row[6])
            .iter()
            .any(|entry| entry == tm::PUBLIC_COLLECTION)
        {
            public_in_cc += 1;
        }
    }

    assert_eq!(public_in_cc, 24, "the unlisted cc branch changed");
}

#[test]
fn non_distributable_statuses_never_reach_the_public_collection() {
    let corpus = rows("ap_tag_audience.tsv");

    let mut checked = 0;

    for row in &corpus {
        let visibility = Visibility::from_name(&row[0]).expect("a visibility");

        if visibility.is_distributable() {
            continue;
        }

        for cell in [&row[5], &row[6]] {
            assert!(
                !expected_list(cell)
                    .iter()
                    .any(|entry| entry == tm::PUBLIC_COLLECTION),
                "{} leaked to the public collection: {cell}",
                row[0]
            );
        }

        checked += 1;
    }

    assert!(checked > 60, "only {checked} non-distributable rows");
}

#[test]
fn silencing_only_ever_narrows_the_audience() {
    let corpus = rows("ap_tag_audience.tsv");
    let mut compared = 0;

    for row in corpus.iter().filter(|row| boolean(&row[1])) {
        let open = corpus
            .iter()
            .find(|other| {
                other[0] == row[0]
                    && other[1] == "false"
                    && other[2] == row[2]
                    && other[3] == row[3]
                    && other[4] == row[4]
            })
            .expect("a matching unsilenced row");

        for (silenced_cell, open_cell) in [(&row[5], &open[5]), (&row[6], &open[6])] {
            let silenced = expected_list(silenced_cell);
            let unsilenced = expected_list(open_cell);

            for entry in &silenced {
                assert!(
                    unsilenced.contains(entry),
                    "{}: silencing ADDED {entry}",
                    row[0]
                );
            }
        }

        compared += 1;
    }

    assert_eq!(compared, 60, "half the sweep should be silenced");
}

#[test]
fn local_uri_matches_ruby() {
    let header = all_rows("ap_tag_local_uri.tsv");
    assert_eq!(header[0][0], "# local_domain");

    let tag_manager = TagManager::new(header[0][1].clone(), header[1][1].clone());

    let corpus = rows("ap_tag_local_uri.tsv");
    assert!(corpus.len() > 10, "corpus shrank to {}", corpus.len());

    let mut local = 0;

    for row in &corpus {
        let uri = (row[0] != "<nil>").then(|| row[0].as_str());

        if row[1].contains("Error") {
            continue;
        }

        assert_eq!(
            tm::local_uri(uri, &tag_manager),
            boolean(&row[1]),
            "local_uri?({:?})",
            row[0]
        );

        if boolean(&row[1]) {
            local += 1;
        }
    }

    assert!(
        local >= 3,
        "only {local} URIs were local; the corpus is weak"
    );
}
