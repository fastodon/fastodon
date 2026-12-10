use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::account_moderation_note;
use mastodon::models::account_note;
use mastodon::models::account_pin;
use mastodon::models::instance_moderation_note;

#[test]
fn the_note_validations_match_ruby() {
    assert_eq!(account_moderation_note::CONTENT_SIZE_LIMIT, 2_000);
    assert_eq!(instance_moderation_note::CONTENT_SIZE_LIMIT, 2_000);
    assert_eq!(account_note::COMMENT_SIZE_LIMIT, 2_000);

    let messages = |errors: Vec<account_moderation_note::Error>| {
        errors
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        messages(account_moderation_note::validate(None)),
        ["Content can't be blank"]
    );
    assert_eq!(
        messages(account_moderation_note::validate(Some(""))),
        ["Content can't be blank"]
    );
    assert_eq!(
        messages(account_moderation_note::validate(Some("  "))),
        ["Content can't be blank"]
    );
    assert_eq!(
        messages(account_moderation_note::validate(Some(&"x".repeat(2001)))),
        ["Content is too long (maximum is 2000 characters)"]
    );
    assert!(account_moderation_note::validate(Some(&"x".repeat(2000))).is_empty());

    let instance = |content: Option<&str>, domain: Option<&str>| {
        instance_moderation_note::validate(content, domain)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        instance(None, None),
        ["Content can't be blank", "Domain can't be blank"]
    );
    assert_eq!(instance(Some("c"), Some("a b")), ["Domain is invalid"]);
    assert!(instance(Some("c"), Some("example.com")).is_empty());
    assert_eq!(
        instance_moderation_note::normalize_domain("Example.COM").as_deref(),
        Some("example.com")
    );
    assert_eq!(instance_moderation_note::normalize_domain("a b"), None);

    let note = |comment: Option<&str>, taken: bool| {
        account_note::validate(comment, taken)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };
    assert!(note(Some(&"x".repeat(2000)), false).is_empty());
    assert_eq!(
        note(Some(&"x".repeat(2001)), false),
        ["Comment is too long (maximum is 2000 characters)"]
    );
    assert_eq!(note(Some("ok"), true), ["Account has already been taken"]);

    assert!(account_pin::validate(true).is_empty());
    assert_eq!(
        account_pin::validate(false)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>(),
        ["You must be already following the person you want to endorse"]
    );
}

#[test]
fn the_small_account_models_match_ruby() {
    use mastodon::models::account_deletion_request;
    use mastodon::models::custom_emoji_category;

    assert_eq!(
        account_deletion_request::delay_to_deletion().num_seconds(),
        2_592_000
    );
    let request = account_deletion_request::AccountDeletionRequest {
        id: 1,
        account_id: 2,
        created_at: chrono::NaiveDate::from_ymd_opt(2020, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap(),
        updated_at: chrono::NaiveDateTime::default(),
    };
    assert_eq!(
        request.due_at().map(|due| due.and_utc().to_rfc3339()),
        Some("2020-01-31T00:00:00+00:00".to_owned())
    );

    let messages = |name: Option<&str>, taken: bool| {
        custom_emoji_category::validate(name, taken)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };
    assert_eq!(messages(None, false), ["Name can't be blank"]);
    assert_eq!(messages(Some("  "), false), ["Name can't be blank"]);
    assert!(messages(Some("n"), false).is_empty());
    assert_eq!(messages(Some("n"), true), ["Name has already been taken"]);
}

#[test]
fn the_feed_keys_match_ruby() {
    use mastodon::models::feed::{self, Kind};

    assert_eq!(feed::key(Kind::Home, 7), "feed:home:7");
    assert_eq!(feed::key(Kind::List, 7), "feed:list:7");
    assert_eq!(feed::regeneration_key(7), "account:7:regeneration");
    assert_eq!(Kind::Home.name(), "home");
    assert_eq!(Kind::List.name(), "list");
}

#[test]
fn the_list_account_validation_matches_ruby() {
    use mastodon::models::list_account::{self, Relationship};

    let messages = |account_id: i64, owner: i64, taken: bool, relationship: Relationship| {
        list_account::validate(account_id, owner, taken, &relationship)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };

    assert!(messages(1, 1, false, Relationship::default()).is_empty());
    assert_eq!(
        messages(2, 1, false, Relationship::default()),
        ["Account must be a followed account"]
    );
    assert!(messages(
        2,
        1,
        false,
        Relationship {
            follow_id: Some(9),
            follow_target_account_id: Some(2),
            ..Relationship::default()
        }
    )
    .is_empty());
    assert_eq!(
        messages(
            2,
            1,
            false,
            Relationship {
                follow_id: Some(9),
                follow_target_account_id: Some(3),
                ..Relationship::default()
            }
        ),
        ["Follow is invalid"]
    );
    assert_eq!(
        messages(
            2,
            1,
            false,
            Relationship {
                follow_request_id: Some(9),
                follow_request_target_account_id: Some(3),
                ..Relationship::default()
            }
        ),
        ["Follow request is invalid"]
    );
    assert_eq!(
        messages(2, 1, true, Relationship::default()),
        [
            "Account is already on the list",
            "Account must be a followed account"
        ]
    );
    assert_eq!(
        messages(1, 1, true, Relationship::default()),
        ["Account is already on the list"]
    );
}

#[test]
fn the_identity_validation_matches_ruby() {
    use mastodon::models::identity;

    let messages = |uid: Option<&str>, provider: Option<&str>, taken: bool| {
        identity::validate(uid, provider, taken)
            .iter()
            .map(|error| error.message())
            .collect::<Vec<_>>()
    };

    assert_eq!(
        messages(None, None, false),
        ["Uid can't be blank", "Provider can't be blank"]
    );
    assert!(messages(Some("u"), Some("p"), false).is_empty());
    assert_eq!(
        messages(Some("u"), None, false),
        ["Provider can't be blank"]
    );
    assert_eq!(
        messages(Some("u"), Some("p"), true),
        ["Uid has already been taken"]
    );
}

#[test]
fn the_policy_defaults_match_ruby() {
    use mastodon::models::privacy_policy;

    assert_eq!(
        privacy_policy::DEFAULT_PRIVACY_POLICY.len(),
        std::fs::read_to_string(
            std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
                .join("config/templates/privacy-policy.md")
        )
        .expect("template")
        .len()
    );
    assert_eq!(
        privacy_policy::default_updated_at().and_utc().to_rfc3339(),
        "2022-10-07T00:00:00+00:00"
    );
    assert_eq!(privacy_policy::SETTING_VAR, "site_terms");
    assert_eq!(
        mastodon::models::extended_description::SETTING_VAR,
        "site_extended_description"
    );
}

#[test]
fn the_custom_emoji_and_instance_filters_match_ruby() {
    use mastodon::models::record_filters::{custom_emoji, instance};

    assert_eq!(
        custom_emoji::KEYS,
        ["local", "remote", "by_domain", "shortcode"]
    );
    assert_eq!(instance::KEYS, ["limited", "by_domain", "availability"]);

    let params = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        custom_emoji::relevant_params(&params(&[("local", "1"), ("by_domain", "a.example")])),
        params(&[("local", "1")]),
        "a local filter drops by_domain"
    );
    assert_eq!(
        custom_emoji::relevant_params(&params(&[("local", ""), ("by_domain", "a.example")])),
        params(&[("local", ""), ("by_domain", "a.example")])
    );

    assert_eq!(
        custom_emoji::scope_for("shortcode", " ab ").unwrap(),
        custom_emoji::Scope::Shortcode("ab".to_owned())
    );
    assert!(custom_emoji::scope_for("bogus", "x").is_err());

    assert_eq!(
        instance::scope_for("availability", "failing").unwrap(),
        instance::Scope::Failing
    );
    assert!(matches!(
        instance::scope_for("availability", "nope"),
        Err(ref error) if error.0 == "Unknown availability: nope"
    ));
    assert!(instance::scope_for("bogus", "x").is_err());
}
