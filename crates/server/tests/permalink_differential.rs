use crate::support::corpus::optional_text;
use mastodon::app::lib::permalink_redirector::{
    AccountRecord, CollectionRecord, PermalinkRedirector, Records, StatusRecord,
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/permalink_redirector.tsv"
);

const LOCAL_DOMAIN: &str = "local.test";

fn cast_id(value: &str) -> i64 {
    let digits: String = value
        .trim_start()
        .chars()
        .enumerate()
        .take_while(|(index, character)| {
            character.is_ascii_digit() || (*index == 0 && matches!(character, '-' | '+'))
        })
        .map(|(_, character)| character)
        .collect();

    digits.parse().unwrap_or(0)
}

fn account(id: &str, local: bool, suspended: bool, url: Option<&str>, uri: &str) -> AccountRecord {
    AccountRecord {
        id: id.to_owned(),
        local,
        suspended,
        url: url.map(str::to_owned),
        uri: Some(uri.to_owned()),
    }
}

fn alice() -> AccountRecord {
    account(
        "2",
        false,
        false,
        Some("https://example.com/@alice"),
        "https://example.com/users/alice",
    )
}

fn suspended() -> AccountRecord {
    account(
        "3",
        false,
        true,
        Some("https://example.com/@bob"),
        "https://example.com/users/bob",
    )
}

fn local_account() -> AccountRecord {
    account(
        "4",
        true,
        false,
        Some("https://local/@carol"),
        "https://local/users/carol",
    )
}

fn no_url() -> AccountRecord {
    account("5", false, false, None, "https://example.com/users/dave")
}

fn erin() -> AccountRecord {
    account(
        "6",
        false,
        false,
        Some("https://example.com/@erin"),
        "https://example.com/users/erin",
    )
}

struct StubRecords;

impl Records for StubRecords {
    async fn status(&self, id: &str) -> mastodon::error::AppResult<Option<StatusRecord>> {
        let build = |id: &str,
                     distributable,
                     local,
                     account_suspended,
                     url: Option<&str>,
                     uri: Option<&str>| {
            Some(StatusRecord {
                id: id.to_owned(),
                distributable,
                local,
                account_suspended,
                url: url.map(str::to_owned),
                uri: uri.map(str::to_owned),
            })
        };

        Ok(match cast_id(id) {
            123 => build(
                "123",
                true,
                false,
                Some(false),
                Some("https://example.com/status-123"),
                Some("https://example.com/s/123"),
            ),
            124 => build(
                "124",
                false,
                false,
                Some(false),
                None,
                Some("https://example.com/s/124"),
            ),
            125 => build(
                "125",
                true,
                true,
                Some(false),
                Some("https://local/status-125"),
                Some("https://local/s/125"),
            ),
            126 => build(
                "126",
                true,
                false,
                Some(true),
                Some("https://example.com/status-126"),
                Some("https://example.com/s/126"),
            ),
            127 => build(
                "127",
                true,
                false,
                None,
                Some("https://example.com/status-127"),
                Some("https://example.com/s/127"),
            ),
            128 => build(
                "128",
                true,
                false,
                Some(false),
                None,
                Some("https://example.com/s/128"),
            ),
            129 => build(
                "129",
                true,
                false,
                Some(false),
                Some("https://example.com/status-129"),
                None,
            ),
            130 => build("130", true, false, Some(false), None, None),
            _ => None,
        })
    }

    async fn account_by_id(&self, id: &str) -> mastodon::error::AppResult<Option<AccountRecord>> {
        Ok(match cast_id(id) {
            2 => Some(alice()),
            3 => Some(suspended()),
            4 => Some(local_account()),
            5 => Some(no_url()),
            6 => Some(erin()),
            _ => None,
        })
    }

    async fn account_by_handle(
        &self,
        username: Option<&str>,
        domain: Option<&str>,
    ) -> mastodon::error::AppResult<Option<AccountRecord>> {
        Ok(match (username, domain) {
            (Some("alice"), Some("example.com")) => Some(alice()),
            (Some("bob"), Some("example.com")) => Some(suspended()),
            (Some("carol"), None) => Some(local_account()),
            (Some("dave"), Some("example.com")) => Some(no_url()),
            (Some("erin"), None) => Some(erin()),
            _ => None,
        })
    }

    async fn collection(&self, id: &str) -> mastodon::error::AppResult<Option<CollectionRecord>> {
        let build = |id: &str, local, account_suspended, url: Option<&str>, uri: &str| {
            Some(CollectionRecord {
                id: id.to_owned(),
                local,
                account_suspended,
                url: url.map(str::to_owned),
                uri: Some(uri.to_owned()),
            })
        };

        Ok(match cast_id(id) {
            10 => build(
                "10",
                false,
                Some(false),
                Some("https://example.com/c/10"),
                "https://example.com/col/10",
            ),
            11 => build(
                "11",
                true,
                Some(false),
                Some("https://local/c/11"),
                "https://local/col/11",
            ),
            12 => build(
                "12",
                false,
                Some(true),
                Some("https://example.com/c/12"),
                "https://example.com/col/12",
            ),
            13 => build("13", false, None, None, "https://example.com/col/13"),
            _ => None,
        })
    }

    fn local_domain(&self, domain: Option<&str>) -> bool {
        match domain {
            None => true,
            Some(domain) => {
                let trimmed = domain.strip_suffix('/').unwrap_or(domain);
                trimmed.len() == LOCAL_DOMAIN.len() && trimmed.eq_ignore_ascii_case(LOCAL_DOMAIN)
            }
        }
    }

    fn redirect_account_path(&self, id: &str) -> String {
        format!("/redirect/accounts/{id}")
    }

    fn redirect_status_path(&self, id: &str) -> String {
        format!("/redirect/statuses/{id}")
    }

    fn redirect_collection_path(&self, id: &str) -> String {
        format!("/redirect/collections/{id}")
    }
}

fn rows() -> Vec<Vec<String>> {
    crate::support::corpus::tsv_commented(FIXTURE)
}

#[tokio::test]
async fn permalink_redirector_matches_ruby() {
    let rows = rows();
    assert!(
        rows.len() > 70,
        "corpus looks truncated: {} rows",
        rows.len()
    );

    let mut divergences = Vec::new();

    for row in &rows {
        let path = optional_text(&row[0]).expect("a path is never nil");
        let redirector = PermalinkRedirector::new(&path, &StubRecords)
            .unwrap_or_else(|| panic!("{path:?}: the corpus should not contain a raising path"));

        let object = redirector.object().await.unwrap();

        let actual = [
            object.as_ref().map(|o| o.class_name().to_owned()),
            object.as_ref().map(|o| o.id().to_owned()),
            redirector.redirect_path().await.unwrap(),
            redirector.redirect_uri().await.unwrap(),
            redirector.redirect_confirmation_path().await.unwrap(),
        ];

        let names = [
            "object_kind",
            "object_id",
            "redirect_path",
            "redirect_uri",
            "redirect_confirmation_path",
        ];

        for (index, name) in names.iter().enumerate() {
            let expected = optional_text(&row[index + 1]);

            if actual[index] != expected {
                divergences.push(format!(
                    "[{path}] {name} => {:?} but Ruby says {:?}",
                    actual[index], expected
                ));
            }
        }
    }

    assert!(
        divergences.is_empty(),
        "{} of {} compared columns diverge:\n{}",
        divergences.len(),
        rows.len() * 5,
        divergences.join("\n")
    );
}

#[tokio::test]
async fn the_stub_tables_agree() {
    let body = std::fs::read_to_string(FIXTURE).expect("fixture is readable");
    let header = body
        .lines()
        .find(|line| line.starts_with("# local_domain="))
        .expect("the fixture records the local domain it was generated with");

    assert_eq!(
        header.trim_start_matches("# local_domain="),
        LOCAL_DOMAIN,
        "the fixture was generated with a different local domain than this stub uses"
    );

    let mut accounts = 0;
    for id in 2..=6 {
        accounts += usize::from(
            StubRecords
                .account_by_id(&id.to_string())
                .await
                .expect("a lookup")
                .is_some(),
        );
    }
    assert_eq!(accounts, 5);

    let mut statuses = 0;
    for id in 123..=130 {
        statuses += usize::from(
            StubRecords
                .status(&id.to_string())
                .await
                .expect("a lookup")
                .is_some(),
        );
    }
    assert_eq!(statuses, 8);

    let mut collections = 0;
    for id in 10..=13 {
        collections += usize::from(
            StubRecords
                .collection(&id.to_string())
                .await
                .expect("a lookup")
                .is_some(),
        );
    }
    assert_eq!(collections, 4);
}
