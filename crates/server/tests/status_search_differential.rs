use crate::support::corpus::boolean;
use crate::support::corpus::unhex_text;
use mastodon::models::status_search::{searchable_properties, searchable_text};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

#[test]
fn searchable_text_matches_ruby() {
    for row in rows("status_searchable_text.tsv") {
        let spoiler = unhex_text(&row[0]);
        let text = unhex_text(&row[1]);
        let local = boolean(&row[2]);

        let poll: Option<Vec<String>> = if row[3] == "<nil>" {
            None
        } else {
            Some(row[3].split(',').map(unhex_text).collect())
        };

        let media: Vec<Option<String>> = if row[4].is_empty() {
            Vec::new()
        } else {
            row[4]
                .split('|')
                .map(|cell| {
                    if cell == "<nil>" {
                        None
                    } else {
                        Some(unhex_text(cell))
                    }
                })
                .collect()
        };

        let expected = unhex_text(&row[5]);

        assert_eq!(
            searchable_text(&spoiler, &text, local, poll.as_deref(), &media),
            expected,
            "searchable_text for text={text:?} local={local} poll={poll:?} media={media:?}",
        );
    }
}

#[test]
fn searchable_properties_matches_ruby() {
    for row in rows("status_searchable_properties.tsv") {
        let media_types: Vec<&str> = if row[0] == "<none>" {
            Vec::new()
        } else {
            row[0].split(',').collect()
        };
        let with_poll = boolean(&row[1]);
        let with_preview_card = boolean(&row[2]);
        let preview_card_video = boolean(&row[3]);
        let sensitive = boolean(&row[4]);
        let reply = boolean(&row[5]);
        let with_quote = boolean(&row[6]);

        let expected: Vec<&str> = if row[7] == "<none>" {
            Vec::new()
        } else {
            row[7].split(',').collect()
        };

        assert_eq!(
            searchable_properties(
                &media_types,
                with_poll,
                with_preview_card,
                preview_card_video,
                sensitive,
                reply,
                with_quote,
            ),
            expected,
            "searchable_properties for {row:?}",
        );
    }
}
