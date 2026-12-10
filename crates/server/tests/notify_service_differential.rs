use mastodon::app::services::notify_service::{NotificationPolicyFacts, NotifyFacts};
use serde_json::Value;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/notify_service.jsonl"
);

fn b(facts: &Value, key: &str) -> bool {
    facts[key]
        .as_bool()
        .unwrap_or_else(|| panic!("missing bool fact {key}"))
}

fn build(facts: &Value) -> NotifyFacts {
    NotifyFacts {
        notification_type: facts["type"].as_str().unwrap().to_owned(),
        recipient_unavailable: b(facts, "recipient_unavailable"),
        from_self: b(facts, "from_self"),
        from_staff: b(facts, "from_staff"),
        recipient_domain_blocking: b(facts, "recipient_domain_blocking"),
        blocking: b(facts, "blocking"),
        muting_notifications: b(facts, "muting_notifications"),
        conversation_muted: b(facts, "conversation_muted"),
        blocked_mention: b(facts, "blocked_mention"),
        override_for_sender: b(facts, "override_for_sender"),
        not_following: b(facts, "not_following"),
        not_follower: b(facts, "not_follower"),
        new_account: b(facts, "new_account"),
        target_direct_visibility: b(facts, "target_direct_visibility"),
        response_to_recipient: b(facts, "response_to_recipient"),
        silenced_option: b(facts, "silenced_option"),
        sender_silenced: b(facts, "sender_silenced"),
        from_bot: b(facts, "from_bot"),
        policy: NotificationPolicyFacts {
            drop_not_following: b(facts, "drop_not_following"),
            drop_not_followers: b(facts, "drop_not_followers"),
            drop_new_accounts: b(facts, "drop_new_accounts"),
            drop_private_mentions: b(facts, "drop_private_mentions"),
            drop_limited_accounts: b(facts, "drop_limited_accounts"),
            drop_bots: b(facts, "drop_bots"),
            filter_not_following: b(facts, "filter_not_following"),
            filter_not_followers: b(facts, "filter_not_followers"),
            filter_new_accounts: b(facts, "filter_new_accounts"),
            filter_private_mentions: b(facts, "filter_private_mentions"),
            filter_limited_accounts: b(facts, "filter_limited_accounts"),
            filter_bots: b(facts, "filter_bots"),
        },
    }
}

#[test]
fn notify_conditions_match_ruby() {
    let body = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|e| panic!("{FIXTURE}: {e} — regenerate the fixtures"));
    let rows: Vec<Value> = body
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 37, "notify_service corpus changed size");

    for row in &rows {
        let label = row["label"].as_str().unwrap();
        let facts = build(&row["facts"]);
        assert_eq!(
            facts.drop(),
            row["drop"].as_bool().unwrap(),
            "drop: {label}"
        );
        assert_eq!(
            facts.filter(),
            row["filter"].as_bool().unwrap(),
            "filter: {label}"
        );
    }
}
