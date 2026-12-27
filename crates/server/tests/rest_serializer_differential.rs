use mastodon::app::helpers::routing_helper::AssetConfig;
use mastodon::app::lib::activitypub_tag_manager::{AccountRef, StatusRef, Uris};
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::serializers::ap_serializer::{render_rest, Ctx};
use mastodon::app::serializers::rest_serializer as rest;
use mastodon::config::Routes;
use serde_json::json;
use std::cell::RefCell;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

thread_local! {
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn corpus() -> Vec<(String, String)> {
    let path = format!("{FIXTURES}rest_serializer.tsv");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error} — regenerate the fixtures"));

    body.lines()
        .filter(|line| !line.is_empty())
        .skip(1)
        .map(|line| {
            let (name, json) = line.split_once('\t').expect("two columns");
            (name.to_owned(), json.to_owned())
        })
        .collect()
}

fn expect(corpus: &[(String, String)], name: &str) -> String {
    SEEN.with(|seen| seen.borrow_mut().push(name.to_owned()));

    corpus
        .iter()
        .find(|(case, _)| case == name)
        .unwrap_or_else(|| panic!("no fixture row {name}"))
        .1
        .clone()
}

fn check(
    corpus: &[(String, String)],
    name: &str,
    doc: &mastodon::app::serializers::ap_serializer::Doc,
) {
    let expected = expect(corpus, name);
    assert!(
        !expected.starts_with("RAISED"),
        "the generator could not serialize {name}: {expected}"
    );
    assert_eq!(
        serde_json::to_string(&render_rest(doc)).expect("JSON"),
        expected,
        "{name}"
    );
}

fn ctx() -> Ctx {
    let corpus = corpus();
    let raw = corpus
        .iter()
        .find(|(name, _)| name == "@config")
        .expect("the fixture carries an @config row")
        .1
        .clone();
    let value: serde_json::Value = serde_json::from_str(&raw).expect("config JSON");
    let routes = Routes::new(
        value["web_domain"].as_str().expect("web_domain"),
        value["use_https"].as_bool().expect("use_https"),
    );

    Ctx {
        uris: Uris::new(routes.clone()),
        routes,
        ostatus: OStatusTagManager::new(
            value["local_domain"]
                .as_str()
                .expect("local_domain")
                .to_owned(),
        ),
        assets: AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: false,
            use_swift: false,
        },
    }
}

fn account_ref(username: &str, id: i64) -> AccountRef {
    AccountRef {
        id,
        username: username.to_owned(),
        local: true,
        instance_actor: false,
        numeric_ap_id: false,
        uri: None,
        url: None,
        followers_url: None,
    }
}

fn parsed<T>(text: &str) -> T
where
    T: std::str::FromStr,
    T::Err: std::fmt::Debug,
{
    text.parse().expect("fixture model value")
}

fn some<T>(text: &str) -> Option<T>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Debug,
{
    Some(parsed(text))
}

fn base() -> rest::Relationship {
    rest::Relationship {
        account_id: "42".into(),
        ..Default::default()
    }
}

#[test]
fn every_fixture_row_is_covered() {
    let corpus = corpus();
    assert_eq!(corpus.len(), 199, "the corpus changed size");

    the_relationship_fallbacks_match_ruby();
    a_truthy_map_entry_reaches_the_wire_unchanged();
    the_marker_and_list_serializers_match_ruby();
    the_instance_serializers_match_ruby();
    the_account_serializer_matches_ruby();
    the_status_serializer_matches_ruby();
    the_poll_serializer_matches_ruby();
    the_filter_serializers_match_ruby();
    the_media_attachment_serializer_matches_ruby();
    the_admin_and_misc_serializers_match_ruby();
    the_account_derived_and_config_serializers_match_ruby();
    the_markdown_and_container_serializers_match_ruby();
    the_scheduled_status_and_translation_serializers_match_ruby();
    the_notification_serializer_matches_ruby();
    the_notification_group_serializer_matches_ruby();
    the_profile_serializer_matches_ruby();
    the_annual_report_serializers_match_ruby();
    the_preview_card_serializers_match_ruby();
    the_announcement_serializer_matches_ruby();
    the_admin_serializers_match_ruby();
    the_collection_search_and_dedup_serializers_match_ruby();
    the_status_edit_and_collection_with_accounts_serializers_match_ruby();
    the_quote_family_serializers_match_ruby();

    let seen = SEEN.with(|seen| seen.borrow().clone());
    let missing: Vec<&str> = corpus
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| *name != "@config")
        .filter(|name| !seen.iter().any(|read| read == name))
        .collect();

    assert!(
        missing.is_empty(),
        "fixture rows asserted by nothing: {missing:?}"
    );
}

#[test]
fn the_instance_serializers_match_ruby() {
    let corpus = corpus();
    let contact = rest::account(
        &ctx(),
        &rest::Account {
            id: 88,
            username: "contact".into(),
            note: "<p>bio of contact</p>".into(),
            ..base_account()
        },
    );
    let rules = vec![rest::rule(&rest::Rule {
        id: 1,
        text: some("Be excellent"),
        hint: some("Always"),
        translations: vec![],
    })];

    check(
        &corpus,
        "instance/full",
        &rest::instance(&rest::Instance {
            domain: json!("cb.example"),
            title: json!("The Instance"),
            version: json!("4.6.3"),
            source_url: json!("https://github.com/mastodon/mastodon"),
            description: json!("<p>Hello</p>"),
            usage: json!({ "users": { "active_month": 12 } }),
            thumbnail: json!({
                "url": "https://cdn.example/thumb.png",
                "blurhash": "abc",
                "versions": {
                    "@1x": "https://cdn.example/thumb.png",
                    "@2x": "https://cdn.example/thumb@2x.png"
                },
                "description": "A thumbnail"
            }),
            icon: json!([{ "src": "https://cdn.example/icon-36.png", "size": "36x36" }]),
            languages: json!(["en", "fr"]),
            configuration: json!({
                "urls": { "streaming": "wss://cb.example" },
                "limited_federation": false
            }),
            registrations: json!({
                "enabled": true,
                "approval_required": false,
                "reason_required": false,
                "message": null,
                "min_age": null,
                "url": null
            }),
            api_versions: json!({ "mastodon": 1 }),
            wrapstodon: json!(null),
            contact_email: json!("admin@cb.example"),
            contact_account: Some(contact.clone()),
            rules: rules.clone(),
        }),
    );

    check(
        &corpus,
        "v1_instance/full",
        &rest::v1_instance(&rest::V1Instance {
            domain: json!("cb.example"),
            title: json!("The Instance"),
            description: json!("<p>Hello</p>"),
            site_description: json!("Legacy description"),
            contact_email: json!("admin@cb.example"),
            version: json!("4.6.3"),
            urls: json!({ "streaming_api": "wss://cb.example" }),
            stats: json!({ "user_count": 20, "status_count": 30, "domain_count": 40 }),
            thumbnail: json!("https://cdn.example/thumb.png"),
            languages: json!(["en", "fr"]),
            registrations: json!(true),
            approval_required: json!(false),
            invites_enabled: json!(true),
            configuration: json!({ "accounts": { "max_featured_tags": 10 } }),
            contact_account: Some(contact),
            rules,
        }),
    );
}

#[test]
fn the_relationship_fallbacks_match_ruby() {
    let corpus = corpus();

    check(&corpus, "relationship/empty", &rest::relationship(&base()));

    check(
        &corpus,
        "relationship/following_full",
        &rest::relationship(&rest::Relationship {
            following: Some(rest::FollowFlags {
                reblogs: Some(true),
                notify: Some(true),
                languages: Some(vec!["en".into(), "fr".into()]),
            }),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/following_empty_hash",
        &rest::relationship(&rest::Relationship {
            following: Some(rest::FollowFlags::default()),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/requested_full",
        &rest::relationship(&rest::Relationship {
            requested: Some(rest::FollowFlags {
                reblogs: Some(true),
                notify: Some(true),
                languages: Some(vec!["de".into()]),
            }),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/following_and_requested",
        &rest::relationship(&rest::Relationship {
            following: Some(rest::FollowFlags {
                reblogs: Some(false),
                notify: Some(false),
                languages: None,
            }),
            requested: Some(rest::FollowFlags {
                reblogs: Some(true),
                notify: Some(true),
                languages: Some(vec!["de".into()]),
            }),
            ..base()
        }),
    );

    check(
        &corpus,
        "relationship/muting_full",
        &rest::relationship(&rest::Relationship {
            muting: Some(rest::MuteFlags {
                notifications: Some(true),
                expires_at: some("2024-09-09T09:09:09Z"),
            }),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/muting_no_expiry",
        &rest::relationship(&rest::Relationship {
            muting: Some(rest::MuteFlags {
                notifications: Some(false),
                expires_at: None,
            }),
            ..base()
        }),
    );

    for (case, note) in [
        ("relationship/note", Some("a note".to_owned())),
        ("relationship/note_blank", Some(String::new())),
        ("relationship/note_missing_key", None),
    ] {
        check(
            &corpus,
            case,
            &rest::relationship(&rest::Relationship { note, ..base() }),
        );
    }

    check(
        &corpus,
        "relationship/other_account_only",
        &rest::relationship(&base()),
    );
}

#[test]
fn a_truthy_map_entry_reaches_the_wire_unchanged() {
    let corpus = corpus();

    check(
        &corpus,
        "relationship/followed_by_truthy_value",
        &rest::relationship(&rest::Relationship {
            followed_by: Some(json!("yes")),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/blocking_number",
        &rest::relationship(&rest::Relationship {
            blocking: Some(json!(7)),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/endorsed_true",
        &rest::relationship(&rest::Relationship {
            endorsed: Some(json!(true)),
            ..base()
        }),
    );
    check(
        &corpus,
        "relationship/domain_blocking_string",
        &rest::relationship(&rest::Relationship {
            domain_blocking: Some(json!("example.com")),
            ..base()
        }),
    );

    check(
        &corpus,
        "relationship/requested_by_truthy_value",
        &rest::relationship(&rest::Relationship {
            requested_by: Some(json!("pending")),
            ..base()
        }),
    );

    let rendered = render_rest(&rest::relationship(&rest::Relationship {
        blocking: Some(json!(7)),
        ..base()
    }));
    assert_eq!(rendered["blocking"], 7);
    assert_eq!(rendered["following"], false);
}

#[test]
fn the_marker_and_list_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "marker/basic",
        &rest::marker(&rest::Marker {
            last_read_id: Some(12_345),
            version: 3,
            updated_at: some("2024-03-03T03:03:03.123456Z"),
        }),
    );
    check(
        &corpus,
        "marker/nil_id",
        &rest::marker(&rest::Marker {
            last_read_id: None,
            version: 0,
            updated_at: None,
        }),
    );

    check(
        &corpus,
        "list/basic",
        &rest::list(&rest::List {
            id: Some(7),
            title: some("Friends"),
            replies_policy: some("followed"),
            exclusive: Some(false),
        }),
    );
    check(
        &corpus,
        "list/nils",
        &rest::list(&rest::List {
            id: None,
            title: None,
            replies_policy: None,
            exclusive: None,
        }),
    );
}

fn approval() -> serde_json::Value {
    json!({"automatic": ["public"], "manual": ["public"], "current_user": "automatic"})
}

fn blob_emoji() -> rest::CustomEmoji {
    rest::CustomEmoji {
        shortcode: some("blob"),
        url: "/e/b.png".into(),
        static_url: "/e/bs.png".into(),
        visible_in_picker: Some(true),
        category: None,
    }
}

fn base_account() -> rest::Account {
    rest::Account {
        id: 42,
        username: "alice".into(),
        acct: "alice".into(),
        display_name: some("Alice"),
        locked: false,
        bot: false,
        discoverable: Some(true),
        indexable: Some(true),
        group: false,
        created_at: parsed("2024-04-03T15:30:00Z"),
        note: "<p>bio of alice</p>".into(),
        reference: account_ref("alice", 42),
        avatar_original_url: "/av/a.png".into(),
        avatar_static_url: "/av/as.png".into(),
        avatar_default_url: "/av/missing.png".into(),
        avatar_description: some("my face"),
        header_original_url: "/hd/h.png".into(),
        header_static_url: "/hd/hs.png".into(),
        header_default_url: "/hd/missing.png".into(),
        header_description: some("my banner"),
        followers_count: 10,
        following_count: 20,
        statuses_count: 30,
        last_status_at: some("2024-05-06"),
        hide_collections: Some(false),
        show_media: Some(true),
        show_media_replies: Some(false),
        show_featured: Some(true),
        unavailable: false,
        suspended: false,
        silenced: false,
        local: true,
        memorial: false,
        moved: false,
        moved_to: None,
        noindex: Some(false),
        invalid_handle: false,
        feature_approval: approval(),
        email_subscriptions: None,
        emojis: vec![],
        roles: vec![],
        fields: vec![],
    }
}

#[test]
fn the_account_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "account/basic",
        &rest::account(&ctx(), &base_account()),
    );

    check(
        &corpus,
        "account/unavailable",
        &rest::account(
            &ctx(),
            &rest::Account {
                unavailable: true,
                suspended: true,
                moved: true,
                moved_to: Some(Box::new(rest::Account {
                    id: 99,
                    username: "new".into(),
                    note: "<p>bio of new</p>".into(),
                    ..base_account()
                })),
                emojis: vec![blob_emoji()],
                fields: vec![rest::AccountField {
                    name: some("Web"),
                    value: "<a href=\"https://a.example\">https://a.example</a>".into(),
                    verified_at: None,
                }],
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "account/silenced",
        &rest::account(
            &ctx(),
            &rest::Account {
                silenced: true,
                ..base_account()
            },
        ),
    );
    check(
        &corpus,
        "account/memorial",
        &rest::account(
            &ctx(),
            &rest::Account {
                memorial: true,
                ..base_account()
            },
        ),
    );
    check(
        &corpus,
        "account/remote",
        &rest::account(
            &ctx(),
            &rest::Account {
                local: false,
                reference: AccountRef {
                    local: false,
                    ..account_ref("alice", 42)
                },
                ..base_account()
            },
        ),
    );
    check(
        &corpus,
        "account/noindex",
        &rest::account(
            &ctx(),
            &rest::Account {
                noindex: Some(true),
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "account/moved",
        &rest::account(
            &ctx(),
            &rest::Account {
                moved: true,
                moved_to: Some(Box::new(rest::Account {
                    id: 99,
                    username: "new".into(),
                    note: "<p>bio of new</p>".into(),
                    ..base_account()
                })),
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "account/with_fields_and_emojis",
        &rest::account(
            &ctx(),
            &rest::Account {
                emojis: vec![blob_emoji()],
                fields: vec![
                    rest::AccountField {
                        name: some("Web"),
                        value: "<a href=\"https://a.example\">https://a.example</a>".into(),
                        verified_at: some("2024-01-01T00:00:00.000Z"),
                    },
                    rest::AccountField {
                        name: some("X"),
                        value: "<a href=\"y\">y</a>".into(),
                        verified_at: None,
                    },
                ],
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "account/nil_last_status_at",
        &rest::account(
            &ctx(),
            &rest::Account {
                last_status_at: None,
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "account/nil_discoverable",
        &rest::account(
            &ctx(),
            &rest::Account {
                discoverable: None,
                ..base_account()
            },
        ),
    );
}

fn base_status() -> rest::Status {
    rest::Status {
        id: 5,
        created_at: parsed("2024-05-01T12:00:00.000Z"),
        in_reply_to_id: None,
        in_reply_to_account_id: None,
        sensitive: false,
        account_sensitized: false,
        spoiler_text: some(""),
        visibility: "public".into(),
        limited_visibility: false,
        language: some("en"),
        reference: StatusRef {
            id: 5,
            account: account_ref("alice", 42),
            ..StatusRef::default()
        },
        replies_count: 1,
        untrusted_reblogs_count: None,
        presenter_reblogs_count: None,
        reblogs_count: 2,
        untrusted_favourites_count: None,
        presenter_favourites_count: None,
        favourites_count: 3,
        presenter_quotes_count: None,
        quotes_count: 4,
        edited_at: None,
        viewer: None,
        viewer_is_author: false,
        is_reblog: false,
        source_requested: false,
        content: "<p>the rendered content</p>".into(),
        text: None,
        reblog: None,
        show_application: false,
        application: None,
        account: rest::account(&ctx(), &base_account()),
        media_attachments: vec![],
        mentions: vec![],
        tags: vec![],
        emojis: vec![],
        tagged_collections: vec![],
        quote: None,
        card: None,
        poll: None,
        quote_approval: approval(),
    }
}

#[test]
fn the_status_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "status/anonymous",
        &rest::status(&ctx(), &base_status()),
    );

    check(
        &corpus,
        "status/sensitive",
        &rest::status(
            &ctx(),
            &rest::Status {
                sensitive: true,
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/limited_masked",
        &rest::status(
            &ctx(),
            &rest::Status {
                visibility: "limited".into(),
                limited_visibility: true,
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/edited",
        &rest::status(
            &ctx(),
            &rest::Status {
                edited_at: some("2024-05-02T09:30:00.000Z"),
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/reply",
        &rest::status(
            &ctx(),
            &rest::Status {
                in_reply_to_id: Some(3),
                in_reply_to_account_id: Some(42),
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/untrusted_zero_counts",
        &rest::status(
            &ctx(),
            &rest::Status {
                untrusted_reblogs_count: Some(0),
                untrusted_favourites_count: Some(0),
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/sensitized_account",
        &rest::status(
            &ctx(),
            &rest::Status {
                account_sensitized: true,
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/with_mentions_tags_emojis",
        &rest::status(
            &ctx(),
            &rest::Status {
                mentions: vec![
                    rest::mention(
                        &ctx(),
                        &rest::Mention {
                            account_id: 8,
                            username: some("carol"),
                            account: account_ref("carol", 6),
                            acct: "carol".into(),
                        },
                    ),
                    rest::mention(
                        &ctx(),
                        &rest::Mention {
                            account_id: 7,
                            username: some("bob"),
                            account: AccountRef {
                                local: false,
                                uri: some("https://remote/users/bob"),
                                url: some("https://remote/@bob"),
                                ..account_ref("bob", 5)
                            },
                            acct: "bob@remote".into(),
                        },
                    ),
                ],
                tags: vec![rest::tag(&ctx(), &rest::Tag { name: some("rust") })],
                emojis: vec![blob_emoji()],
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/source_requested",
        &rest::status(
            &ctx(),
            &rest::Status {
                source_requested: true,
                text: some("the raw source"),
                ..base_status()
            },
        ),
    );
    check(
        &corpus,
        "status/with_poll_and_media",
        &rest::status(
            &ctx(),
            &rest::Status {
                poll: Some(rest::poll(&ctx(), &base_poll())),
                media_attachments: vec![rest::media_attachment(&ctx(), &base_media())],
                ..base_status()
            },
        ),
    );
}

fn base_poll() -> rest::Poll {
    rest::Poll {
        id: 3,
        expires_at: some("2024-06-01T00:00:00.000Z"),
        expired: false,
        multiple: false,
        votes_count: 5,
        voters_count: Some(4),
        options: vec![
            rest::PollOption {
                title: some("Yes"),
                votes_count: Some(3),
            },
            rest::PollOption {
                title: some("No"),
                votes_count: Some(2),
            },
        ],
        emojis: vec![],
        viewer: None,
    }
}

#[test]
fn the_poll_serializer_matches_ruby() {
    let corpus = corpus();

    check(&corpus, "poll/basic", &rest::poll(&ctx(), &base_poll()));
    check(
        &corpus,
        "poll/expired_multiple",
        &rest::poll(
            &ctx(),
            &rest::Poll {
                expired: true,
                multiple: true,
                expires_at: None,
                ..base_poll()
            },
        ),
    );
    check(
        &corpus,
        "poll/nil_voters",
        &rest::poll(
            &ctx(),
            &rest::Poll {
                voters_count: None,
                ..base_poll()
            },
        ),
    );
    check(
        &corpus,
        "poll/with_emojis",
        &rest::poll(
            &ctx(),
            &rest::Poll {
                emojis: vec![blob_emoji()],
                ..base_poll()
            },
        ),
    );
    check(
        &corpus,
        "poll/hidden_totals",
        &rest::poll(
            &ctx(),
            &rest::Poll {
                options: base_poll()
                    .options
                    .into_iter()
                    .map(|option| rest::PollOption {
                        votes_count: None,
                        ..option
                    })
                    .collect(),
                ..base_poll()
            },
        ),
    );
}

fn base_filter() -> rest::Filter {
    rest::Filter {
        id: 8,
        title: some("Spoilers"),
        context: vec!["home".into(), "public".into()],
        expires_at: some("2024-07-01T00:00:00.000Z"),
        filter_action: some("hide"),
        rules: None,
    }
}

#[test]
fn the_filter_serializers_match_ruby() {
    let corpus = corpus();

    check(&corpus, "filter/basic", &rest::filter(&base_filter()));
    check(
        &corpus,
        "filter/with_rules",
        &rest::filter(&rest::Filter {
            rules: Some(rest::FilterRules {
                keywords: vec![rest::FilterKeyword {
                    id: 1,
                    keyword: some("spoiler"),
                    whole_word: true,
                }],
                statuses: vec![rest::FilterStatus {
                    id: 2,
                    status_id: 99,
                }],
            }),
            ..base_filter()
        }),
    );

    check(
        &corpus,
        "filter_result/basic",
        &rest::filter_result(&rest::FilterResult {
            filter: rest::filter(&base_filter()),
            keyword_matches: Some(vec!["spoiler".into()]),
            status_matches: Some(vec!["99".into(), "100".into()]),
        }),
    );
    check(
        &corpus,
        "filter_result/nil_matches",
        &rest::filter_result(&rest::FilterResult {
            filter: rest::filter(&base_filter()),
            keyword_matches: None,
            status_matches: None,
        }),
    );
}

fn base_media() -> rest::MediaAttachment {
    rest::MediaAttachment {
        id: 7,
        kind: some("image"),
        not_processed: false,
        needs_redownload: false,
        on_hold: false,
        file_url_original: "/m/o.png".into(),
        thumbnail_present: false,
        thumbnail_url_original: "/m/t.png".into(),
        file_has_small_style: true,
        file_url_small: "/m/s.png".into(),
        remote_url: None,
        thumbnail_remote_url: None,
        local: true,
        shortcode: some("abc"),
        meta: json!({"focus": {"x": 0}}),
        description: some("a cat"),
        blurhash: some("LKO2"),
    }
}

#[test]
fn the_media_attachment_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "media/processed_local",
        &rest::media_attachment(&ctx(), &base_media()),
    );
    check(
        &corpus,
        "media/needs_redownload",
        &rest::media_attachment(
            &ctx(),
            &rest::MediaAttachment {
                needs_redownload: true,
                ..base_media()
            },
        ),
    );
    check(
        &corpus,
        "media/on_hold",
        &rest::media_attachment(
            &ctx(),
            &rest::MediaAttachment {
                on_hold: true,
                ..base_media()
            },
        ),
    );
    check(
        &corpus,
        "media/not_processed",
        &rest::media_attachment(
            &ctx(),
            &rest::MediaAttachment {
                not_processed: true,
                ..base_media()
            },
        ),
    );
    check(
        &corpus,
        "media/with_thumbnail",
        &rest::media_attachment(
            &ctx(),
            &rest::MediaAttachment {
                thumbnail_present: true,
                ..base_media()
            },
        ),
    );
    check(
        &corpus,
        "media/remote_no_small",
        &rest::media_attachment(
            &ctx(),
            &rest::MediaAttachment {
                local: false,
                shortcode: None,
                file_has_small_style: false,
                remote_url: some("https://remote/o.png"),
                thumbnail_remote_url: some("https://remote/t.png"),
                ..base_media()
            },
        ),
    );
}

#[test]
fn the_admin_and_misc_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "role/basic",
        &rest::role(&rest::Role {
            id: 3,
            name: some("Admin"),
            permissions: "65535".into(),
            color: some("#ff0000"),
            highlighted: true,
            collection_limit: 10,
        }),
    );
    check(
        &corpus,
        "role/nil_color",
        &rest::role(&rest::Role {
            id: 0,
            name: some(""),
            permissions: "0".into(),
            color: None,
            highlighted: false,
            collection_limit: 0,
        }),
    );

    check(
        &corpus,
        "rule/basic",
        &rest::rule(&rest::Rule {
            id: 1,
            text: some("Be nice"),
            hint: some("really"),
            translations: vec![
                rest::RuleTranslation {
                    language: "fr".into(),
                    text: some("Soyez gentil"),
                    hint: some("vraiment"),
                },
                rest::RuleTranslation {
                    language: "de".into(),
                    text: some("Sei nett"),
                    hint: None,
                },
            ],
        }),
    );
    check(
        &corpus,
        "rule/no_translations",
        &rest::rule(&rest::Rule {
            id: 2,
            text: some("No spam"),
            hint: some(""),
            translations: vec![],
        }),
    );

    check(
        &corpus,
        "status_source/basic",
        &rest::status_source(&rest::StatusSource {
            id: 9,
            text: some("raw text"),
            spoiler_text: some("cw"),
        }),
    );

    check(
        &corpus,
        "tag/basic",
        &rest::full_tag(
            &ctx(),
            &rest::FullTag {
                id: Some(4),
                display_name: some("Rust"),
                name: "rust".into(),
                history: json!([{"day": "1700000000", "uses": "5", "accounts": "3"}]),
                viewer: None,
            },
        ),
    );

    check(
        &corpus,
        "custom_emoji/basic",
        &rest::custom_emoji(
            &ctx(),
            &rest::CustomEmoji {
                shortcode: some("blob"),
                url: "/e/b.png".into(),
                static_url: "/e/bs.png".into(),
                visible_in_picker: Some(true),
                category: None,
            },
        ),
    );
    check(
        &corpus,
        "custom_emoji/with_category",
        &rest::custom_emoji(
            &ctx(),
            &rest::CustomEmoji {
                shortcode: some("cat"),
                url: "/e/c.png".into(),
                static_url: "/e/cs.png".into(),
                visible_in_picker: Some(false),
                category: Some(rest::CustomEmojiCategory {
                    name: some("Animals"),
                    featured: true,
                }),
            },
        ),
    );

    check(
        &corpus,
        "featured_tag/basic",
        &rest::featured_tag(
            &ctx(),
            &rest::FeaturedTag {
                id: 5,
                name: some("Rust"),
                account_username: "alice".into(),
                tag_name: "rust".into(),
                statuses_count: 42,
                last_status_at: some("2024-05-06"),
            },
        ),
    );
    check(
        &corpus,
        "featured_tag/nil_last",
        &rest::featured_tag(
            &ctx(),
            &rest::FeaturedTag {
                id: 6,
                name: some("Go"),
                account_username: "bob".into(),
                tag_name: "go".into(),
                statuses_count: 0,
                last_status_at: None,
            },
        ),
    );

    check(
        &corpus,
        "reaction/unicode",
        &rest::reaction(
            &ctx(),
            &rest::Reaction {
                name: some("👍"),
                count: 3,
                me: None,
                custom_emoji: None,
            },
        ),
    );
    check(
        &corpus,
        "reaction/custom_me",
        &rest::reaction(
            &ctx(),
            &rest::Reaction {
                name: some("blobcat"),
                count: 1,
                me: Some(true),
                custom_emoji: Some(rest::ReactionEmoji {
                    url: "/r/o.png".into(),
                    static_url: "/r/s.png".into(),
                }),
            },
        ),
    );

    check(
        &corpus,
        "domain_block/no_comment",
        &rest::domain_block(&rest::DomainBlock {
            domain: "ex*mple.com".into(),
            digest: "abc123".into(),
            severity: "suspend".into(),
            comment: None,
        }),
    );
    check(
        &corpus,
        "domain_block/with_comment",
        &rest::domain_block(&rest::DomainBlock {
            domain: "ex*mple.com".into(),
            digest: "abc123".into(),
            severity: "silence".into(),
            comment: some("spam"),
        }),
    );

    check(
        &corpus,
        "appeal/pending",
        &rest::appeal(&rest::Appeal {
            text: some("please"),
            state: "pending".into(),
        }),
    );
    check(
        &corpus,
        "appeal/approved",
        &rest::appeal(&rest::Appeal {
            text: some("ok"),
            state: "approved".into(),
        }),
    );

    let target = rest::account(
        &ctx(),
        &rest::Account {
            id: 50,
            username: "target".into(),
            note: "<p>bio of target</p>".into(),
            ..base_account()
        },
    );
    check(
        &corpus,
        "account_warning/basic",
        &rest::account_warning(&rest::AccountWarning {
            id: 7,
            action: some("suspend"),
            text: some("warned"),
            status_ids: Some(vec!["11".into(), "12".into()]),
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            target_account: Some(target),
            appeal: Some(rest::appeal(&rest::Appeal {
                text: some("my appeal"),
                state: "rejected".into(),
            })),
        }),
    );
    check(
        &corpus,
        "account_warning/nil_status_ids",
        &rest::account_warning(&rest::AccountWarning {
            id: 8,
            action: some("none"),
            text: some(""),
            status_ids: None,
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            target_account: None,
            appeal: None,
        }),
    );
}

#[test]
fn the_account_derived_and_config_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "language/basic",
        &rest::language(&rest::Language {
            code: some("en"),
            name: some("English"),
        }),
    );
    check(
        &corpus,
        "domain_block_preview/basic",
        &rest::domain_block_preview(&rest::DomainBlockPreview {
            following_count: 3,
            followers_count: 5,
        }),
    );
    check(
        &corpus,
        "severance_event/basic",
        &rest::severance_event(&rest::SeveranceEvent {
            id: 30,
            kind: some("account_suspension"),
            purged: false,
            target_name: some("evil.example"),
            followers_count: 5,
            following_count: 3,
            created_at: parsed("2024-02-02T02:02:02.000Z"),
        }),
    );

    check(
        &corpus,
        "familiar_followers/basic",
        &rest::familiar_followers(&rest::FamiliarFollowers {
            id: 20,
            accounts: vec![
                rest::account(
                    &ctx(),
                    &rest::Account {
                        id: 1,
                        username: "x".into(),
                        note: "<p>bio of x</p>".into(),
                        ..base_account()
                    },
                ),
                rest::account(
                    &ctx(),
                    &rest::Account {
                        id: 2,
                        username: "y".into(),
                        note: "<p>bio of y</p>".into(),
                        ..base_account()
                    },
                ),
            ],
        }),
    );

    check(
        &corpus,
        "partial_account/basic",
        &rest::partial_account(&ctx(), &base_account()),
    );
    check(
        &corpus,
        "partial_account/unavailable",
        &rest::partial_account(
            &ctx(),
            &rest::Account {
                unavailable: true,
                ..base_account()
            },
        ),
    );

    check(
        &corpus,
        "muted_account/with_expiry",
        &rest::muted_account(&ctx(), &base_account(), some("2024-08-08T08:08:08.000Z")),
    );
    check(
        &corpus,
        "muted_account/no_expiry",
        &rest::muted_account(&ctx(), &base_account(), None),
    );

    check(
        &corpus,
        "notification_policy/basic",
        &rest::notification_policy(&rest::NotificationPolicy {
            for_not_following: some("filter"),
            for_not_followers: some("accept"),
            for_new_accounts: some("drop"),
            for_private_mentions: some("accept"),
            for_limited_accounts: some("filter"),
            for_bots: some("accept"),
            pending_requests_count: 3,
            pending_notifications_count: 7,
        }),
    );

    check(
        &corpus,
        "web_push/basic",
        &rest::web_push_subscription(&rest::WebPushSubscription {
            id: 40,
            endpoint: some("https://push.example/x"),
            standard: true,
            alerts: json!({"mention": true, "follow": "false", "reblog": "1", "poll": "", "status": 0}),
            server_key: "STUB_VAPID_KEY".into(),
            policy: some("followed"),
        }),
    );
    check(
        &corpus,
        "web_push/no_data",
        &rest::web_push_subscription(&rest::WebPushSubscription {
            id: 41,
            endpoint: some("https://push.example/y"),
            standard: false,
            alerts: serde_json::Value::Null,
            server_key: "STUB_VAPID_KEY".into(),
            policy: None,
        }),
    );

    check(
        &corpus,
        "application/basic",
        &rest::oauth_application(&rest::OauthApplication {
            id: 50,
            name: some("MyApp"),
            website: some("https://app.example"),
            scopes: vec!["read".into(), "write".into()],
            redirect_uris: vec![
                "https://app.example/cb".into(),
                "urn:ietf:wg:oauth:2.0:oob".into(),
            ],
            redirect_uri: some("https://app.example/cb\nurn:ietf:wg:oauth:2.0:oob"),
        }),
    );

    check(
        &corpus,
        "suggestion/featured",
        &rest::suggestion(&rest::Suggestion {
            sources: vec!["featured".into()],
            account: rest::account(
                &ctx(),
                &rest::Account {
                    id: 3,
                    username: "sug".into(),
                    note: "<p>bio of sug</p>".into(),
                    ..base_account()
                },
            ),
        }),
    );
    check(
        &corpus,
        "suggestion/unmapped",
        &rest::suggestion(&rest::Suggestion {
            sources: vec!["brand_new_source".into()],
            account: rest::account(
                &ctx(),
                &rest::Account {
                    id: 4,
                    username: "sug2".into(),
                    note: "<p>bio of sug2</p>".into(),
                    ..base_account()
                },
            ),
        }),
    );
}

fn nested_status(id: i64) -> mastodon::app::serializers::ap_serializer::Doc {
    rest::status(
        &ctx(),
        &rest::Status {
            id,
            ..base_status()
        },
    )
}

fn nested_account(id: i64, username: &str) -> mastodon::app::serializers::ap_serializer::Doc {
    rest::account(
        &ctx(),
        &rest::Account {
            id,
            username: username.to_owned(),
            note: format!("<p>bio of {username}</p>"),
            ..base_account()
        },
    )
}

#[test]
fn the_markdown_and_container_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "extended_description/present",
        &rest::extended_description(&rest::ExtendedDescription {
            updated_at: some("2024-01-02T03:04:05Z"),
            text: some("the text"),
            content: "<p>MD:the text</p>".into(),
        }),
    );
    check(
        &corpus,
        "extended_description/blank",
        &rest::extended_description(&rest::ExtendedDescription {
            updated_at: None,
            text: some("   "),
            content: "<p>MD:should be ignored</p>".into(),
        }),
    );
    check(
        &corpus,
        "privacy_policy/basic",
        &rest::privacy_policy(&rest::PrivacyPolicy {
            updated_at: parsed("2024-01-02T03:04:05Z"),
            content: "<p>MD:Our policy</p>".into(),
        }),
    );
    check(
        &corpus,
        "terms_of_service/effective",
        &rest::terms_of_service(&rest::TermsOfService {
            effective_date: rest::TermsEffectiveDate::EffectiveDate(parsed("2024-06-01")),
            effective: true,
            content: "<p>MD:Our terms</p>".into(),
            succeeded_by: None,
        }),
    );
    check(
        &corpus,
        "terms_of_service/superseded",
        &rest::terms_of_service(&rest::TermsOfService {
            effective_date: rest::TermsEffectiveDate::PublishedAt(parsed("2024-05-01T10:20:30Z")),
            effective: false,
            content: "<p>MD:Old terms</p>".into(),
            succeeded_by: some("2024-07-01"),
        }),
    );

    check(
        &corpus,
        "conversation/basic",
        &rest::conversation(&rest::Conversation {
            id: 60,
            unread: true,
            accounts: vec![nested_account(1, "p")],
            last_status: Some(nested_status(5)),
        }),
    );
    check(
        &corpus,
        "conversation/no_last",
        &rest::conversation(&rest::Conversation {
            id: 61,
            unread: false,
            accounts: vec![],
            last_status: None,
        }),
    );
    check(
        &corpus,
        "notification_request/basic",
        &rest::notification_request(&rest::NotificationRequest {
            id: 70,
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            updated_at: parsed("2024-03-04T04:04:04.000Z"),
            notifications_count: 12,
            account: Some(nested_account(2, "from")),
            last_status: Some(nested_status(5)),
        }),
    );
    check(
        &corpus,
        "notification_request/no_status",
        &rest::notification_request(&rest::NotificationRequest {
            id: 71,
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            updated_at: parsed("2024-03-04T04:04:04.000Z"),
            notifications_count: 0,
            account: Some(nested_account(3, "from2")),
            last_status: None,
        }),
    );
    check(
        &corpus,
        "context/basic",
        &rest::context(&rest::Context {
            ancestors: vec![nested_status(1)],
            descendants: vec![nested_status(2), nested_status(3)],
        }),
    );
    check(
        &corpus,
        "context/empty",
        &rest::context(&rest::Context {
            ancestors: vec![],
            descendants: vec![],
        }),
    );

    check(
        &corpus,
        "collection_item/accepted",
        &rest::collection_item(&rest::CollectionItem {
            id: 80,
            state: some("accepted"),
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            account_id: Some(5),
            accepted_or_pending: true,
        }),
    );
    check(
        &corpus,
        "collection_item/rejected",
        &rest::collection_item(&rest::CollectionItem {
            id: 81,
            state: some("rejected"),
            created_at: parsed("2024-03-03T03:03:03.000Z"),
            account_id: Some(6),
            accepted_or_pending: false,
        }),
    );

    check(
        &corpus,
        "report/basic",
        &rest::report(&rest::Report {
            id: 90,
            action_taken: true,
            action_taken_at: some("2024-03-03T03:03:03.000Z"),
            category: some("spam"),
            comment: some("bad"),
            forwarded: Some(false),
            created_at: parsed("2024-02-02T02:02:02.000Z"),
            status_ids: Some(vec!["1".into(), "2".into()]),
            rule_ids: None,
            collection_ids: vec!["7".into(), "8".into()],
            target_account: Some(nested_account(9, "reported")),
        }),
    );
    check(
        &corpus,
        "report/nil_ids",
        &rest::report(&rest::Report {
            id: 91,
            action_taken: false,
            action_taken_at: None,
            category: some("other"),
            comment: some(""),
            forwarded: Some(true),
            created_at: parsed("2024-02-02T02:02:02.000Z"),
            status_ids: None,
            rule_ids: Some(vec!["3".into()]),
            collection_ids: vec![],
            target_account: None,
        }),
    );

    check(
        &corpus,
        "credential_application/basic",
        &rest::credential_application(
            &rest::OauthApplication {
                id: 100,
                name: some("CredApp"),
                website: some(""),
                scopes: vec!["read".into()],
                redirect_uris: vec!["https://c.example/cb".into()],
                redirect_uri: some("https://c.example/cb"),
            },
            "the-uid",
            "the-secret",
        ),
    );

    check(
        &corpus,
        "preferences/basic",
        &rest::preferences(&rest::Preferences {
            posting_default_privacy: some("public"),
            posting_default_sensitive: false,
            posting_default_language: some("en"),
            posting_default_quote_policy: some("public"),
            reading_default_sensitive_media: some("default"),
            reading_default_sensitive_text: false,
            reading_autoplay_gifs: true,
            displaying_own_boosts: false,
            displaying_own_posts: true,
        }),
    );
    check(
        &corpus,
        "preferences/nil_language",
        &rest::preferences(&rest::Preferences {
            posting_default_privacy: some("private"),
            posting_default_sensitive: true,
            posting_default_language: None,
            posting_default_quote_policy: some("nobody"),
            reading_default_sensitive_media: some("show_all"),
            reading_default_sensitive_text: true,
            reading_autoplay_gifs: false,
            displaying_own_boosts: true,
            displaying_own_posts: false,
        }),
    );
}

#[test]
fn the_scheduled_status_and_translation_serializers_match_ruby() {
    let corpus = corpus();

    let public_auto = (1i64 << 1) << 16;
    let followers_auto = (1i64 << 2) << 16;

    check(
        &corpus,
        "scheduled_status/basic",
        &rest::scheduled_status(&rest::ScheduledStatus {
            id: Some(12),
            scheduled_at: Some(parsed("2024-08-01T09:00:00.000Z")),
            params: json!({
                "text": "hi",
                "quoted_status_id": 123,
                "quote_approval_policy": public_auto,
            }),
            media_attachments: vec![rest::media_attachment(&ctx(), &base_media())],
        }),
    );
    check(
        &corpus,
        "scheduled_status/no_quote",
        &rest::scheduled_status(&rest::ScheduledStatus {
            id: Some(13),
            scheduled_at: Some(parsed("2024-08-02T09:00:00.000Z")),
            params: json!({ "text": "yo" }),
            media_attachments: vec![],
        }),
    );
    check(
        &corpus,
        "scheduled_status/first_wins",
        &rest::scheduled_status(&rest::ScheduledStatus {
            id: Some(14),
            scheduled_at: Some(parsed("2024-08-03T09:00:00.000Z")),
            params: json!({
                "quote_approval_policy": public_auto | followers_auto,
                "other": true,
            }),
            media_attachments: vec![],
        }),
    );

    check(
        &corpus,
        "scheduled_status/followers_only",
        &rest::scheduled_status(&rest::ScheduledStatus {
            id: Some(15),
            scheduled_at: Some(parsed("2024-08-04T09:00:00.000Z")),
            params: json!({ "quote_approval_policy": followers_auto }),
            media_attachments: vec![],
        }),
    );

    check(
        &corpus,
        "translation/with_poll",
        &rest::translation(&rest::Translation {
            detected_source_language: some("en"),
            language: some("de"),
            provider: some("DeepL"),
            spoiler_text: "spoiler".into(),
            content: "the translation".into(),
            poll: Some(rest::TranslationPoll {
                id: "5".into(),
                option_titles: vec!["Ja".into(), "Nein".into()],
            }),
            media_attachments: vec![rest::TranslationMedia {
                id: 7,
                description: some("a cat"),
            }],
        }),
    );
    check(
        &corpus,
        "translation/no_poll",
        &rest::translation(&rest::Translation {
            detected_source_language: some("auto"),
            language: None,
            provider: None,
            spoiler_text: String::new(),
            content: "texto".into(),
            poll: None,
            media_attachments: vec![],
        }),
    );
}

fn fallback_stub() -> serde_json::Value {
    json!({ "title": "T", "summary": "S", "description": null })
}

fn report_doc() -> mastodon::app::serializers::ap_serializer::Doc {
    rest::report(&rest::Report {
        id: 90,
        action_taken: true,
        action_taken_at: some("2024-03-03T03:03:03.000Z"),
        category: some("spam"),
        comment: some("bad"),
        forwarded: Some(false),
        created_at: parsed("2024-02-02T02:02:02.000Z"),
        status_ids: Some(vec!["1".into(), "2".into()]),
        rule_ids: None,
        collection_ids: vec!["7".into(), "8".into()],
        target_account: Some(nested_account(9, "reported")),
    })
}

fn severance_doc() -> mastodon::app::serializers::ap_serializer::Doc {
    rest::severance_event(&rest::SeveranceEvent {
        id: 30,
        kind: some("account_suspension"),
        purged: false,
        target_name: some("evil.example"),
        followers_count: 5,
        following_count: 3,
        created_at: parsed("2024-02-02T02:02:02.000Z"),
    })
}

fn warning_doc() -> mastodon::app::serializers::ap_serializer::Doc {
    rest::account_warning(&rest::AccountWarning {
        id: 7,
        action: some("suspend"),
        text: some("warned"),
        status_ids: Some(vec!["11".into(), "12".into()]),
        created_at: parsed("2024-03-03T03:03:03.000Z"),
        target_account: Some(nested_account(50, "target")),
        appeal: Some(rest::appeal(&rest::Appeal {
            text: some("my appeal"),
            state: "rejected".into(),
        })),
    })
}

fn base_notification() -> rest::Notification {
    rest::Notification {
        id: 1,
        kind: "favourite".into(),
        created_at: parsed("2024-06-01T12:00:00.000Z"),
        group_key: None,
        filtered: false,
        supported_notification_types: None,
        fallback: fallback_stub(),
        event_present: false,
        report_present: false,
        collection_present: false,
        account: Some(nested_account(42, "alice")),
        status: None,
        report: None,
        event: None,
        moderation_warning: None,
        collection: None,
    }
}

#[test]
fn the_notification_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "notification/mention_full",
        &rest::notification(&rest::Notification {
            kind: "mention".into(),
            group_key: some("grp"),
            status: Some(nested_status(5)),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/favourite_ungrouped",
        &rest::notification(&rest::Notification {
            filtered: true,
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/report",
        &rest::notification(&rest::Notification {
            kind: "admin.report".into(),
            supported_notification_types: Some(vec![]),
            report_present: true,
            report: Some(report_doc()),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/severed_with_event",
        &rest::notification(&rest::Notification {
            kind: "severed_relationships".into(),
            supported_notification_types: Some(vec![]),
            event_present: true,
            event: Some(severance_doc()),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/severed_no_event",
        &rest::notification(&rest::Notification {
            kind: "severed_relationships".into(),
            supported_notification_types: Some(vec![]),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/moderation_warning",
        &rest::notification(&rest::Notification {
            kind: "moderation_warning".into(),
            supported_notification_types: Some(vec![]),
            moderation_warning: Some(warning_doc()),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/added_to_collection_null",
        &rest::notification(&rest::Notification {
            kind: "added_to_collection".into(),
            supported_notification_types: Some(vec![]),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/supported_includes",
        &rest::notification(&rest::Notification {
            kind: "severed_relationships".into(),
            supported_notification_types: Some(vec!["severed_relationships".into()]),
            event_present: true,
            event: Some(severance_doc()),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/baseline_true",
        &rest::notification(&rest::Notification {
            kind: "favourite".into(),
            supported_notification_types: Some(vec![]),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/admin_signup",
        &rest::notification(&rest::Notification {
            kind: "admin.sign_up".into(),
            supported_notification_types: Some(vec![]),
            ..base_notification()
        }),
    );
    check(
        &corpus,
        "notification/follow_plain",
        &rest::notification(&rest::Notification {
            kind: "follow".into(),
            supported_notification_types: Some(vec!["other".into()]),
            ..base_notification()
        }),
    );

    let mut expected = serde_json::Map::new();
    for (name, filterable, baseline) in rest::NOTIFICATION_PROPERTIES {
        expected.insert(name.to_owned(), json!([filterable, baseline]));
    }
    assert_eq!(
        serde_json::to_string(&serde_json::Value::Object(expected)).unwrap(),
        expect(&corpus, "notification/_properties"),
        "notification/_properties",
    );
}

fn base_notification_group() -> rest::NotificationGroup {
    rest::NotificationGroup {
        group_key: "g-1".into(),
        notifications_count: 3,
        kind: "favourite".into(),
        most_recent_notification_id: 100,
        pagination: None,
        supported_notification_types: None,
        fallback: fallback_stub(),
        event_present: false,
        report_present: false,
        collection_present: false,
        sample_account_ids: vec!["1".into(), "2".into(), "3".into()],
        status_id: None,
        report: None,
        event: None,
        moderation_warning: None,
        annual_report: None,
        collection: None,
    }
}

#[test]
fn the_notification_group_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "notification_group/paginated",
        &rest::notification_group(&rest::NotificationGroup {
            pagination: Some(rest::Pagination {
                min_id: "90".into(),
                latest_notification_at: json!("2024-07-07T07:07:07.000Z"),
            }),
            status_id: some("5"),
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/unpaginated",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "follow".into(),
            notifications_count: 1,
            most_recent_notification_id: 50,
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/report_fallback",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "admin.report".into(),
            most_recent_notification_id: 60,
            supported_notification_types: Some(vec![]),
            report_present: true,
            report: Some(report_doc()),
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/annual_report",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "annual_report".into(),
            most_recent_notification_id: 70,
            supported_notification_types: Some(vec![]),
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/status_null",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "mention".into(),
            most_recent_notification_id: 80,
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/severed_no_fallback",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "severed_relationships".into(),
            most_recent_notification_id: 90,
            supported_notification_types: Some(vec![]),
            ..base_notification_group()
        }),
    );
    check(
        &corpus,
        "notification_group/moderation_paginated",
        &rest::notification_group(&rest::NotificationGroup {
            kind: "moderation_warning".into(),
            most_recent_notification_id: 95,
            pagination: Some(rest::Pagination {
                min_id: "5".into(),
                latest_notification_at: json!("2024-07-08T08:08:08.000Z"),
            }),
            supported_notification_types: Some(vec![]),
            moderation_warning: Some(warning_doc()),
            ..base_notification_group()
        }),
    );
}

#[test]
fn the_profile_serializer_matches_ruby() {
    let corpus = corpus();

    let featured = rest::featured_tag(
        &ctx(),
        &rest::FeaturedTag {
            id: 5,
            name: some("Rust"),
            account_username: "alice".into(),
            tag_name: "rust".into(),
            statuses_count: 42,
            last_status_at: some("2024-05-06"),
        },
    );

    check(
        &corpus,
        "profile/full",
        &rest::profile(
            &ctx(),
            &rest::Profile {
                id: 42,
                display_name: "Alice".into(),
                note: "raw note".into(),
                fields: vec![
                    rest::ProfileField {
                        name: some("Web"),
                        value: "https://a.example".into(),
                        formatted_value: "<a href=\"https://a.example\">https://a.example</a>"
                            .into(),
                        verified_at: some("2024-01-01T00:00:00.000Z"),
                    },
                    rest::ProfileField {
                        name: some("X"),
                        value: "y".into(),
                        formatted_value: "<a href=\"y\">y</a>".into(),
                        verified_at: None,
                    },
                ],
                formatted_note: "<p>bio of alice</p>".into(),
                avatar: some("/av/a.png"),
                avatar_static: some("/av/as.png"),
                avatar_description: some("my face"),
                header: some("/hd/h.png"),
                header_static: some("/hd/hs.png"),
                header_description: some("my banner"),
                locked: false,
                bot: false,
                hide_collections: Some(false),
                discoverable: Some(true),
                indexable: Some(true),
                show_media: Some(true),
                show_media_replies: Some(false),
                show_featured: Some(true),
                attribution_domains: vec!["example.com".into(), "blog.example".into()],
                featured_tags: vec![featured],
            },
        ),
    );
    check(
        &corpus,
        "profile/minimal",
        &rest::profile(
            &ctx(),
            &rest::Profile {
                id: 42,
                display_name: String::new(),
                note: String::new(),
                fields: vec![],
                formatted_note: "<p>bio of alice</p>".into(),
                avatar: None,
                avatar_static: None,
                avatar_description: some("my face"),
                header: None,
                header_static: None,
                header_description: some("my banner"),
                locked: false,
                bot: false,
                hide_collections: Some(false),
                discoverable: None,
                indexable: None,
                show_media: Some(true),
                show_media_replies: Some(false),
                show_featured: Some(true),
                attribution_domains: vec![],
                featured_tags: vec![],
            },
        ),
    );
}

#[test]
fn the_annual_report_serializers_match_ruby() {
    let corpus = corpus();

    let data = json!({ "highlight": "top poster", "count": 5 });

    check(
        &corpus,
        "annual_report_event/basic",
        &rest::annual_report_event(2024),
    );

    check(
        &corpus,
        "annual_report/with_share",
        &rest::annual_report(&rest::AnnualReport {
            year: 2024,
            data: data.clone(),
            schema_version: 1,
            share_url: some("https://cb.example/@alice/wrap/2024/abc"),
            account_id: 42,
        }),
    );
    check(
        &corpus,
        "annual_report/no_share",
        &rest::annual_report(&rest::AnnualReport {
            year: 2024,
            data: data.clone(),
            schema_version: 1,
            share_url: None,
            account_id: 42,
        }),
    );
    check(
        &corpus,
        "annual_reports/basic",
        &rest::annual_reports(&rest::AnnualReports {
            annual_reports: vec![rest::annual_report(&rest::AnnualReport {
                year: 2023,
                data,
                schema_version: 1,
                share_url: some("https://cb.example/@alice/wrap/2023/abc"),
                account_id: 42,
            })],
            accounts: vec![nested_account(42, "alice")],
            statuses: vec![nested_status(5)],
        }),
    );
}

fn base_preview_card() -> rest::PreviewCard {
    rest::PreviewCard {
        original_url: "https://orig.example/article".into(),
        fallback_url: "https://short.example/a".into(),
        title: "The Title".into(),
        description: "A description".into(),
        language: some("en"),
        kind: "video".into(),
        author_name: "Some Author".into(),
        author_url: "https://author.example".into(),
        provider_name: "Provider".into(),
        provider_url: "https://provider.example".into(),
        html: "<iframe src=\"https://player.example/e\"></iframe>".into(),
        width: 640,
        height: 480,
        image: some("/cards/img.png"),
        image_description: "alt text".into(),
        embed_url: "https://embed.example".into(),
        blurhash: some("LKO2"),
        published_at: some("2024-06-01T12:00:00.000Z"),
        authors: vec![],
        missing_attribution: None,
    }
}

#[test]
fn the_preview_card_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "preview_card/full",
        &rest::preview_card(&ctx(), &rest::PreviewCard {
            html: "<iframe src=\"https://player.example/e\" onload=\"evil()\"><script>x</script></iframe>".into(),
            authors: vec![rest::PreviewCardAuthor {
                name: "Author One".into(),
                url: "https://author.example".into(),
                account: Some(nested_account(7, "auth")),
            }],
            missing_attribution: Some(true),
            ..base_preview_card()
        }),
    );
    check(
        &corpus,
        "preview_card/anonymous",
        &rest::preview_card(
            &ctx(),
            &rest::PreviewCard {
                original_url: "  ".into(),
                html: String::new(),
                language: None,
                blurhash: None,
                published_at: None,
                image: None,
                ..base_preview_card()
            },
        ),
    );
    check(
        &corpus,
        "trends_link/basic",
        &rest::trends_link(
            &ctx(),
            &rest::PreviewCard {
                missing_attribution: Some(false),
                ..base_preview_card()
            },
            json!([
                { "day": "1717200000", "accounts": "3", "uses": "5" },
                { "day": "1717286400", "accounts": "1", "uses": "2" },
            ]),
        ),
    );
}

#[test]
fn the_announcement_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "announcement/full",
        &rest::announcement(
            &ctx(),
            &rest::Announcement {
                id: 3,
                content: "<p>linkified: hello @bob</p>".into(),
                starts_at: some("2024-05-01T00:00:00.000Z"),
                ends_at: some("2024-05-08T00:00:00.000Z"),
                all_day: true,
                published_at: some("2024-05-01T12:00:00.000Z"),
                updated_at: some("2024-05-02T12:00:00.000Z"),
                reactions_allowed: true,
                read: Some(true),
                mentions: vec![
                    rest::AnnouncementMention {
                        id: 5,
                        username: "bob".into(),
                        account: AccountRef {
                            local: false,
                            uri: some("https://remote/users/bob"),
                            url: some("https://remote/@bob"),
                            ..account_ref("bob", 5)
                        },
                        acct: "bob@remote".into(),
                    },
                    rest::AnnouncementMention {
                        id: 6,
                        username: "carol".into(),
                        account: account_ref("carol", 6),
                        acct: "carol".into(),
                    },
                ],
                statuses: vec![],
                tags: vec![rest::tag(&ctx(), &rest::Tag { name: some("rust") })],
                emojis: vec![rest::custom_emoji(&ctx(), &blob_emoji())],
                reactions: vec![
                    rest::reaction(
                        &ctx(),
                        &rest::Reaction {
                            name: some("👍"),
                            count: 3,
                            me: Some(false),
                            custom_emoji: None,
                        },
                    ),
                    rest::reaction(
                        &ctx(),
                        &rest::Reaction {
                            name: some("blobcat"),
                            count: 1,
                            me: Some(true),
                            custom_emoji: Some(rest::ReactionEmoji {
                                url: "/r/o.png".into(),
                                static_url: "/r/s.png".into(),
                            }),
                        },
                    ),
                ],
            },
        ),
    );
    check(
        &corpus,
        "announcement/anonymous",
        &rest::announcement(
            &ctx(),
            &rest::Announcement {
                id: 3,
                content: "<p>linkified: hello @bob</p>".into(),
                starts_at: None,
                ends_at: None,
                all_day: false,
                published_at: some("2024-05-01T12:00:00.000Z"),
                updated_at: some("2024-05-02T12:00:00.000Z"),
                reactions_allowed: true,
                read: None,
                mentions: vec![],
                statuses: vec![nested_status(5)],
                tags: vec![],
                emojis: vec![],
                reactions: vec![],
            },
        ),
    );
    check(
        &corpus,
        "announcement/reactions_disabled",
        &rest::announcement(
            &ctx(),
            &rest::Announcement {
                id: 3,
                content: "<p>linkified: hello @bob</p>".into(),
                starts_at: None,
                ends_at: None,
                all_day: false,
                published_at: some("2024-05-01T12:00:00.000Z"),
                updated_at: some("2024-05-02T12:00:00.000Z"),
                reactions_allowed: false,
                read: None,
                mentions: vec![],
                statuses: vec![],
                tags: vec![],
                emojis: vec![],
                reactions: vec![],
            },
        ),
    );
}

fn admin_domain_block_record() -> rest::AdminDomainBlock {
    rest::AdminDomainBlock {
        id: 5,
        domain: "evil.example".into(),
        digest: "digesthex".into(),
        created_at: parsed("2024-01-01T00:00:00.000Z"),
        severity: "suspend".into(),
        reject_media: true,
        reject_reports: false,
        private_comment: some("internal note"),
        public_comment: some("blocked for spam"),
        obfuscate: true,
    }
}

#[test]
fn the_admin_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "admin/domain_allow",
        &rest::admin_domain_allow(&rest::AdminDomainAllow {
            id: 1,
            domain: "good.example".into(),
            created_at: parsed("2024-01-01T00:00:00.000Z"),
        }),
    );
    check(
        &corpus,
        "admin/canonical_email_block",
        &rest::admin_canonical_email_block(2, "abc123def"),
    );
    check(
        &corpus,
        "admin/ip",
        &rest::admin_ip(&rest::AdminIp {
            ip: some("203.0.113.5"),
            used_at: some("2024-02-02T02:02:02.000Z"),
        }),
    );
    check(
        &corpus,
        "admin/ip_no_used",
        &rest::admin_ip(&rest::AdminIp {
            ip: some("198.51.100.9"),
            used_at: None,
        }),
    );
    check(
        &corpus,
        "admin/ip_block",
        &rest::admin_ip_block(&rest::AdminIpBlock {
            id: 3,
            ip: "203.0.113.0/24".into(),
            severity: "no_access".into(),
            comment: some("bad range"),
            created_at: parsed("2024-01-01T00:00:00.000Z"),
            expires_at: None,
        }),
    );
    check(
        &corpus,
        "admin/ip_block_expiring",
        &rest::admin_ip_block(&rest::AdminIpBlock {
            id: 4,
            ip: "2001:db8::/32".into(),
            severity: "sign_up_requires_approval".into(),
            comment: None,
            created_at: parsed("2024-01-01T00:00:00.000Z"),
            expires_at: some("2024-12-31T00:00:00.000Z"),
        }),
    );
    check(
        &corpus,
        "admin/domain_block",
        &rest::admin_domain_block(&admin_domain_block_record()),
    );
    check(
        &corpus,
        "admin/existing_domain_block_error",
        &rest::admin_existing_domain_block_error(
            "You have already imposed stricter limits on evil.example.",
            &admin_domain_block_record(),
        ),
    );
    check(
        &corpus,
        "admin/email_domain_block",
        &rest::admin_email_domain_block(&rest::AdminEmailDomainBlock {
            id: 6,
            domain: "spam.example".into(),
            created_at: parsed("2024-01-01T00:00:00.000Z"),
            history: json!([{ "day": "1717200000", "accounts": "2", "uses": "4" }]),
            allow_with_approval: true,
        }),
    );

    let measure_data = json!([
        { "date": "2024-01-01", "value": "10" },
        { "date": "2024-01-02", "value": "12" },
    ]);
    check(
        &corpus,
        "admin/measure_full",
        &rest::admin_measure(&rest::AdminMeasure {
            key: "active_users".into(),
            unit: None,
            total: "22".into(),
            human_value: some("22 users"),
            previous_total: some("18"),
            data: measure_data.clone(),
        }),
    );
    check(
        &corpus,
        "admin/measure_minimal",
        &rest::admin_measure(&rest::AdminMeasure {
            key: "new_users".into(),
            unit: some("bytes"),
            total: "5".into(),
            human_value: None,
            previous_total: None,
            data: measure_data,
        }),
    );
    check(
        &corpus,
        "admin/dimension",
        &rest::admin_dimension(
            "sources",
            json!([{ "key": "web", "human_key": "Web", "value": "7" }]),
        ),
    );
    check(
        &corpus,
        "admin/cohort",
        &rest::admin_cohort(&rest::AdminCohort {
            period: parsed("2024-01-01T00:00:00Z"),
            frequency: "day".into(),
            data: vec![
                rest::AdminCohortDatum {
                    date: parsed("2024-01-01T00:00:00Z"),
                    rate: json!(1.0),
                    value: json!("100"),
                },
                rest::AdminCohortDatum {
                    date: parsed("2024-01-02T00:00:00Z"),
                    rate: json!(0.5),
                    value: json!("50"),
                },
            ],
        }),
    );

    check(
        &corpus,
        "admin/tag",
        &rest::admin_tag(
            &ctx(),
            &rest::AdminTag {
                tag: rest::FullTag {
                    id: Some(4),
                    display_name: some("Rust"),
                    name: "rust".into(),
                    history: json!([{ "day": "1700000000", "uses": "5", "accounts": "3" }]),
                    viewer: None,
                },
                trendable: true,
                usable: true,
                requires_review: false,
                listable: true,
            },
        ),
    );
    check(
        &corpus,
        "admin/preview_card_provider",
        &rest::admin_preview_card_provider(&rest::AdminPreviewCardProvider {
            id: 9,
            domain: "news.example".into(),
            trendable: None,
            reviewed_at: None,
            requested_review_at: some("2024-03-03T03:03:03.000Z"),
            requires_review: true,
        }),
    );
    check(
        &corpus,
        "admin/trends_link",
        &rest::admin_trends_link(
            &ctx(),
            &rest::PreviewCard {
                html: "<iframe src=\"https://p.example/e\"></iframe>".into(),
                missing_attribution: Some(false),
                ..base_preview_card()
            },
            json!([
                { "day": "1717200000", "accounts": "3", "uses": "5" },
                { "day": "1717286400", "accounts": "1", "uses": "2" },
            ]),
            11,
            true,
        ),
    );
    check(
        &corpus,
        "admin/trends_status",
        &rest::admin_trends_status(&ctx(), &base_status(), true),
    );

    let admin_role = || {
        rest::role(&rest::Role {
            id: 3,
            name: some("Admin"),
            permissions: "65535".into(),
            color: some("#ff0000"),
            highlighted: true,
            collection_limit: 10,
        })
    };
    let admin_account_full = |id: i64, username: &str| {
        rest::admin_account(&rest::AdminAccount {
            id,
            username: username.to_owned(),
            domain: None,
            created_at: parsed("2024-04-03T15:30:00.000Z"),
            email: some("a@example.com"),
            ip: some("203.0.113.5"),
            confirmed: Some(true),
            suspended: false,
            silenced: false,
            sensitized: false,
            disabled: Some(false),
            approved: Some(true),
            locale: some("en"),
            invite_request: some("let me in"),
            created_by_application_id: some("42"),
            invited: true,
            invited_by_account_id: some("99"),
            ips: Some(vec![rest::admin_ip(&rest::AdminIp {
                ip: some("203.0.113.5"),
                used_at: some("2024-02-02T02:02:02.000Z"),
            })]),
            account: nested_account(id, username),
            role: Some(admin_role()),
        })
    };
    check(
        &corpus,
        "admin/account_full",
        &admin_account_full(42, "alice"),
    );
    check(
        &corpus,
        "admin/account_minimal",
        &rest::admin_account(&rest::AdminAccount {
            id: 8,
            username: "bob".into(),
            domain: some("remote.example"),
            created_at: parsed("2024-04-03T15:30:00.000Z"),
            email: None,
            ip: None,
            confirmed: Some(false),
            suspended: false,
            silenced: false,
            sensitized: false,
            disabled: Some(false),
            approved: Some(false),
            locale: None,
            invite_request: None,
            created_by_application_id: None,
            invited: false,
            invited_by_account_id: None,
            ips: None,
            account: nested_account(8, "bob"),
            role: None,
        }),
    );
    check(
        &corpus,
        "admin/report",
        &rest::admin_report(&rest::AdminReport {
            id: 20,
            action_taken: true,
            action_taken_at: some("2024-03-03T03:03:03.000Z"),
            category: some("spam"),
            comment: some("bad"),
            forwarded: Some(false),
            created_at: parsed("2024-02-02T02:02:02.000Z"),
            updated_at: parsed("2024-02-03T03:03:03.000Z"),
            account: None,
            target_account: Some(admin_account_full(8, "bob")),
            assigned_account: None,
            action_taken_by_account: None,
            statuses: vec![],
            rules: vec![rest::rule(&rest::Rule {
                id: 1,
                text: some("No spam"),
                hint: some(""),
                translations: vec![],
            })],
        }),
    );
    check(
        &corpus,
        "admin/webhook_event",
        &rest::admin_webhook_event(
            "status.updated",
            "2024-04-04T04:04:04.000Z",
            Some(nested_status(5)),
        ),
    );
    check(
        &corpus,
        "admin/webhook_event_nil",
        &rest::admin_webhook_event("account.approved", "2024-04-04T04:04:04.000Z", None),
    );

    check(
        &corpus,
        "v1/filter",
        &rest::v1_filter(&rest::V1Filter {
            id: 7,
            phrase: "spoiler".into(),
            context: vec!["home".into(), "public".into()],
            whole_word: true,
            expires_at: some("2024-09-09T09:09:09.000Z"),
            irreversible: false,
        }),
    );
    check(
        &corpus,
        "v1/filter_no_expiry",
        &rest::v1_filter(&rest::V1Filter {
            id: 8,
            phrase: "bad word".into(),
            context: vec!["notifications".into()],
            whole_word: false,
            expires_at: None,
            irreversible: true,
        }),
    );
    check(
        &corpus,
        "v1/notification_policy",
        &rest::v1_notification_policy(&rest::V1NotificationPolicy {
            accept_not_following: false,
            accept_not_followers: true,
            accept_new_accounts: false,
            accept_private_mentions: true,
            accept_bots: false,
            pending_requests_count: 3,
            pending_notifications_count: 7,
        }),
    );
}

fn item_doc(
    id: i64,
    account_id: i64,
    state: &str,
) -> mastodon::app::serializers::ap_serializer::Doc {
    rest::collection_item(&rest::CollectionItem {
        id,
        state: some(state),
        created_at: parsed("2024-03-03T03:03:03.000Z"),
        account_id: Some(account_id),
        accepted_or_pending: true,
    })
}

fn base_collection() -> rest::Collection {
    rest::Collection {
        id: 50,
        reference: mastodon::app::serializers::ap_serializer::CollectionRef {
            id: 50,
            local: true,
            uri: None,
            url: None,
            account: account_ref("alice", 42),
            account_id: 42,
        },
        name: some("My collection"),
        local: true,
        description: some("plain description"),
        description_html: None,
        language: some("en"),
        account_id: 42,
        sensitive: false,
        discoverable: true,
        created_at: parsed("2024-05-01T12:00:00.000Z"),
        updated_at: parsed("2024-05-02T13:00:00.000Z"),
        tag: None,
        items: vec![],
    }
}

fn populated_collection() -> mastodon::app::serializers::ap_serializer::Doc {
    rest::collection(
        &ctx(),
        &rest::Collection {
            items: vec![item_doc(80, 5, "accepted")],
            ..base_collection()
        },
    )
}

#[test]
fn the_collection_search_and_dedup_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "collection/local",
        &rest::collection(
            &ctx(),
            &rest::Collection {
                items: vec![item_doc(80, 5, "accepted"), item_doc(81, 6, "pending")],
                ..base_collection()
            },
        ),
    );
    check(
        &corpus,
        "collection/remote_html",
        &rest::collection(
            &ctx(),
            &rest::Collection {
                local: false,
                reference: mastodon::app::serializers::ap_serializer::CollectionRef {
                    local: false,
                    ..base_collection().reference
                },
                description: some("ignored raw"),
                description_html: some(
                    "<p>hello <script>evil()</script><b>world</b></p><iframe></iframe>",
                ),
                tag: Some(rest::tag(&ctx(), &rest::Tag { name: some("art") })),
                ..base_collection()
            },
        ),
    );
    check(
        &corpus,
        "collection/remote_no_html",
        &rest::collection(
            &ctx(),
            &rest::Collection {
                local: false,
                reference: mastodon::app::serializers::ap_serializer::CollectionRef {
                    local: false,
                    ..base_collection().reference
                },
                description: some("ignored raw"),
                description_html: None,
                ..base_collection()
            },
        ),
    );
    check(
        &corpus,
        "collection/nil_seams",
        &rest::collection(
            &ctx(),
            &rest::Collection {
                reference: mastodon::app::serializers::ap_serializer::CollectionRef {
                    local: false,
                    ..base_collection().reference
                },
                description: None,
                language: None,
                sensitive: true,
                ..base_collection()
            },
        ),
    );

    check(
        &corpus,
        "search/empty",
        &rest::search(&rest::Search::default()),
    );
    check(
        &corpus,
        "search/populated",
        &rest::search(&rest::Search {
            hashtags: vec![rest::full_tag(
                &ctx(),
                &rest::FullTag {
                    id: Some(7),
                    display_name: some("Art"),
                    name: "art".into(),
                    history: json!([]),
                    viewer: None,
                },
            )],
            collections: vec![populated_collection()],
            ..rest::Search::default()
        }),
    );

    let group = || {
        rest::notification_group(&rest::NotificationGroup {
            kind: "follow".into(),
            notifications_count: 1,
            most_recent_notification_id: 200,
            ..base_notification_group()
        })
    };
    check(
        &corpus,
        "dedup/collapsed",
        &rest::dedup_notification_group(&rest::DedupNotificationGroup {
            notification_groups: vec![group()],
            ..Default::default()
        }),
    );
    check(
        &corpus,
        "dedup/expanded",
        &rest::dedup_notification_group(&rest::DedupNotificationGroup {
            expand_partial: true,
            partial_accounts: vec![rest::partial_account(
                &ctx(),
                &rest::Account {
                    id: 9,
                    ..base_account()
                },
            )],
            notification_groups: vec![group()],
            ..Default::default()
        }),
    );
}

fn base_status_edit() -> rest::StatusEdit {
    rest::StatusEdit {
        content: "<p>the rendered content</p>".into(),
        spoiler_text: some("cw"),
        sensitive: false,
        created_at: parsed("2024-05-01T12:00:00.000Z"),
        poll_options: None,
        account: Some(rest::account(&ctx(), &base_account())),
        media_attachments: vec![],
        emojis: vec![],
        quote: None,
    }
}

#[test]
fn the_status_edit_and_collection_with_accounts_serializers_match_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "status_edit/basic",
        &rest::status_edit(&base_status_edit()),
    );
    check(
        &corpus,
        "status_edit/with_poll",
        &rest::status_edit(&rest::StatusEdit {
            sensitive: true,
            poll_options: Some(vec!["red".into(), "blue".into()]),
            ..base_status_edit()
        }),
    );
    check(
        &corpus,
        "status_edit/with_media",
        &rest::status_edit(&rest::StatusEdit {
            media_attachments: vec![rest::media_attachment(&ctx(), &base_media())],
            emojis: vec![rest::custom_emoji(&ctx(), &blob_emoji())],
            ..base_status_edit()
        }),
    );

    check(
        &corpus,
        "collection_with_accounts/basic",
        &rest::collection_with_accounts(&rest::CollectionWithAccounts {
            collection: rest::collection(&ctx(), &base_collection()),
            accounts: vec![rest::account(&ctx(), &base_account())],
        }),
    );

    let credential_account_body = rest::account(
        &ctx(),
        &rest::Account {
            fields: vec![rest::AccountField {
                name: some("Web"),
                value: "<a href=\"https://a.example\">https://a.example</a>".into(),
                verified_at: None,
            }],
            ..base_account()
        },
    );
    let source = || {
        rest::credential_source(&rest::CredentialSource {
            privacy: json!("public"),
            sensitive: json!(false),
            language: json!(null),
            note: some("raw note text"),
            fields: vec![json!({"name": "Web", "value": "https://a.example", "verified_at": null})],
            follow_requests_count: 0,
            hide_collections: json!(false),
            discoverable: json!(true),
            indexable: json!(true),
            attribution_domains: json!(["example.com"]),
            quote_policy: json!("public"),
        })
    };
    let state =
        |functional: bool, approved: bool, error_code: Option<&str>, error: Option<&str>| {
            rest::credential_state(&rest::CredentialState {
                functional,
                confirmed: true,
                approved,
                error_code: error_code.map(str::to_owned),
                error: error.map(str::to_owned),
            })
        };
    check(
        &corpus,
        "credential_account/basic",
        &rest::credential_account(
            &credential_account_body,
            source(),
            state(true, true, None, None),
            Some(rest::role(&rest::Role {
                id: 3,
                name: some("Admin"),
                permissions: "65535".into(),
                color: some("#ff0000"),
                highlighted: true,
                collection_limit: 10,
            })),
        ),
    );
    check(
        &corpus,
        "credential_account/pending_approval",
        &rest::credential_account(
            &credential_account_body,
            source(),
            state(
                false,
                false,
                Some("pending_approval"),
                Some(mastodon::app::views::views_i18n::t(
                    "en",
                    "accounts.api_errors.pending_approval",
                )),
            ),
            None,
        ),
    );
    check(
        &corpus,
        "credential_account/moved",
        &rest::credential_account(
            &credential_account_body,
            source(),
            state(false, true, None, None),
            None,
        ),
    );
}

fn qstate(
    state: &str,
    accepted: bool,
    present: bool,
    reblog: bool,
    source: bool,
    filter: Option<&str>,
) -> rest::QuoteState {
    rest::QuoteState {
        state: state.into(),
        accepted,
        quoted_status_present: present,
        quoted_status_reblog: reblog,
        source_requested: source,
        filter_state: filter.map(str::to_owned),
    }
}

#[test]
fn the_quote_family_serializers_match_ruby() {
    let corpus = corpus();

    let shallow = [
        ("pending", "pending", false, true, false, false, None),
        ("rejected", "rejected", false, true, false, false, None),
        ("revoked", "revoked", false, false, false, false, None),
        ("deleted", "accepted", true, false, false, false, None),
        (
            "accepted_visible",
            "accepted",
            true,
            true,
            false,
            false,
            None,
        ),
        (
            "blocked_account",
            "accepted",
            true,
            true,
            false,
            false,
            Some("blocked_account"),
        ),
        (
            "muted_account",
            "accepted",
            true,
            true,
            false,
            false,
            Some("muted_account"),
        ),
        (
            "blocked_domain",
            "accepted",
            true,
            true,
            false,
            false,
            Some("blocked_domain"),
        ),
        (
            "unauthorized",
            "accepted",
            true,
            true,
            false,
            false,
            Some("unauthorized"),
        ),
        ("reblog_hidden", "accepted", true, true, true, false, None),
        (
            "source_requested",
            "pending",
            false,
            true,
            false,
            true,
            None,
        ),
    ];
    for (label, state, accepted, present, reblog, source, filter) in shallow {
        let base = qstate(state, accepted, present, reblog, source, filter);
        let qsid = present.then(|| "9".to_owned());
        check(
            &corpus,
            &format!("shallow_quote/{label}"),
            &rest::shallow_quote(&base, qsid),
        );
    }

    let nested = || rest::status(&ctx(), &base_status());
    check(
        &corpus,
        "quote/visible",
        &rest::quote(
            &qstate("accepted", true, true, false, false, None),
            Some(nested()),
        ),
    );
    check(
        &corpus,
        "quote/deleted",
        &rest::quote(&qstate("accepted", true, false, false, false, None), None),
    );
    check(
        &corpus,
        "quote/unauthorized",
        &rest::quote(
            &qstate("accepted", true, true, false, false, Some("unauthorized")),
            Some(nested()),
        ),
    );
}
