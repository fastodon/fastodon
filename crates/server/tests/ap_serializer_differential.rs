use mastodon::app::helpers::routing_helper::AssetConfig;
use mastodon::app::lib::activitypub_tag_manager::{
    AccountRef, ConversationRef, LoadedStatusAudience, ObjectType, QuoteRef, StatusRef, Uris,
};
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::serializers::ap_serializer as ser;
use mastodon::config::Routes;
use mastodon::models::status::Visibility;
use serde_json::json;
use std::cell::RefCell;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

thread_local! {
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn corpus() -> Vec<(String, String)> {
    let path = format!("{FIXTURES}ap_serializer.tsv");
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

fn check(corpus: &[(String, String)], name: &str, doc: &ser::Doc) {
    let expected = expect(corpus, name);
    assert!(
        !expected.starts_with("RAISED"),
        "the generator could not serialize {name}: {expected} \
         — use `expect_raise` for a row upstream crashes on"
    );

    let actual = serde_json::to_string(&ser::render(doc)).expect("JSON");
    assert_eq!(actual, expected, "{name}");
}

fn expect_raise(corpus: &[(String, String)], name: &str, error: &str) {
    let expected = expect(corpus, name);
    assert!(
        expected.starts_with(&format!("RAISED\t{error}")),
        "{name}: expected upstream to raise {error}, got {expected}"
    );
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

fn config() -> (String, String, bool) {
    let corpus = corpus();
    let raw = corpus
        .iter()
        .find(|(name, _)| name == "@config")
        .expect("the fixture carries an @config row")
        .1
        .clone();
    let value: serde_json::Value = serde_json::from_str(&raw).expect("config JSON");
    (
        value["web_domain"].as_str().expect("web_domain").to_owned(),
        value["local_domain"]
            .as_str()
            .expect("local_domain")
            .to_owned(),
        value["use_https"].as_bool().expect("use_https"),
    )
}

fn ctx() -> ser::Ctx {
    let (web_domain, local_domain, use_https) = config();
    let routes = Routes::new(&web_domain, use_https);

    ser::Ctx {
        uris: Uris::new(routes.clone()),
        routes,
        ostatus: OStatusTagManager::new(local_domain),
        assets: AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: false,
            use_swift: false,
        },
    }
}

fn account(username: &str, id: i64) -> AccountRef {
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

fn alice() -> AccountRef {
    account("alice", 7)
}

fn nina() -> AccountRef {
    AccountRef {
        numeric_ap_id: true,
        ..account("nina", 9)
    }
}

fn bob() -> AccountRef {
    AccountRef {
        local: false,
        uri: some("https://remote.example/users/bob"),
        url: some("https://remote.example/@bob"),
        followers_url: some("https://remote.example/users/bob/followers"),
        ..account("bob", 21)
    }
}

fn ghost() -> AccountRef {
    AccountRef {
        local: false,
        ..account("ghost", 22)
    }
}

fn status(id: i64, account: AccountRef) -> StatusRef {
    StatusRef {
        id,
        account,
        local: true,
        reblog: false,
        object_type: ObjectType::Note,
        uri: None,
        url: None,
        conversation: None,
    }
}

fn status_x() -> StatusRef {
    status(5, alice())
}

fn collection_ref(id: i64, account: AccountRef, account_id: i64) -> ser::CollectionRef {
    ser::CollectionRef {
        id,
        local: true,
        uri: None,
        url: None,
        account,
        account_id,
    }
}

fn public_audience(account: &AccountRef) -> ser::Audience {
    ser::Audience {
        facts: LoadedStatusAudience {
            visibility: Visibility::Public,
            account_id: account.id,
            account_silenced: false,
            reblog_account_id: None,
            mentions: Vec::new(),
            silenced_followers: Vec::new(),
            follow_requesters: Vec::new(),
        },
        accounts: vec![account.clone()],
    }
}

#[test]
fn every_fixture_row_is_covered() {
    let corpus = corpus();
    assert_eq!(corpus.len(), 200, "the corpus changed size");

    the_collection_dispatch_table_matches_ruby();
    the_collection_type_matrix_matches_ruby();
    the_collection_presence_guards_match_ruby();
    the_collection_items_states_match_ruby();
    the_collection_navigation_matches_ruby();
    nested_collections_match_ruby();
    the_context_serializer_matches_ruby();
    a_shared_named_context_is_emitted_once();
    the_engine_rules_match_ams();
    the_fields_slice_matches_ruby();
    leaves_match_ruby();
    the_image_conditionals_match_ruby();
    a_nested_serializer_contributes_its_context_even_when_its_own_attribute_drops();
    the_follow_family_matches_ruby();
    the_block_and_like_families_match_ruby();
    the_featured_add_remove_family_matches_ruby();
    the_fep_7aa9_serializers_match_ruby();
    the_delete_serializers_match_ruby();
    the_flag_serializer_matches_ruby();
    the_vote_serializer_matches_ruby();
    the_media_attachment_serializer_matches_ruby();
    media_durations_match_ruby();
    the_small_note_serializers_match_ruby();
    the_note_serializer_matches_ruby();
    the_note_reply_branches_match_ruby();
    the_two_note_local_predicates_are_separate();
    the_note_conversation_branches_match_ruby();
    the_note_poll_branches_match_ruby();
    the_note_quote_branches_match_ruby();
    the_note_interaction_policy_matches_ruby();
    the_note_collections_match_ruby();
    the_actor_serializer_matches_ruby();
    the_actor_interaction_policy_matches_ruby();
    the_actor_conditionals_match_ruby();
    an_unavailable_actor_is_redacted_like_ruby();
    the_announce_inlining_decision_matches_ruby();
    undo_announce_matches_ruby();
    the_create_and_update_wrappers_match_ruby();
    the_quote_family_matches_ruby();
    the_feature_request_family_matches_ruby();
    the_featured_collection_serializers_match_ruby();
    the_outbox_matches_ruby();
    a_poll_update_carries_a_cc_unlike_upstream();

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
fn the_collection_dispatch_table_matches_ruby() {
    let corpus = corpus();

    for (class_name, expected) in [
        ("Status", "\"ActivityPub::NoteSerializer\""),
        ("FeaturedTag", "\"ActivityPub::HashtagSerializer\""),
        (
            "ActivityPub::CollectionPresenter",
            "\"ActivityPub::CollectionSerializer\"",
        ),
        (
            "Collection",
            "\"ActivityPub::FeaturedCollectionSerializer\"",
        ),
        (
            "String",
            "\"ActivityPub::CollectionSerializer::StringSerializer\"",
        ),
        ("Integer", "null"),
        ("Account", "null"),
    ] {
        assert_eq!(expect(&corpus, &format!("dispatch/{class_name}")), expected);

        let actual =
            ser::serializer_for(class_name).map_or("null".to_owned(), |name| format!("\"{name}\""));
        assert_eq!(actual, expected, "serializer_for({class_name})");
    }
}

#[test]
fn the_collection_type_matrix_matches_ruby() {
    let corpus = corpus();

    let base = || ser::Collection {
        id: some("https://x/c"),
        ..Default::default()
    };

    check(
        &corpus,
        "collection/unordered",
        &ser::collection(&ser::Collection {
            size: Some(3),
            ..base()
        }),
    );
    check(
        &corpus,
        "collection/ordered",
        &ser::collection(&ser::Collection {
            ordered: true,
            size: Some(3),
            ..base()
        }),
    );
    check(
        &corpus,
        "collection/page_via_part_of",
        &ser::collection(&ser::Collection {
            id: some("https://x/c?p=1"),
            ordered: true,
            part_of: some("https://x/c"),
            items: Some(Vec::new()),
            ..Default::default()
        }),
    );
    check(
        &corpus,
        "collection/page_via_page",
        &ser::collection(&ser::Collection {
            id: some("https://x/c?p=1"),
            ordered: true,
            page: Some(json!(2)),
            items: Some(Vec::new()),
            ..Default::default()
        }),
    );
    check(
        &corpus,
        "collection/page_unordered",
        &ser::collection(&ser::Collection {
            id: some("https://x/c?p=1"),
            page: Some(json!(1)),
            items: Some(vec![ser::Node::Text("https://a".into())]),
            ..Default::default()
        }),
    );

    for case in ["collection/type_string_ordered", "collection/type_nil"] {
        check(
            &corpus,
            case,
            &ser::collection(&ser::Collection {
                items: Some(Vec::new()),
                ..base()
            }),
        );
    }
}

#[test]
fn the_collection_presence_guards_match_ruby() {
    let corpus = corpus();

    let ordered = || ser::Collection {
        id: some("https://x/c"),
        ordered: true,
        ..Default::default()
    };

    check(
        &corpus,
        "collection/size_zero",
        &ser::collection(&ser::Collection {
            size: Some(0),
            ..ordered()
        }),
    );
    check(&corpus, "collection/size_nil", &ser::collection(&ordered()));
    check(
        &corpus,
        "collection/id_empty",
        &ser::collection(&ser::Collection {
            id: some(""),
            items: Some(Vec::new()),
            ..ordered()
        }),
    );
    check(
        &corpus,
        "collection/page_false",
        &ser::collection(&ser::Collection {
            page: Some(json!(false)),
            items: Some(Vec::new()),
            ..ordered()
        }),
    );
    check(
        &corpus,
        "collection/page_zero",
        &ser::collection(&ser::Collection {
            page: Some(json!(0)),
            ..ordered()
        }),
    );
    check(
        &corpus,
        "collection/part_of_empty",
        &ser::collection(&ser::Collection {
            part_of: some(""),
            items: Some(Vec::new()),
            ..ordered()
        }),
    );

    check(
        &corpus,
        "collection/nav_blank",
        &ser::collection(&ser::Collection {
            size: Some(1),
            first: Some(ser::Node::Text(String::new())),
            last: None,
            next: some(""),
            prev: None,
            items: Some(Vec::new()),
            ..ordered()
        }),
    );
}

#[test]
fn the_collection_navigation_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "collection/nav_strings",
        &ser::collection(&ser::Collection {
            id: some("https://x/c"),
            ordered: true,
            size: Some(9),
            first: Some(ser::Node::Text("https://x/c?p=1".into())),
            last: Some(ser::Node::Text("https://x/c?p=9".into())),
            next: some("https://x/c?p=2"),
            prev: some("https://x/c?p=0"),
            part_of: some("https://x/c"),
            ..Default::default()
        }),
    );
}

#[test]
fn the_collection_items_states_match_ruby() {
    let corpus = corpus();

    let ordered = || ser::Collection {
        id: some("https://x/c"),
        ordered: true,
        ..Default::default()
    };

    check(
        &corpus,
        "collection/items_nil",
        &ser::collection(&ordered()),
    );
    check(
        &corpus,
        "collection/items_empty",
        &ser::collection(&ser::Collection {
            items: Some(Vec::new()),
            ..ordered()
        }),
    );
    check(
        &corpus,
        "collection/page_items_nil",
        &ser::collection(&ser::Collection {
            page: Some(json!(1)),
            ..ordered()
        }),
    );

    check(
        &corpus,
        "collection/items_strings",
        &ser::collection(&ser::Collection {
            items: Some(vec![
                ser::Node::Text("https://a".into()),
                ser::Node::Text("https://b".into()),
            ]),
            ..ordered()
        }),
    );
    check(
        &corpus,
        "collection/items_unordered",
        &ser::collection(&ser::Collection {
            ordered: false,
            items: Some(vec![ser::Node::Text("https://a".into())]),
            ..ordered()
        }),
    );
}

#[test]
fn nested_collections_match_ruby() {
    let corpus = corpus();

    let inner_page = ser::Collection {
        id: some("https://x/c?p=1"),
        ordered: true,
        part_of: some("https://x/c"),
        items: Some(vec![
            ser::Node::Text("a".into()),
            ser::Node::Text("b".into()),
        ]),
        ..Default::default()
    };

    check(
        &corpus,
        "collection/nested_first",
        &ser::collection(&ser::Collection {
            id: some("https://x/c"),
            ordered: true,
            size: Some(1),
            first: Some(ser::Node::Document(ser::collection(&inner_page))),
            ..Default::default()
        }),
    );

    check(
        &corpus,
        "collection/items_nested",
        &ser::collection(&ser::Collection {
            id: some("https://x/c"),
            ordered: true,
            items: Some(vec![ser::Node::Document(ser::collection(
                &ser::Collection {
                    id: some("https://x/inner"),
                    size: Some(0),
                    ..Default::default()
                },
            ))]),
            ..Default::default()
        }),
    );
}

#[test]
fn the_context_serializer_matches_ruby() {
    let corpus = corpus();

    check(
        &corpus,
        "context/with_first",
        &ser::context(&ser::Context {
            id: some("https://x/ctx"),
            attributed_to: some("https://x/users/alice"),
            first: Some(ser::Collection {
                id: some("https://x/ctx?p=1"),
                ordered: true,
                part_of: some("https://x/ctx"),
                items: Some(vec![ser::Node::Text("https://s/1".into())]),
                ..Default::default()
            }),
        }),
    );
    check(
        &corpus,
        "context/nil_first",
        &ser::context(&ser::Context {
            id: None,
            attributed_to: None,
            first: None,
        }),
    );
}

#[test]
fn a_shared_named_context_is_emitted_once() {
    let corpus = corpus();

    let doc = ser::Doc::new()
        .context("security")
        .extension("emoji")
        .extension("sensitive")
        .attr("id", "outer")
        .one(
            "child",
            ser::Doc::new()
                .context("security")
                .extension("emoji")
                .attr("id", "child"),
        );

    check(&corpus, "probe/shared_context", &doc);

    let rendered = ser::render(&doc);
    let urls = rendered["@context"].as_array().expect("array");
    assert_eq!(
        urls.iter()
            .filter(|entry| entry.as_str() == Some("https://w3id.org/security/v1"))
            .count(),
        1,
    );
}

#[test]
fn the_engine_rules_match_ams() {
    let corpus = corpus();

    let probe = |early: Option<ser::Doc>, raw: serde_json::Value| {
        ser::Doc::new()
            .one_or_null("early", early)
            .attr("late_attribute", "first declared second")
            .raw("raw", raw)
            .attr("later_attribute", "last declared last")
    };

    let inner = || ser::Doc::new().extension("sensitive").attr("id", "inner-1");

    check(
        &corpus,
        "probe/order_with_assoc",
        &probe(Some(inner()), json!("https://cb.example/raw")),
    );
    check(&corpus, "probe/order_nil_assoc", &probe(None, json!(7)));

    check(
        &corpus,
        "probe/key_transform",
        &ser::Doc::new()
            .attr(
                "summary_map",
                json!({ "zh-CN": "a", "en-GB": "b", "in_reply_to": "c" }),
            )
            .attr(
                "nested_hash",
                json!({ "outer_key": { "inner_key": ["untouched_value"] } }),
            ),
    );
}

#[test]
fn the_fields_slice_matches_ruby() {
    let corpus = corpus();

    let doc = ser::Doc::new()
        .one(
            "early",
            ser::Doc::new().extension("sensitive").attr("id", "inner-1"),
        )
        .attr("late_attribute", "first declared second")
        .raw("raw", "https://cb.example/raw")
        .attr("later_attribute", "last declared last");

    assert_eq!(
        serde_json::to_string(&ser::render_with_fields(
            &doc,
            Some(&["early", "later_attribute", "absent_name"])
        ))
        .expect("JSON"),
        expect(&corpus, "probe/fields_slice"),
    );

    assert_eq!(
        serde_json::to_string(&ser::render_with_fields(&doc, Some(&[]))).expect("JSON"),
        expect(&corpus, "probe/fields_slice_empty"),
    );
}

#[test]
fn leaves_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "public_key/local",
        &ser::public_key(
            &ctx,
            &ser::PublicKey {
                account: alice(),
                uri: None,
                public_key_pem: "-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----\n"
                    .into(),
            },
        ),
    );
    check(
        &corpus,
        "public_key/no_uri",
        &ser::public_key(
            &ctx,
            &ser::PublicKey {
                account: ghost(),
                uri: None,
                public_key_pem: String::new(),
            },
        ),
    );
    check(
        &corpus,
        "public_key/numeric_scheme",
        &ser::public_key(
            &ctx,
            &ser::PublicKey {
                account: nina(),
                uri: None,
                public_key_pem: "K".into(),
            },
        ),
    );

    check(
        &corpus,
        "hashtag/tag",
        &ser::hashtag(
            &ctx,
            &ser::Hashtag {
                display_name: "CatsOfMastodon".into(),
                name: "catsofmastodon".into(),
                featured_tag: None,
            },
        ),
    );
    check(
        &corpus,
        "hashtag/featured_tag",
        &ser::hashtag(
            &ctx,
            &ser::Hashtag {
                display_name: "Birds".into(),
                name: "birds".into(),
                featured_tag: Some(ser::FeaturedTagRef {
                    account_username: "bob".into(),
                    tag_name: "birds".into(),
                }),
            },
        ),
    );
}

#[test]
fn the_image_conditionals_match_ruby() {
    let corpus = corpus();

    let ctx = ctx();

    check(
        &corpus,
        "image/full",
        &ser::image(
            &ctx,
            &ser::Image {
                url: "/media/original/pic.png".into(),
                content_type: "image/png".into(),
                meta: Some(json!({ "focus": { "x": 0.5, "y": -0.25 } })),
                description: some("A cat"),
            },
        ),
    );
    check(
        &corpus,
        "image/bare",
        &ser::image(
            &ctx,
            &ser::Image {
                url: "/media/original/plain.gif".into(),
                content_type: "image/gif".into(),
                meta: None,
                description: some("   "),
            },
        ),
    );
    check(
        &corpus,
        "image/meta_without_focus",
        &ser::image(
            &ctx,
            &ser::Image {
                url: "/media/original/x.jpg".into(),
                content_type: "image/jpeg".into(),
                meta: Some(json!({ "original": { "width": 1 } })),
                description: None,
            },
        ),
    );
    check(
        &corpus,
        "image/focus_not_a_hash",
        &ser::image(
            &ctx,
            &ser::Image {
                url: "/media/original/y.jpg".into(),
                content_type: "image/jpeg".into(),
                meta: Some(json!({ "focus": [0.1, 0.2] })),
                description: some("desc"),
            },
        ),
    );
}

#[test]
fn a_nested_serializer_contributes_its_context_even_when_its_own_attribute_drops() {
    let corpus = corpus();

    let ctx = ctx();
    let image = ser::Image {
        url: "/emoji/blob.png".into(),
        content_type: "image/png".into(),
        meta: None,
        description: None,
    };
    let doc = ser::emoji(
        &ctx,
        &ser::Emoji {
            id: 1,
            local: true,
            uri: None,
            shortcode: "blobcat".into(),
            updated_at: 1_709_618_828,
            image: image.clone(),
        },
    );

    check(&corpus, "emoji/basic", &doc);
    check(
        &corpus,
        "emoji/remote",
        &ser::emoji(
            &ctx,
            &ser::Emoji {
                id: 2,
                local: false,
                uri: some("https://remote.example/emojis/2"),
                shortcode: "blobfox".into(),
                updated_at: 1_709_618_828,
                image,
            },
        ),
    );

    let rendered = ser::render(&doc);
    let context = serde_json::to_string(&rendered["@context"]).expect("JSON");
    assert!(context.contains("focalPoint"), "{context}");
    assert!(
        !serde_json::to_string(&rendered["icon"])
            .expect("JSON")
            .contains("focalPoint"),
        "the image itself emitted a focal point"
    );
}

#[test]
fn the_follow_family_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let follow_local = ser::Relation {
        uri: None,
        id: 42,
        account: alice(),
        target_account: bob(),
    };
    let follow_remote = ser::Relation {
        uri: some("https://remote.example/follows/9"),
        id: 9,
        account: bob(),
        target_account: alice(),
    };
    let follow_ghost = ser::Relation {
        uri: None,
        id: 7,
        account: ghost(),
        target_account: ghost(),
    };
    let follow_numeric = ser::Relation {
        uri: None,
        id: 43,
        account: nina(),
        target_account: alice(),
    };

    check(&corpus, "follow/no_uri", &ser::follow(&ctx, &follow_local));
    check(
        &corpus,
        "follow/with_uri",
        &ser::follow(&ctx, &follow_remote),
    );
    check(&corpus, "follow/ghost", &ser::follow(&ctx, &follow_ghost));
    check(
        &corpus,
        "follow/numeric_scheme",
        &ser::follow(&ctx, &follow_numeric),
    );

    check(
        &corpus,
        "accept_follow",
        &ser::accept_follow(&ctx, &follow_local),
    );
    check(
        &corpus,
        "accept_follow/ghost",
        &ser::accept_follow(&ctx, &follow_ghost),
    );
    check(
        &corpus,
        "reject_follow",
        &ser::reject_follow(&ctx, &follow_local),
    );
    check(
        &corpus,
        "undo_follow",
        &ser::undo_follow(&ctx, &follow_remote),
    );
}

#[test]
fn the_block_and_like_families_match_ruby() {
    let corpus = corpus();

    let ctx = ctx();
    let block_a = ser::Relation {
        uri: None,
        id: 3,
        account: alice(),
        target_account: bob(),
    };
    let block_b = ser::Relation {
        uri: some("https://remote.example/blocks/8"),
        id: 8,
        account: bob(),
        target_account: alice(),
    };

    check(&corpus, "block/no_uri", &ser::block(&ctx, &block_a));
    check(&corpus, "block/with_uri", &ser::block(&ctx, &block_b));
    check(&corpus, "undo_block", &ser::undo_block(&ctx, &block_a));

    let like = ser::Like {
        id: 11,
        account: bob(),
        status: status_x(),
    };
    check(&corpus, "like", &ser::like(&ctx, &like));
    check(&corpus, "undo_like", &ser::undo_like(&ctx, &like));

    check(
        &corpus,
        "move",
        &ser::move_account(
            &ctx,
            &ser::Move {
                id: 2,
                account: alice(),
                target_account: bob(),
            },
        ),
    );
}

#[test]
fn the_featured_add_remove_family_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let note = ser::FeaturedNote { status: status_x() };
    check(&corpus, "add_note", &ser::add_note(&ctx, &note));
    check(&corpus, "remove_note", &ser::remove_note(&ctx, &note));
    check(
        &corpus,
        "add_note/numeric_scheme",
        &ser::add_note(
            &ctx,
            &ser::FeaturedNote {
                status: status(6, nina()),
            },
        ),
    );

    let tagged = ser::FeaturedHashtag {
        tag: ser::Hashtag {
            display_name: "Rust".into(),
            name: "rust".into(),
            featured_tag: None,
        },
        account: alice(),
    };
    check(&corpus, "add_hashtag", &ser::add_hashtag(&ctx, &tagged));
    check(
        &corpus,
        "remove_hashtag",
        &ser::remove_hashtag(&ctx, &tagged),
    );
}

#[test]
fn the_fep_7aa9_serializers_match_ruby() {
    let corpus = corpus();

    let ctx = ctx();
    let collection = collection_ref(3, alice(), 7);
    let local = ser::FeaturedItem {
        id: 4,
        local: true,
        uri: None,
        account: account("carol", 77),
        account_id: 77,
        approval_uri: some("https://ignored.example/approval"),
        created_at: 1_704_067_199,
        collection: collection.clone(),
    };
    let remote = ser::FeaturedItem {
        id: 5,
        local: false,
        uri: some("https://remote.example/features/5"),
        account: AccountRef {
            local: false,
            uri: some("https://remote.example/users/dave"),
            url: some("https://remote.example/@dave"),
            ..account("dave", 78)
        },
        account_id: 78,
        approval_uri: some("https://remote.example/approval/5"),
        created_at: 1_704_067_200,
        collection: collection.clone(),
    };

    check(
        &corpus,
        "featured_item/local",
        &ser::featured_item(&ctx, &local),
    );
    check(
        &corpus,
        "featured_item/remote",
        &ser::featured_item(&ctx, &remote),
    );
    check(
        &corpus,
        "add_featured_item",
        &ser::add_featured_item(&ctx, &local),
    );
    check(
        &corpus,
        "remove_featured_item",
        &ser::remove_featured_item(&ctx, &remote),
    );
    check(
        &corpus,
        "remove_featured_collection",
        &ser::remove_featured_collection(&ctx, &collection_ref(3, alice(), 77)),
    );

    let added =
        serde_json::to_string(&ser::render(&ser::add_featured_item(&ctx, &local))).expect("JSON");
    let removed = serde_json::to_string(&ser::render(&ser::remove_featured_item(&ctx, &remote)))
        .expect("JSON");
    assert!(
        added.contains("FeaturedItem\":\"https://w3id.org/fep/7aa9"),
        "{added}"
    );
    assert!(!removed.contains("7aa9"), "{removed}");
}

#[test]
fn the_delete_serializers_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "delete_actor",
        &ser::delete_actor(&ctx, &ser::DeleteActor { account: alice() }),
    );
    check(
        &corpus,
        "delete_actor/ghost",
        &ser::delete_actor(&ctx, &ser::DeleteActor { account: ghost() }),
    );

    check(
        &corpus,
        "delete_note",
        &ser::delete_note(
            &ctx,
            &ser::DeleteNote {
                status: StatusRef {
                    uri: some("https://old.example/statuses/5"),
                    ..status_x()
                },
                created_at_date: "2024-03-04".into(),
            },
        ),
    );
    check(
        &corpus,
        "delete_note/tag_uri",
        &ser::delete_note(
            &ctx,
            &ser::DeleteNote {
                status: status(6, alice()),
                created_at_date: "2016-03-15".into(),
            },
        ),
    );
    check(
        &corpus,
        "delete_note/remote",
        &ser::delete_note(
            &ctx,
            &ser::DeleteNote {
                status: StatusRef {
                    local: false,
                    uri: some("https://remote.example/statuses/7"),
                    ..status(7, bob())
                },
                created_at_date: "2024-03-04".into(),
            },
        ),
    );
}

#[test]
fn the_flag_serializer_matches_ruby() {
    let corpus = corpus();

    let ctx = ctx();
    let report = ser::Flag {
        uri: some("https://cb.example/reports/1"),
        actor_override: None,
        account: alice(),
        target_account: bob(),
        comment: some("spam"),
        statuses: vec![
            status_x(),
            StatusRef {
                local: false,
                uri: some("https://remote.example/statuses/2"),
                ..status(2, bob())
            },
        ],
        collections: vec![collection_ref(3, alice(), 7)],
    };

    check(&corpus, "flag/default_actor", &ser::flag(&ctx, &report));

    let overridden = ser::Flag {
        actor_override: Some(bob()),
        ..report.clone()
    };
    check(
        &corpus,
        "flag/override_actor",
        &ser::flag(&ctx, &overridden),
    );

    check(
        &corpus,
        "flag/empty_lists",
        &ser::flag(
            &ctx,
            &ser::Flag {
                uri: None,
                actor_override: None,
                account: alice(),
                target_account: ghost(),
                comment: None,
                statuses: Vec::new(),
                collections: Vec::new(),
            },
        ),
    );
}

#[test]
fn the_vote_serializer_matches_ruby() {
    let corpus = corpus();

    let ctx = ctx();
    let base = ser::Vote {
        uri: None,
        id: 21,
        account: bob(),
        choice: "1".into(),
        poll_options: vec!["red".into(), "green".into(), "blue".into()],
        poll_status: status(9, alice()),
        poll_account: alice(),
    };

    check(&corpus, "vote/no_uri", &ser::vote(&ctx, &base));
    check(
        &corpus,
        "vote/local_voter",
        &ser::vote(
            &ctx,
            &ser::Vote {
                uri: some("https://cb.example/votes/25"),
                id: 25,
                account: alice(),
                ..base.clone()
            },
        ),
    );
    check(
        &corpus,
        "vote/with_uri",
        &ser::vote(
            &ctx,
            &ser::Vote {
                uri: some("https://remote.example/votes/22"),
                id: 22,
                choice: "2".into(),
                ..base.clone()
            },
        ),
    );
    check(
        &corpus,
        "vote/string_choice",
        &ser::vote(
            &ctx,
            &ser::Vote {
                id: 23,
                choice: "0".into(),
                ..base.clone()
            },
        ),
    );
    check(
        &corpus,
        "vote/out_of_range",
        &ser::vote(
            &ctx,
            &ser::Vote {
                id: 24,
                choice: "9".into(),
                ..base.clone()
            },
        ),
    );

    for (index, (label, choice)) in [
        ("blank", ""),
        ("garbage", "junk"),
        ("leading_space", "  2"),
        ("trailing_junk", "1x"),
        ("negative", "-1"),
        ("plus", "+2"),
        ("far_negative", "-9"),
        ("underscored", "1_0"),
        ("hex", "0x2"),
        ("leading_underscore", "_1"),
        ("trailing_underscore", "1_"),
        ("doubled_underscore", "1__0"),
    ]
    .into_iter()
    .enumerate()
    {
        check(
            &corpus,
            &format!("vote/choice_{label}"),
            &ser::vote(
                &ctx,
                &ser::Vote {
                    id: 30 + index as i64,
                    choice: choice.into(),
                    ..base.clone()
                },
            ),
        );
    }
}

fn attachment(meta: Option<serde_json::Value>) -> ser::MediaAttachment {
    ser::MediaAttachment {
        local: true,
        asset_url: "/media/original/f.png".into(),
        remote_url: None,
        description: some("alt"),
        file_content_type: "image/png".into(),
        blurhash: some("LEHV6n"),
        meta,
        thumbnail: None,
    }
}

#[test]
fn the_media_attachment_serializer_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "media/full",
        &ser::media_attachment(
            &ctx,
            &ser::MediaAttachment {
                meta: Some(json!({
                    "focus": { "x": 0.1, "y": 0.2 },
                    "original": { "width": 640, "height": 480, "duration": 12.5 }
                })),
                thumbnail: Some(ser::Image {
                    url: "/media/thumb.png".into(),
                    content_type: "image/jpeg".into(),
                    meta: None,
                    description: some("a thumb"),
                }),
                ..attachment(None)
            },
        ),
    );

    check(
        &corpus,
        "media/bare",
        &ser::media_attachment(
            &ctx,
            &ser::MediaAttachment {
                description: None,
                ..attachment(None)
            },
        ),
    );

    check(
        &corpus,
        "media/remote",
        &ser::media_attachment(
            &ctx,
            &ser::MediaAttachment {
                local: false,
                remote_url: some("https://remote.example/media/x.png"),
                ..attachment(Some(json!({ "original": { "width": 1 } })))
            },
        ),
    );

    check(
        &corpus,
        "media/zero_dimensions",
        &ser::media_attachment(
            &ctx,
            &attachment(Some(json!({ "original": { "width": 0, "height": null } }))),
        ),
    );

    check(
        &corpus,
        "media/nil_blurhash",
        &ser::media_attachment(
            &ctx,
            &ser::MediaAttachment {
                blurhash: None,
                ..attachment(Some(json!({})))
            },
        ),
    );
}

#[test]
fn media_durations_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    for (label, seconds) in [
        ("int", json!(12)),
        ("fraction", json!(0.5)),
        ("over_a_minute", json!(90)),
        ("over_an_hour", json!(3661.25)),
        ("zero", json!(0)),
        ("negative", json!(-5)),
    ] {
        check(
            &corpus,
            &format!("media/duration_{label}"),
            &ser::media_attachment(
                &ctx,
                &attachment(Some(json!({ "original": { "duration": seconds } }))),
            ),
        );
    }
}

#[test]
fn the_small_note_serializers_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "mention/local",
        &ser::mention(
            &ctx,
            &ser::Mention {
                account: alice(),
                acct: "alice".into(),
            },
        ),
    );
    check(
        &corpus,
        "mention/remote",
        &ser::mention(
            &ctx,
            &ser::Mention {
                account: bob(),
                acct: "bob@remote.example".into(),
            },
        ),
    );
    check(
        &corpus,
        "mention/numeric_scheme",
        &ser::mention(
            &ctx,
            &ser::Mention {
                account: nina(),
                acct: "nina".into(),
            },
        ),
    );

    check(
        &corpus,
        "tag/basic",
        &ser::tag(
            &ctx,
            &ser::Tag {
                name: "rust".into(),
            },
        ),
    );

    check(
        &corpus,
        "poll_option/basic",
        &ser::poll_option(&ser::PollOption {
            title: some("Red"),
            votes_count: Some(7),
        }),
    );
    check(
        &corpus,
        "poll_option/nil_votes",
        &ser::poll_option(&ser::PollOption {
            title: None,
            votes_count: None,
        }),
    );
}

const NOTE_CREATED_AT: i64 = 1_714_564_800;

fn base_note() -> ser::Note {
    ser::Note {
        status: status_x(),
        created_at: NOTE_CREATED_AT,
        created_at_date: "2024-05-01".into(),
        audience: public_audience(&alice()),
        content: "<p>the rendered content</p>".into(),
        ..Default::default()
    }
}

#[test]
fn the_note_serializer_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(&corpus, "note/minimal", &ser::note(&ctx, &base_note()));

    check(
        &corpus,
        "note/spoiler",
        &ser::note(
            &ctx,
            &ser::Note {
                spoiler_text: some("CW here"),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/spoiler_blank",
        &ser::note(
            &ctx,
            &ser::Note {
                spoiler_text: some("   "),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/with_language",
        &ser::note(
            &ctx,
            &ser::Note {
                language: some("en"),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/edited",
        &ser::note(
            &ctx,
            &ser::Note {
                edited: true,
                edited_at: Some(1_714_642_200),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/sensitive_status",
        &ser::note(
            &ctx,
            &ser::Note {
                sensitive: true,
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/sensitive_account",
        &ser::note(
            &ctx,
            &ser::Note {
                account_sensitized: true,
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/blank_language",
        &ser::note(
            &ctx,
            &ser::Note {
                language: some(""),
                ..base_note()
            },
        ),
    );
}

#[test]
fn the_note_reply_branches_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "note/reply_http_thread",
        &ser::note(
            &ctx,
            &ser::Note {
                is_reply: true,
                thread: Some(ser::Thread {
                    status: StatusRef {
                        local: false,
                        uri: some("https://remote.example/statuses/1"),
                        url: some("https://remote.example/@x/1"),
                        ..status(1, alice())
                    },
                    created_at_date: "2024-04-01".into(),
                }),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/reply_nil_uri_thread",
        &ser::note(
            &ctx,
            &ser::Note {
                is_reply: true,
                thread: Some(ser::Thread {
                    status: StatusRef {
                        url: some("https://cb.example/@alice/4"),
                        ..status(4, alice())
                    },
                    created_at_date: "2024-04-01".into(),
                }),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/reply_tag_uri_thread",
        &ser::note(
            &ctx,
            &ser::Note {
                is_reply: true,
                thread: Some(ser::Thread {
                    status: StatusRef {
                        uri: some("tag:old.example,2016:objectId=3"),
                        url: some("https://old.example/@x/3"),
                        ..status(3, alice())
                    },
                    created_at_date: "2024-04-01".into(),
                }),
                ..base_note()
            },
        ),
    );

    check(
        &corpus,
        "note/thread_without_reply_flag",
        &ser::note(
            &ctx,
            &ser::Note {
                is_reply: false,
                thread: Some(ser::Thread {
                    status: StatusRef {
                        uri: some("https://cb.example/users/alice/statuses/2"),
                        url: some("https://cb.example/@alice/2"),
                        ..status(2, alice())
                    },
                    created_at_date: "2024-04-01".into(),
                }),
                ..base_note()
            },
        ),
    );
}

#[test]
fn the_two_note_local_predicates_are_separate() {
    let corpus = corpus();
    let ctx = ctx();

    let remote_status_note = ser::Note {
        status: StatusRef {
            local: false,
            uri: some("https://remote.example/statuses/5"),
            ..status_x()
        },
        ..base_note()
    };
    expect_raise(&corpus, "note/remote_status_local_account", "ArgumentError");

    let rendered = ser::render(&ser::note(&ctx, &remote_status_note));
    let remote_status = serde_json::to_string(&rendered).expect("JSON");
    assert_eq!(rendered["atomUri"], serde_json::Value::Null);
    assert!(remote_status.contains("\"replies\""), "{remote_status}");
    assert!(
        rendered["replies"]
            .as_object()
            .expect("object")
            .get("id")
            .is_none(),
        "{remote_status}"
    );

    let dave = AccountRef {
        local: false,
        uri: some("https://remote.example/users/dave"),
        url: some("https://remote.example/@dave"),
        followers_url: some("https://remote.example/users/dave/followers"),
        ..account("dave", 78)
    };
    let on_remote_account = || ser::Note {
        status: status(5, dave.clone()),
        audience: public_audience(&dave),
        ..base_note()
    };

    check(
        &corpus,
        "note/remote_account",
        &ser::note(&ctx, &on_remote_account()),
    );
    check(
        &corpus,
        "note/numeric_scheme_account",
        &ser::note(
            &ctx,
            &ser::Note {
                status: status(5, nina()),
                audience: public_audience(&nina()),
                ..base_note()
            },
        ),
    );

    let remote_account =
        serde_json::to_string(&ser::render(&ser::note(&ctx, &on_remote_account()))).expect("JSON");
    assert!(!remote_account.contains("\"replies\""), "{remote_account}");
}

#[test]
fn the_note_conversation_branches_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let conversation =
        |id: i64, uri: Option<String>, created_at_date: &str, parent: bool| ser::Conversation {
            id,
            created_at_date: created_at_date.to_owned(),
            reference: ConversationRef {
                parent_account_id: parent.then_some(7),
                parent_status_id: parent.then_some(900),
                uri,
            },
        };

    check(
        &corpus,
        "note/conversation_uri",
        &ser::note(
            &ctx,
            &ser::Note {
                conversation: Some(conversation(
                    7,
                    some("https://remote.example/contexts/7"),
                    "2024-01-02",
                    true,
                )),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/conversation_local",
        &ser::note(
            &ctx,
            &ser::Note {
                conversation: Some(conversation(8, None, "2024-01-02", true)),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/conversation_unique_tag",
        &ser::note(
            &ctx,
            &ser::Note {
                conversation: Some(conversation(9, None, "2020-01-01", false)),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/conversation_uri_differs",
        &ser::note(
            &ctx,
            &ser::Note {
                conversation: Some(conversation(
                    50,
                    some("https://remote.example/contexts/50"),
                    "2024-01-02",
                    true,
                )),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/conversation_bad_scheme",
        &ser::note(
            &ctx,
            &ser::Note {
                conversation: Some(conversation(51, some("nostr:abc"), "2024-01-02", true)),
                ..base_note()
            },
        ),
    );
}

#[test]
fn the_note_poll_branches_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let options = || {
        vec![
            ser::PollOption {
                title: some("Red"),
                votes_count: Some(0),
            },
            ser::PollOption {
                title: some("Blue"),
                votes_count: Some(1),
            },
        ]
    };

    check(
        &corpus,
        "note/poll_single",
        &ser::note(
            &ctx,
            &ser::Note {
                poll: Some(ser::Poll {
                    multiple: false,
                    expires_at: Some(1_717_200_000),
                    expired: false,
                    voters_count: Some(12),
                    options: options(),
                }),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/poll_multiple",
        &ser::note(
            &ctx,
            &ser::Note {
                poll: Some(ser::Poll {
                    multiple: true,
                    expires_at: Some(1_717_200_000),
                    expired: true,
                    voters_count: Some(0),
                    options: options(),
                }),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/poll_no_expiry",
        &ser::note(
            &ctx,
            &ser::Note {
                poll: Some(ser::Poll {
                    multiple: false,
                    expires_at: None,
                    expired: false,
                    voters_count: None,
                    options: options(),
                }),
                ..base_note()
            },
        ),
    );
}

#[test]
fn the_note_quote_branches_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let quoted_status = || StatusRef {
        local: false,
        uri: some("https://remote.example/statuses/9"),
        ..status(9, bob())
    };
    let quote = |quoted: bool, approval_uri: Option<String>| ser::Quote {
        quoted_status: quoted.then(quoted_status),
        reference: QuoteRef {
            id: 60,
            quoted_account: Some(bob()),
            quoted_account_id: Some(21),
            approval_uri: approval_uri.clone(),
            accepted: approval_uri.is_some(),
        },
    };

    check(
        &corpus,
        "note/quote_full",
        &ser::note(
            &ctx,
            &ser::Note {
                quote: Some(quote(true, some("https://remote.example/approvals/9"))),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/quote_no_approval",
        &ser::note(
            &ctx,
            &ser::Note {
                quote: Some(quote(true, None)),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/quote_blank_approval",
        &ser::note(
            &ctx,
            &ser::Note {
                quote: Some(quote(true, some("   "))),
                ..base_note()
            },
        ),
    );
    check(
        &corpus,
        "note/quote_tombstone",
        &ser::note(
            &ctx,
            &ser::Note {
                quote: Some(quote(false, some("https://remote.example/approvals/9"))),
                ..base_note()
            },
        ),
    );
}

#[test]
fn the_note_interaction_policy_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let with = |policy: ser::InteractionPolicy| {
        ser::note(
            &ctx,
            &ser::Note {
                interaction_policy: policy,
                ..base_note()
            },
        )
    };

    check(
        &corpus,
        "note/policy_public",
        &with(ser::InteractionPolicy {
            public: true,
            ..Default::default()
        }),
    );
    check(
        &corpus,
        "note/policy_followers_following",
        &with(ser::InteractionPolicy {
            followers: true,
            following: true,
            ..Default::default()
        }),
    );
    check(
        &corpus,
        "note/policy_empty",
        &with(ser::InteractionPolicy::default()),
    );
}

#[test]
fn the_note_collections_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "note/with_attachments",
        &ser::note(
            &ctx,
            &ser::Note {
                media_attachments: vec![ser::MediaAttachment {
                    local: true,
                    asset_url: "/media/original/a.png".into(),
                    remote_url: None,
                    description: some("pic"),
                    file_content_type: "image/png".into(),
                    blurhash: some("LKO2"),
                    meta: Some(json!({ "original": { "width": 8, "height": 6 } })),
                    thumbnail: None,
                }],
                ..base_note()
            },
        ),
    );

    let mentioned = ser::Audience {
        facts: LoadedStatusAudience {
            mentions: vec![
                mastodon::app::lib::activitypub_tag_manager::AudienceAccount {
                    id: 21,
                    group: false,
                },
                mastodon::app::lib::activitypub_tag_manager::AudienceAccount {
                    id: 77,
                    group: false,
                },
            ],
            ..public_audience(&alice()).facts
        },
        accounts: vec![alice(), bob(), account("carol", 77)],
    };

    check(
        &corpus,
        "note/with_tags",
        &ser::note(
            &ctx,
            &ser::Note {
                audience: mentioned,
                tags: vec![
                    ser::mention(
                        &ctx,
                        &ser::Mention {
                            account: account("carol", 77),
                            acct: "carol".into(),
                        },
                    ),
                    ser::mention(
                        &ctx,
                        &ser::Mention {
                            account: bob(),
                            acct: "bob@remote.example".into(),
                        },
                    ),
                    ser::tag(
                        &ctx,
                        &ser::Tag {
                            name: "rust".into(),
                        },
                    ),
                    ser::emoji(
                        &ctx,
                        &ser::Emoji {
                            id: 1,
                            local: true,
                            uri: None,
                            shortcode: "blob".into(),
                            updated_at: 1_706_832_000,
                            image: ser::Image {
                                url: "/emoji/b.png".into(),
                                content_type: "image/png".into(),
                                meta: None,
                                description: None,
                            },
                        },
                    ),
                ],
                ..base_note()
            },
        ),
    );

    check(
        &corpus,
        "note/with_replies",
        &ser::note(
            &ctx,
            &ser::Note {
                self_replies: vec![
                    ser::SelfReply {
                        id: 11,
                        uri: some("https://cb.example/s/11"),
                    },
                    ser::SelfReply {
                        id: 12,
                        uri: some("https://cb.example/s/12"),
                    },
                ],
                favourites_count: 3,
                reblogs_count: 4,
                ..base_note()
            },
        ),
    );
}

fn base_actor() -> ser::Actor {
    let avatar = |name: &str| ser::Image {
        url: format!("/media/{name}.png"),
        content_type: "image/png".into(),
        meta: None,
        description: None,
    };

    ser::Actor {
        account: alice(),
        webfinger: "alice@cb.example".into(),
        display_name: some("Alice"),
        discoverable: Some(true),
        indexable: Some(true),
        is_discoverable: true,
        show_featured: true,
        show_media: true,
        created_at: 1_712_158_200,
        summary: "<p>bio of alice</p>".into(),
        avatar: Some(ser::Image {
            description: some("my face"),
            ..avatar("avatar")
        }),
        header: Some(avatar("header")),
        public_key_pem: "-----BEGIN PUBLIC KEY-----\nK\n-----END PUBLIC KEY-----\n".into(),
        ..Default::default()
    }
}

fn emoji_tag() -> ser::Doc {
    ser::emoji(
        &ctx(),
        &ser::Emoji {
            id: 1,
            local: true,
            uri: None,
            shortcode: "blob".into(),
            updated_at: 1_706_832_000,
            image: ser::Image {
                url: "/media/emoji.png".into(),
                content_type: "image/png".into(),
                meta: None,
                description: None,
            },
        },
    )
}

fn moved_account() -> AccountRef {
    AccountRef {
        local: false,
        uri: some("https://x/u/new"),
        url: some("https://x/@new"),
        ..account("newalice", 90)
    }
}

fn rust_tag() -> ser::Doc {
    ser::tag(
        &ctx(),
        &ser::Tag {
            name: "rust".into(),
        },
    )
}

#[test]
fn the_actor_serializer_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(&corpus, "actor/person", &ser::actor(&ctx, &base_actor()));
    check(
        &corpus,
        "actor/bot",
        &ser::actor(
            &ctx,
            &ser::Actor {
                is_bot: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/group",
        &ser::actor(
            &ctx,
            &ser::Actor {
                is_group: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/instance_actor",
        &ser::actor(
            &ctx,
            &ser::Actor {
                account: AccountRef {
                    instance_actor: true,
                    ..alice()
                },
                ..base_actor()
            },
        ),
    );

    check(
        &corpus,
        "actor/blank_display_name",
        &ser::actor(
            &ctx,
            &ser::Actor {
                display_name: some("   "),
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/nil_discoverable",
        &ser::actor(
            &ctx,
            &ser::Actor {
                discoverable: None,
                indexable: None,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/memorial",
        &ser::actor(
            &ctx,
            &ser::Actor {
                memorial: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/locked",
        &ser::actor(
            &ctx,
            &ser::Actor {
                locked: true,
                is_locked: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/no_avatar_or_header",
        &ser::actor(
            &ctx,
            &ser::Actor {
                avatar: None,
                header: None,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/with_tags_and_fields",
        &ser::actor(
            &ctx,
            &ser::Actor {
                tags: vec![emoji_tag(), rust_tag()],
                fields: vec![
                    ser::ProfileField {
                        name: some("Web"),
                        value: "<a href=\"https://a.example\">https://a.example</a>".into(),
                    },
                    ser::ProfileField {
                        name: some("Pronouns"),
                        value: "<a href=\"they/them\">they/them</a>".into(),
                    },
                ],
                ..base_actor()
            },
        ),
    );
}

#[test]
fn the_actor_interaction_policy_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "actor/policy_not_discoverable",
        &ser::actor(
            &ctx,
            &ser::Actor {
                is_discoverable: false,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/policy_locked",
        &ser::actor(
            &ctx,
            &ser::Actor {
                is_locked: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/policy_hidden_and_locked",
        &ser::actor(
            &ctx,
            &ser::Actor {
                is_discoverable: false,
                is_locked: true,
                ..base_actor()
            },
        ),
    );
}

#[test]
fn the_actor_conditionals_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "actor/moved",
        &ser::actor(
            &ctx,
            &ser::Actor {
                moved: true,
                moved_to_account: Some(moved_account()),
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/also_known_as",
        &ser::actor(
            &ctx,
            &ser::Actor {
                also_known_as: vec!["https://x/u/a".into(), "https://x/u/b".into()],
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/suspended",
        &ser::actor(
            &ctx,
            &ser::Actor {
                suspended: true,
                ..base_actor()
            },
        ),
    );
    check(
        &corpus,
        "actor/attribution_domains",
        &ser::actor(
            &ctx,
            &ser::Actor {
                attribution_domains: vec!["a.example".into(), "b.example".into()],
                ..base_actor()
            },
        ),
    );
}

#[test]
fn an_unavailable_actor_is_redacted_like_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let doc = ser::actor(
        &ctx,
        &ser::Actor {
            unavailable: true,
            moved: true,
            moved_to_account: Some(moved_account()),
            also_known_as: vec!["https://x/u/old".into()],
            tags: vec![emoji_tag(), rust_tag()],
            fields: vec![ser::ProfileField {
                name: some("Web"),
                value: "<a href=\"https://a.example\">https://a.example</a>".into(),
            }],
            ..base_actor()
        },
    );

    check(&corpus, "actor/unavailable", &doc);

    check(
        &corpus,
        "actor/unavailable_locked",
        &ser::actor(
            &ctx,
            &ser::Actor {
                unavailable: true,
                locked: true,
                ..base_actor()
            },
        ),
    );

    let rendered = ser::render(&doc);
    let body = rendered.as_object().expect("object");
    for gone in ["movedTo", "alsoKnownAs", "icon", "image"] {
        assert!(!body.contains_key(gone), "{gone} survived redaction");
    }
    assert_eq!(body["summary"], "");
    assert_eq!(body["name"], "alice");
    assert_eq!(body["discoverable"], false);
    assert_eq!(body["indexable"], false);
    assert_eq!(body["manuallyApprovesFollowers"], false);
    assert_eq!(body["tag"].as_array().expect("array").len(), 0);
    assert_eq!(body["attachment"].as_array().expect("array").len(), 0);
}

fn base_activity(note: Option<ser::Doc>) -> ser::StatusActivity {
    ser::StatusActivity {
        status: status_x(),
        created_at: NOTE_CREATED_AT,
        audience: public_audience(&alice()),
        note,
    }
}

fn base_announce(note: Option<ser::Doc>) -> ser::Announce {
    let mut audience = public_audience(&alice());
    audience.facts.reblog_account_id = Some(7);

    ser::Announce {
        activity: ser::StatusActivity {
            status: StatusRef {
                reblog: true,
                ..status(9, alice())
            },
            created_at: 1_720_336_027,
            audience,
            note,
        },
        allow_inlining: true,
        boosted_own_status: true,
        proper_is_private: true,
        is_local: true,
        proper: status_x(),
    }
}

#[test]
fn the_announce_inlining_decision_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();
    let note = || ser::note(&ctx, &base_note());

    check(
        &corpus,
        "announce/inlined",
        &ser::announce_note(&ctx, &base_announce(Some(note()))),
    );
    check(
        &corpus,
        "announce/inlining_disabled",
        &ser::announce_note(
            &ctx,
            &ser::Announce {
                allow_inlining: false,
                ..base_announce(Some(note()))
            },
        ),
    );
    check(
        &corpus,
        "announce/other_author",
        &ser::announce_note(
            &ctx,
            &ser::Announce {
                boosted_own_status: false,
                activity: ser::StatusActivity {
                    audience: ser::Audience {
                        facts: LoadedStatusAudience {
                            reblog_account_id: Some(99),
                            ..base_announce(None).activity.audience.facts
                        },
                        accounts: vec![alice(), other_account()],
                    },
                    ..base_announce(Some(note())).activity
                },
                proper: status(5, other_account()),
                ..base_announce(Some(note()))
            },
        ),
    );
    check(
        &corpus,
        "announce/public",
        &ser::announce_note(
            &ctx,
            &ser::Announce {
                proper_is_private: false,
                ..base_announce(Some(note()))
            },
        ),
    );
    expect_raise(&corpus, "announce/remote", "ArgumentError");
    let remote = ser::render(&ser::announce_note(
        &ctx,
        &ser::Announce {
            is_local: false,
            activity: ser::StatusActivity {
                status: StatusRef {
                    local: false,
                    ..base_announce(None).activity.status
                },
                ..base_announce(Some(note())).activity
            },
            ..base_announce(Some(note()))
        },
    ));
    assert_eq!(remote["id"], serde_json::Value::Null);

    let inlined = ser::render(&ser::announce_note(&ctx, &base_announce(Some(note()))));
    assert!(inlined["object"].is_object(), "expected an inlined note");
}

#[test]
fn undo_announce_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    let reblog = StatusRef {
        reblog: true,
        ..status(12, alice())
    };
    let mut audience = public_audience(&alice());
    audience.facts.reblog_account_id = Some(7);

    let doc = ser::undo_announce(
        &ctx,
        &ser::Announce {
            activity: ser::StatusActivity {
                status: reblog.clone(),
                audience,
                ..base_activity(Some(ser::note(&ctx, &base_note())))
            },
            proper: reblog,
            ..base_announce(Some(ser::note(&ctx, &base_note())))
        },
    );
    check(&corpus, "undo_announce", &doc);

    assert!(
        ser::render(&doc)["object"]["object"].is_string(),
        "the Undo inlined the note"
    );
}

#[test]
fn the_create_and_update_wrappers_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "create_note",
        &ser::create_note(&ctx, &base_activity(Some(ser::note(&ctx, &base_note())))),
    );

    check(
        &corpus,
        "update_note",
        &ser::update_note(
            &ctx,
            &ser::UpdateNote {
                activity: base_activity(Some(ser::note(&ctx, &base_note()))),
                edited_at: ser::EditedAt::Time(1_714_642_200),
            },
        ),
    );
    check(
        &corpus,
        "update_note/override",
        &ser::update_note(
            &ctx,
            &ser::UpdateNote {
                activity: base_activity(Some(ser::note(&ctx, &base_note()))),
                edited_at: ser::EditedAt::DateTime(1_735_689_600),
            },
        ),
    );

    check(
        &corpus,
        "update_actor",
        &ser::update_actor(
            &ctx,
            &ser::UpdateActor {
                account: alice(),
                updated_at: 1_723_104_488,
                object: ser::actor(&ctx, &base_actor()),
            },
        ),
    );
}

#[test]
fn a_poll_update_carries_a_cc_unlike_upstream() {
    let corpus = corpus();
    let ctx = ctx();

    let upstream = expect(&corpus, "update_poll");
    let upstream_keys: Vec<String> = serde_json::from_str::<serde_json::Value>(&upstream)
        .expect("JSON")
        .as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect();
    assert!(
        !upstream_keys.iter().any(|key| key == "cc"),
        "upstream grew a cc — deviation 22 is fixed, revisit the port"
    );

    let doc = ser::update_poll(
        &ctx,
        &ser::UpdatePoll {
            status: status_x(),
            poll_updated_at: 1_714_867_200,
            audience: public_audience(&alice()),
            object: ser::note(
                &ctx,
                &ser::Note {
                    poll: Some(ser::Poll {
                        multiple: false,
                        expires_at: Some(1_717_200_000),
                        expired: false,
                        voters_count: Some(3),
                        options: vec![
                            ser::PollOption {
                                title: some("Red"),
                                votes_count: Some(0),
                            },
                            ser::PollOption {
                                title: some("Blue"),
                                votes_count: Some(1),
                            },
                        ],
                    }),
                    ..base_note()
                },
            ),
        },
    );

    let parsed: serde_json::Value = serde_json::from_str(&upstream).expect("JSON");
    let mut expected = serde_json::Map::new();
    for (key, value) in parsed.as_object().expect("object") {
        expected.insert(key.clone(), value.clone());
        if key == "to" {
            expected.insert(
                "cc".to_owned(),
                json!([ctx
                    .uris
                    .followers_uri_for(&alice())
                    .expect("a local account")
                    .expect("a followers collection")]),
            );
        }
    }
    let expected = serde_json::to_string(&serde_json::Value::Object(expected)).expect("JSON");

    assert_ne!(expected, upstream, "the splice did not apply");
    assert_eq!(
        serde_json::to_string(&ser::render(&doc)).expect("JSON"),
        expected
    );
}

fn other_account() -> AccountRef {
    AccountRef {
        local: false,
        uri: some("https://remote.example/users/bob"),
        url: some("https://remote.example/@bob"),
        followers_url: some("https://remote.example/users/bob/followers"),
        ..account("bobby", 99)
    }
}

fn quoted_account() -> AccountRef {
    account("carol", 77)
}

fn base_quote(ctx: &ser::Ctx) -> ser::QuoteRecord {
    ser::QuoteRecord {
        id: 3,
        activity_uri: some("https://cb.example/quote_requests/3"),
        account: alice(),
        quoted_account: Some(quoted_account()),
        quoted_account_id: Some(77),
        quoted_status: Some(StatusRef {
            local: false,
            uri: some("https://remote.example/statuses/9"),
            ..status(9, other_account())
        }),
        status: status_x(),
        allow_post_inlining: false,
        status_note: Some(ser::note(ctx, &base_note())),
        approval_uri: some("https://cb.example/approvals/3"),
        approved: true,
    }
}

#[test]
fn the_quote_family_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "quote_request",
        &ser::quote_request(&ctx, &base_quote(&ctx)),
    );
    check(
        &corpus,
        "quote_request/inlined",
        &ser::quote_request(
            &ctx,
            &ser::QuoteRecord {
                allow_post_inlining: true,
                ..base_quote(&ctx)
            },
        ),
    );
    check(
        &corpus,
        "quote_request/inlining_remote",
        &ser::quote_request(
            &ctx,
            &ser::QuoteRecord {
                id: 4,
                activity_uri: some("https://cb.example/quote_requests/4"),
                allow_post_inlining: true,
                status: StatusRef {
                    local: false,
                    ..status_x()
                },
                approval_uri: None,
                approved: false,
                ..base_quote(&ctx)
            },
        ),
    );

    check(
        &corpus,
        "accept_quote_request",
        &ser::accept_quote_request(&ctx, &base_quote(&ctx)),
    );
    check(
        &corpus,
        "reject_quote_request",
        &ser::reject_quote_request(&ctx, &base_quote(&ctx)),
    );

    check(
        &corpus,
        "quote_authorization",
        &ser::quote_authorization(&ctx, &base_quote(&ctx), false),
    );
    let unapproved = ser::QuoteRecord {
        id: 8,
        activity_uri: some("https://cb.example/quote_requests/8"),
        approval_uri: some("https://cb.example/approvals/8"),
        approved: false,
        ..base_quote(&ctx)
    };
    check(
        &corpus,
        "quote_authorization/unapproved",
        &ser::quote_authorization(&ctx, &unapproved, false),
    );
    check(
        &corpus,
        "quote_authorization/forced",
        &ser::quote_authorization(&ctx, &unapproved, true),
    );

    check(
        &corpus,
        "delete_quote_authorization",
        &ser::delete_quote_authorization(&ctx, &base_quote(&ctx)),
    );
    let deletion = ser::delete_quote_authorization(&ctx, &unapproved);
    check(&corpus, "delete_quote_authorization/unapproved", &deletion);
    let rendered = ser::render(&deletion);
    assert_eq!(
        rendered["id"],
        format!(
            "{}#delete",
            ctx.routes.account_quote_authorization_url("carol", 8)
        )
    );
    assert_eq!(rendered["object"]["id"], serde_json::Value::Null);
}

fn base_feature() -> ser::FeatureRecord {
    ser::FeatureRecord {
        id: 5,
        activity_uri: some("https://cb.example/feature_requests/5"),
        account: alice(),
        account_id: 7,
        collection: collection_ref(3, other_account(), 99),
    }
}

#[test]
fn the_feature_request_family_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "feature_request",
        &ser::feature_request(&ctx, &base_feature()),
    );
    check(
        &corpus,
        "accept_feature_request",
        &ser::accept_feature_request(&ctx, &base_feature()),
    );
    check(
        &corpus,
        "reject_feature_request",
        &ser::reject_feature_request(&ctx, &base_feature()),
    );
    check(
        &corpus,
        "feature_authorization",
        &ser::feature_authorization(&ctx, &base_feature()),
    );
    check(
        &corpus,
        "delete_feature_authorization",
        &ser::delete_feature_authorization(&ctx, &base_feature()),
    );
}

fn base_featured_collection(language: Option<String>) -> ser::FeaturedCollection {
    ser::FeaturedCollection {
        collection: collection_ref(3, alice(), 7),
        name: some("Picks"),
        description: some("my picks"),
        language,
        sensitive: false,
        discoverable: true,
        created_at: 1_704_067_200,
        updated_at: 1_706_832_000,
        total_items: 0,
        topic: Some(ser::Tag {
            name: "rust".into(),
        }),
        items: Vec::new(),
    }
}

#[test]
fn the_featured_collection_serializers_match_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    check(
        &corpus,
        "featured_collection/no_language",
        &ser::featured_collection(&ctx, &base_featured_collection(None)),
    );

    let local_item = ser::FeaturedItem {
        id: 4,
        local: true,
        uri: None,
        account: account("carol", 77),
        account_id: 77,
        approval_uri: some("https://ignored.example/approval"),
        created_at: 1_704_067_199,
        collection: collection_ref(3, alice(), 7),
    };
    check(
        &corpus,
        "featured_collection/language",
        &ser::featured_collection(
            &ctx,
            &ser::FeaturedCollection {
                total_items: 1,
                items: vec![local_item],
                ..base_featured_collection(some("en"))
            },
        ),
    );

    check(
        &corpus,
        "add_featured_collection",
        &ser::add_featured_collection(&ctx, &base_featured_collection(None)),
    );
    check(
        &corpus,
        "update_featured_collection",
        &ser::update_featured_collection(
            &ctx,
            &ser::UpdateFeaturedCollection {
                collection: collection_ref(3, alice(), 7),
                updated_at: 1_706_832_000,
                object: ser::featured_collection(&ctx, &base_featured_collection(None)),
            },
        ),
    );
}

#[test]
fn the_outbox_matches_ruby() {
    let corpus = corpus();
    let ctx = ctx();

    assert_eq!(
        expect(&corpus, "dispatch/outbox_reblog"),
        "\"ActivityPub::AnnounceNoteSerializer\""
    );
    assert_eq!(
        expect(&corpus, "dispatch/outbox_create"),
        "\"ActivityPub::CreateNoteSerializer\""
    );
    assert_eq!(
        ser::outbox_serializer_for("Status", true),
        Some("ActivityPub::AnnounceNoteSerializer")
    );
    assert_eq!(
        ser::outbox_serializer_for("Status", false),
        Some("ActivityPub::CreateNoteSerializer")
    );
    assert_eq!(
        ser::outbox_serializer_for("FeaturedTag", false),
        Some("ActivityPub::HashtagSerializer")
    );

    check(
        &corpus,
        "outbox",
        &ser::collection(&ser::Collection {
            id: Some(ctx.routes.account_outbox_url("alice")),
            ordered: true,
            size: Some(1),
            items: Some(vec![ser::Node::Document(ser::create_note(
                &ctx,
                &base_activity(Some(ser::note(&ctx, &base_note()))),
            ))]),
            ..Default::default()
        }),
    );
}
