use std::collections::BTreeSet;

use mastodon::app::lib::activitypub_tag_manager::{
    AccountRef, ConversationRef, ObjectType, QuoteRef, RepliesPage, StatusRef, Target, UriError,
    Uris,
};
use mastodon::config::Routes;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/ap_tag_manager_uris.json")).expect("valid JSON")
}

fn uris(fixture: &Value) -> Uris {
    Uris::new(Routes::new(
        fixture["web_domain"].as_str().expect("web_domain"),
        fixture["use_https"].as_bool().expect("use_https"),
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Value(String),
    Nil,
    Crash(String),
}

fn expected(row: &Value) -> Outcome {
    if let Some(class) = row["crash"].as_str() {
        return Outcome::Crash(class.to_owned());
    }
    match row["value"].as_str() {
        Some(value) => Outcome::Value(value.to_owned()),
        None => Outcome::Nil,
    }
}

fn opt(value: Option<String>) -> Outcome {
    match value {
        Some(value) => Outcome::Value(value),
        None => Outcome::Nil,
    }
}

fn class_of(error: UriError) -> String {
    match error {
        UriError::ArgumentError => "ArgumentError".to_owned(),
        UriError::UrlGenerationError => "ActionController::UrlGenerationError".to_owned(),
    }
}

fn res(value: Result<String, UriError>) -> Outcome {
    match value {
        Ok(value) => Outcome::Value(value),
        Err(error) => Outcome::Crash(class_of(error)),
    }
}

fn res_opt(value: Result<Option<String>, UriError>) -> Outcome {
    match value {
        Ok(value) => opt(value),
        Err(error) => Outcome::Crash(class_of(error)),
    }
}

fn local_account(id: i64, username: &str, numeric: bool, instance_actor: bool) -> AccountRef {
    AccountRef {
        id,
        username: username.to_owned(),
        local: true,
        instance_actor,
        numeric_ap_id: numeric,
        ..AccountRef::default()
    }
}

fn account(label: &str) -> AccountRef {
    match label {
        "username_scheme" => local_account(1, "alice", false, false),
        "numeric_scheme" => local_account(2, "bob", true, false),
        "instance_actor" => local_account(-99, "instance.test", false, true),
        "remote" => AccountRef {
            id: 500,
            username: "remote".to_owned(),
            local: false,
            uri: Some("https://remote.example/users/remote".to_owned()),
            url: Some("https://remote.example/@remote".to_owned()),
            followers_url: Some("https://remote.example/users/remote/followers".to_owned()),
            ..AccountRef::default()
        },
        "remote_no_url" => AccountRef {
            id: 501,
            username: "nourl".to_owned(),
            local: false,
            uri: Some("https://remote.example/users/nourl".to_owned()),
            url: None,
            followers_url: Some(String::new()),
            ..AccountRef::default()
        },
        "remote_bad_url_scheme" => AccountRef {
            id: 502,
            username: "badurl".to_owned(),
            local: false,
            uri: Some("https://remote.example/users/badurl".to_owned()),
            url: Some("gopher://remote.example/badurl".to_owned()),
            followers_url: None,
            ..AccountRef::default()
        },
        other => panic!("unknown account {other}"),
    }
}

fn conversation() -> ConversationRef {
    ConversationRef {
        parent_account_id: Some(1),
        parent_status_id: Some(900),
        uri: None,
    }
}

fn status(label: &str) -> StatusRef {
    let (id, owner, reblog, object_type) = match label {
        "username_scheme_note" => (1001, "username_scheme", false, ObjectType::Note),
        "numeric_scheme_note" => (1002, "numeric_scheme", false, ObjectType::Note),
        "username_scheme_reblog" => (1003, "username_scheme", true, ObjectType::Note),
        "numeric_scheme_reblog" => (1004, "numeric_scheme", true, ObjectType::Note),
        "comment" => (1005, "username_scheme", false, ObjectType::Comment),
        "activity" => (1006, "username_scheme", false, ObjectType::Activity),
        "remote_status" => {
            return StatusRef {
                id: 1007,
                account: account("remote"),
                local: false,
                reblog: false,
                object_type: ObjectType::Note,
                uri: Some("https://remote.example/users/remote/statuses/9".to_owned()),
                url: Some("https://remote.example/@remote/9".to_owned()),
                conversation: None,
            }
        }
        other => panic!("unknown status {other}"),
    };
    StatusRef {
        id,
        account: account(owner),
        local: true,
        reblog,
        object_type,
        uri: None,
        url: None,
        conversation: Some(conversation()),
    }
}

fn target(label: &str) -> Target {
    match label {
        "local_emoji" => Target::Emoji {
            id: 55,
            local: true,
            uri: None,
        },
        "remote_emoji" => Target::Emoji {
            id: 56,
            local: false,
            uri: Some("https://remote.example/emojis/56".to_owned()),
        },
        "local_flag" => Target::Flag {
            uri: Some("https://local.test/flags/1".to_owned()),
        },
        "local_featured_collection" => Target::FeaturedCollection {
            id: 61,
            account_id: 1,
            local: true,
            uri: None,
            url: None,
        },
        "remote_featured_collection" => Target::FeaturedCollection {
            id: 62,
            account_id: 500,
            local: false,
            uri: Some("https://remote.example/collections/62".to_owned()),
            url: Some("https://remote.example/c/62".to_owned()),
        },
        "local_featured_item" => Target::FeaturedItem {
            id: 71,
            collection_account_id: 2,
            local: true,
            uri: None,
        },
        "local_conversation" => Target::Conversation(conversation()),
        "orphan_conversation" => Target::Conversation(ConversationRef {
            parent_account_id: None,
            parent_status_id: Some(900),
            uri: None,
        }),
        "remote_conversation" => Target::Conversation(ConversationRef {
            parent_account_id: Some(1),
            parent_status_id: Some(901),
            uri: Some("https://remote.example/contexts/79".to_owned()),
        }),
        "remote_orphan_conversation" => Target::Conversation(ConversationRef {
            parent_account_id: None,
            parent_status_id: None,
            uri: Some("https://remote.example/contexts/80".to_owned()),
        }),
        label
            if label.starts_with("remote_")
                || label.contains("scheme")
                || label == "instance_actor" =>
        {
            Target::Account(account(label))
        }
        label => Target::Status(status(label)),
    }
}

fn dispatch_target(label: &str) -> Target {
    const ACCOUNTS: [&str; 6] = [
        "username_scheme",
        "numeric_scheme",
        "instance_actor",
        "remote",
        "remote_no_url",
        "remote_bad_url_scheme",
    ];
    const STATUSES: [&str; 7] = [
        "username_scheme_note",
        "numeric_scheme_note",
        "username_scheme_reblog",
        "numeric_scheme_reblog",
        "comment",
        "activity",
        "remote_status",
    ];
    if ACCOUNTS.contains(&label) {
        Target::Account(account(label))
    } else if STATUSES.contains(&label) {
        Target::Status(status(label))
    } else {
        target(label)
    }
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let uris = uris(&fixture);
    let groups = fixture["groups"].as_object().expect("groups");
    let mut read: BTreeSet<&str> = BTreeSet::new();

    let mut check = |name: &'static str, f: &dyn Fn(&str) -> Outcome| {
        let rows = groups
            .get(name)
            .unwrap_or_else(|| panic!("no rows for {name}"))
            .as_array()
            .expect("rows");
        assert!(!rows.is_empty(), "{name} has no rows");
        for row in rows {
            let subject = row["subject"].as_str().expect("subject");
            assert_eq!(f(subject), expected(row), "{name}({subject})");
        }
        read.insert(name);
    };

    check("uri_for", &|s| opt(uris.uri_for(&dispatch_target(s))));
    check("url_for", &|s| {
        if s == "remote_emoji" {
            return Outcome::Crash("NoMethodError".to_owned());
        }
        opt(uris.url_for(&dispatch_target(s)))
    });
    check("key_uri_for", &|s| {
        Outcome::Value(uris.key_uri_for(&Target::Account(account(s))))
    });
    check("inbox_uri_for", &|s| res(uris.inbox_uri_for(&account(s))));
    check("outbox_uri_for", &|s| res(uris.outbox_uri_for(&account(s))));
    check("followers_uri_for", &|s| {
        res_opt(uris.followers_uri_for(&account(s)))
    });
    check("following_uri_for", &|s| {
        res(uris.following_uri_for(&account(s)))
    });
    check("collection_uri_for", &|s| {
        let (label, collection) = s.split_once('/').expect("subject/collection");
        res(uris.collection_uri_for(&account(label), collection))
    });
    check("activity_uri_for", &|s| {
        res(uris.activity_uri_for(&status(s)))
    });
    check("replies_uri_for", &|s| {
        let (label, page) = match s.split_once('/') {
            Some((label, "min_id")) => (label, RepliesPage::MinId(99)),
            Some((label, "only_other_accounts")) => (label, RepliesPage::OnlyOtherAccounts),
            Some((_, other)) => panic!("unknown page params {other}"),
            None => (s, RepliesPage::None),
        };
        res(uris.replies_uri_for(&status(label), page))
    });
    check("likes_uri_for", &|s| res(uris.likes_uri_for(&status(s))));
    check("shares_uri_for", &|s| res(uris.shares_uri_for(&status(s))));
    check("context_uri_for", &|s| {
        res_opt(uris.context_uri_for(&status(s)))
    });
    check("uri_for_username", &|s| {
        Outcome::Value(uris.uri_for_username(match s {
            "alice" => "alice",
            "unicode" => "ünï",
            other => other,
        }))
    });
    check("uri_for_account_id", &|s| {
        Outcome::Value(uris.uri_for_account_id(s.parse().expect("numeric id")))
    });
    check("approval_uri_for", &|s| {
        let (label, checked) = match s.strip_suffix("/unchecked") {
            Some(label) => (label, false),
            None => (s, true),
        };
        let quote = match label {
            "local_username_accepted" => QuoteRef {
                id: 81,
                quoted_account: Some(account("username_scheme")),
                quoted_account_id: Some(1),
                approval_uri: None,
                accepted: true,
            },
            "local_numeric_accepted" => QuoteRef {
                id: 82,
                quoted_account: Some(account("numeric_scheme")),
                quoted_account_id: Some(2),
                approval_uri: None,
                accepted: true,
            },
            "local_not_accepted" => QuoteRef {
                id: 83,
                quoted_account: Some(account("username_scheme")),
                quoted_account_id: Some(1),
                approval_uri: None,
                accepted: false,
            },
            "remote_quoted_account" => QuoteRef {
                id: 84,
                quoted_account: Some(account("remote")),
                quoted_account_id: Some(500),
                approval_uri: Some("https://remote.example/approvals/84".to_owned()),
                accepted: true,
            },
            "nil_quoted_account" => QuoteRef {
                id: 85,
                quoted_account: None,
                quoted_account_id: None,
                approval_uri: Some("https://remote.example/approvals/85".to_owned()),
                accepted: true,
            },
            other => panic!("unknown quote {other}"),
        };
        opt(uris.approval_uri_for(&quote, checked))
    });

    let present: BTreeSet<&str> = groups.keys().map(String::as_str).collect();
    let unread: Vec<&&str> = present.difference(&read).collect();
    assert!(unread.is_empty(), "fixture rows nothing reads: {unread:?}");
}
