use std::collections::HashMap;

use crate::support::corpus::boolean;
use mastodon::models::user_role::{Privilege, UserRole};
use mastodon::policies::{self as pol, Actor, Record};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn everyone_permissions() -> i64 {
    let path = format!("{FIXTURES}policy_roles.tsv");
    let body = std::fs::read_to_string(&path).expect("the role fixture exists");
    let first = body.lines().next().expect("a header row");
    let (label, value) = first.split_once('\t').expect("a tab-separated header");

    assert_eq!(label, "# everyone_permissions");
    value.parse().expect("a permission bitmask")
}

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn role_table(name: &str) -> HashMap<String, Option<UserRole>> {
    let path = format!("{FIXTURES}{name}");
    let body = std::fs::read_to_string(&path).expect("the fixture exists");

    body.lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').map(str::to_owned).collect::<Vec<String>>())
        .skip_while(|row| row[0].starts_with('#'))
        .skip(1)
        .map(|row| {
            let role = if row[1] == "<nil>" && row[2] == "<nil>" {
                None
            } else {
                Some(UserRole {
                    id: match row[1].as_str() {
                        "<nil>" => None,
                        other => Some(other.parse().expect("an id")),
                    },
                    permissions: row[2].parse().expect("permissions"),
                    position: row[3].parse().expect("a position"),
                    ..UserRole::default()
                })
            };

            (row[0].clone(), role)
        })
        .collect()
}

fn optional_id(value: &str) -> Option<i64> {
    match value {
        "<nil>" => None,
        other => Some(other.parse().expect("an id")),
    }
}

fn parse_facts<'a>(facts: &str, target: Option<&'a UserRole>) -> Record<'a> {
    let mut record = Record::default();

    for entry in facts.split(';').filter(|entry| !entry.is_empty()) {
        let (key, value) = match entry.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };

        match key {
            "published?" => record.published = boolean(value),
            "notification_sent?" => record.notification_sent = boolean(value),
            "pending?" => record.pending = boolean(value),
            "confirmed?" => record.confirmed = boolean(value),
            "approved?" => record.approved = boolean(value),
            "instance_actor?" => record.instance_actor = boolean(value),
            "suspended_temporarily?" => record.suspended_temporarily = boolean(value),
            "suspension_origin_local?" => record.suspension_origin_local = boolean(value),
            "appeal_eligible?" => record.appeal_eligible = boolean(value),
            "distributable?" => record.distributable = boolean(value),
            "reported?" => record.reported = boolean(value),
            "viewable_through_normal_policy?" => {
                record.viewable_through_normal_policy = boolean(value)
            }
            "account_id" => record.account_id = optional_id(value),
            "user_id" => record.user_id = optional_id(value),
            "target_account_id" => record.target_account_id = optional_id(value),
            "quoted_account_id" => record.quoted_account_id = optional_id(value),
            "role" | "user_role" => {
                record.role = if value == "<nil>" { None } else { target };
            }
            "account" => {
                record.account_role = if value.starts_with("role:") {
                    target
                } else {
                    None
                };
            }
            "required_permissions" => {
                record.required_permissions = value
                    .split('|')
                    .map(|name| {
                        Privilege::from_name(name)
                            .unwrap_or_else(|| panic!("unknown privilege {name:?}"))
                    })
                    .collect();
            }
            "position" | "id" => {}
            other => panic!("unknown fact {other:?} in {facts:?}"),
        }
    }

    record
}

fn evaluate(
    policy: &str,
    method: &str,
    actor: &Actor,
    record: &Record,
    role_record: Option<&UserRole>,
) -> Option<bool> {
    let answer = match (policy, method) {
        ("AccountWarningPresetPolicy", "index?") => pol::account_warning_preset::index(actor),
        ("AccountWarningPresetPolicy", "create?") => pol::account_warning_preset::create(actor),
        ("AccountWarningPresetPolicy", "update?") => pol::account_warning_preset::update(actor),
        ("AccountWarningPresetPolicy", "destroy?") => pol::account_warning_preset::destroy(actor),

        ("AnnouncementPolicy", "index?") => pol::announcement::index(actor),
        ("AnnouncementPolicy", "create?") => pol::announcement::create(actor),
        ("AnnouncementPolicy", "update?") => pol::announcement::update(actor),
        ("AnnouncementPolicy", "destroy?") => pol::announcement::destroy(actor),
        ("AnnouncementPolicy", "distribute?") => pol::announcement::distribute(actor, record),

        ("AuditLogPolicy", "index?") => pol::audit_log::index(actor),

        ("Admin::StatusPolicy", "index?") => pol::admin_status::index(actor),
        ("Admin::StatusPolicy", "show?") => pol::admin_status::show(actor, record),
        ("Admin::StatusPolicy", "destroy?") => pol::admin_status::destroy(actor),
        ("Admin::StatusPolicy", "update?") => pol::admin_status::update(actor),
        ("Admin::StatusPolicy", "review?") => pol::admin_status::review(actor),

        ("CanonicalEmailBlockPolicy", "index?") => pol::canonical_email_block::index(actor),
        ("CanonicalEmailBlockPolicy", "show?") => pol::canonical_email_block::show(actor),
        ("CanonicalEmailBlockPolicy", "test?") => pol::canonical_email_block::test(actor),
        ("CanonicalEmailBlockPolicy", "create?") => pol::canonical_email_block::create(actor),
        ("CanonicalEmailBlockPolicy", "destroy?") => pol::canonical_email_block::destroy(actor),

        ("CustomEmojiPolicy", "index?") => pol::custom_emoji::index(actor),
        ("CustomEmojiPolicy", "create?") => pol::custom_emoji::create(actor),
        ("CustomEmojiPolicy", "update?") => pol::custom_emoji::update(actor),
        ("CustomEmojiPolicy", "copy?") => pol::custom_emoji::copy(actor),
        ("CustomEmojiPolicy", "enable?") => pol::custom_emoji::enable(actor),
        ("CustomEmojiPolicy", "disable?") => pol::custom_emoji::disable(actor),
        ("CustomEmojiPolicy", "destroy?") => pol::custom_emoji::destroy(actor),

        ("Admin::ServerCheckPolicy", "index?") => pol::server_check::index(actor),
        ("DashboardPolicy", "index?") => pol::dashboard::index(actor),

        ("DeliveryPolicy", "clear_delivery_errors?") => pol::delivery::clear_delivery_errors(actor),
        ("DeliveryPolicy", "restart_delivery?") => pol::delivery::restart_delivery(actor),
        ("DeliveryPolicy", "stop_delivery?") => pol::delivery::stop_delivery(actor),

        ("DomainAllowPolicy", "index?") => pol::domain_allow::index(actor),
        ("DomainAllowPolicy", "show?") => pol::domain_allow::show(actor),
        ("DomainAllowPolicy", "create?") => pol::domain_allow::create(actor),
        ("DomainAllowPolicy", "destroy?") => pol::domain_allow::destroy(actor),

        ("DomainBlockPolicy", "index?") => pol::domain_block::index(actor),
        ("DomainBlockPolicy", "show?") => pol::domain_block::show(actor),
        ("DomainBlockPolicy", "create?") => pol::domain_block::create(actor),
        ("DomainBlockPolicy", "update?") => pol::domain_block::update(actor),
        ("DomainBlockPolicy", "destroy?") => pol::domain_block::destroy(actor),

        ("EmailDomainBlockPolicy", "index?") => pol::email_domain_block::index(actor),
        ("EmailDomainBlockPolicy", "show?") => pol::email_domain_block::show(actor),
        ("EmailDomainBlockPolicy", "create?") => pol::email_domain_block::create(actor),
        ("EmailDomainBlockPolicy", "destroy?") => pol::email_domain_block::destroy(actor),

        ("EmailSubscriptionPolicy", "index?") => pol::email_subscription::index(actor),

        ("FollowRecommendationPolicy", "show?") => pol::follow_recommendation::show(actor),
        ("FollowRecommendationPolicy", "suppress?") => pol::follow_recommendation::suppress(actor),
        ("FollowRecommendationPolicy", "unsuppress?") => {
            pol::follow_recommendation::unsuppress(actor)
        }

        ("InstancePolicy", "index?") => pol::instance::index(actor),
        ("InstancePolicy", "show?") => pol::instance::show(actor),
        ("InstancePolicy", "destroy?") => pol::instance::destroy(actor),

        ("IpBlockPolicy", "index?") => pol::ip_block::index(actor),
        ("IpBlockPolicy", "show?") => pol::ip_block::show(actor),
        ("IpBlockPolicy", "create?") => pol::ip_block::create(actor),
        ("IpBlockPolicy", "update?") => pol::ip_block::update(actor),
        ("IpBlockPolicy", "destroy?") => pol::ip_block::destroy(actor),

        ("ModerationSubscriptionPolicy", "index?") => pol::moderation_subscription::index(actor),
        ("ModerationSubscriptionPolicy", "show?") => pol::moderation_subscription::show(actor),
        ("ModerationSubscriptionPolicy", "create?") => pol::moderation_subscription::create(actor),
        ("ModerationSubscriptionPolicy", "update?") => pol::moderation_subscription::update(actor),
        ("ModerationSubscriptionPolicy", "destroy?") => {
            pol::moderation_subscription::destroy(actor)
        }
        ("ModerationSuggestionPolicy", "index?") => pol::moderation_suggestion::index(actor),
        ("ModerationSuggestionPolicy", "show?") => pol::moderation_suggestion::show(actor),
        ("ModerationSuggestionPolicy", "dismiss?") => pol::moderation_suggestion::dismiss(actor),
        ("ModerationSuggestionPolicy", "apply?") => pol::moderation_suggestion::apply(actor),
        ("PreviewCardPolicy", "index?") => pol::preview_card::index(actor),
        ("PreviewCardPolicy", "review?") => pol::preview_card::review(actor),
        ("PreviewCardProviderPolicy", "index?") => pol::preview_card_provider::index(actor),
        ("PreviewCardProviderPolicy", "review?") => pol::preview_card_provider::review(actor),

        ("RelayPolicy", "update?") => pol::relay::update(actor),

        ("ReportPolicy", "update?") => pol::report::update(actor),
        ("ReportPolicy", "index?") => pol::report::index(actor),
        ("ReportPolicy", "show?") => pol::report::show(actor),

        ("RulePolicy", "index?") => pol::rule::index(actor),
        ("RulePolicy", "create?") => pol::rule::create(actor),
        ("RulePolicy", "update?") => pol::rule::update(actor),
        ("RulePolicy", "destroy?") => pol::rule::destroy(actor),

        ("SettingsPolicy", "update?") => pol::settings::update(actor),
        ("SettingsPolicy", "show?") => pol::settings::show(actor),
        ("SettingsPolicy", "destroy?") => pol::settings::destroy(actor),

        ("SoftwareUpdatePolicy", "index?") => pol::software_update::index(actor),

        ("TagPolicy", "index?") => pol::tag::index(actor),
        ("TagPolicy", "show?") => pol::tag::show(actor),
        ("TagPolicy", "update?") => pol::tag::update(actor),
        ("TagPolicy", "review?") => pol::tag::review(actor),

        ("UsernameBlockPolicy", "index?") => pol::username_block::index(actor),
        ("UsernameBlockPolicy", "create?") => pol::username_block::create(actor),
        ("UsernameBlockPolicy", "update?") => pol::username_block::update(actor),
        ("UsernameBlockPolicy", "destroy?") => pol::username_block::destroy(actor),

        ("AppealPolicy", "index?") => pol::appeal::index(actor),
        ("AppealPolicy", "show?") => pol::appeal::show(actor),
        ("AppealPolicy", "approve?") => pol::appeal::approve(actor, record),
        ("AppealPolicy", "reject?") => pol::appeal::reject(actor, record),

        ("InvitePolicy", "index?") => pol::invite::index(actor),
        ("InvitePolicy", "create?") => pol::invite::create(actor),
        ("InvitePolicy", "deactivate_all?") => pol::invite::deactivate_all(actor),
        ("InvitePolicy", "destroy?") => pol::invite::destroy(actor, record),

        ("TermsOfServicePolicy", "index?") => pol::terms_of_service::index(actor),
        ("TermsOfServicePolicy", "create?") => pol::terms_of_service::create(actor),
        ("TermsOfServicePolicy", "distribute?") => pol::terms_of_service::distribute(actor, record),
        ("TermsOfServicePolicy", "update?") => pol::terms_of_service::update(actor, record),
        ("TermsOfServicePolicy", "destroy?") => pol::terms_of_service::destroy(actor, record),

        ("UserPolicy", "reset_password?") => pol::user::reset_password(actor, record),
        ("UserPolicy", "change_email?") => pol::user::change_email(actor, record),
        ("UserPolicy", "disable_2fa?") => pol::user::disable_2fa(actor, record),
        ("UserPolicy", "change_role?") => pol::user::change_role(actor, record),
        ("UserPolicy", "confirm?") => pol::user::confirm(actor, record),
        ("UserPolicy", "enable?") => pol::user::enable(actor),
        ("UserPolicy", "approve?") => pol::user::approve(actor, record),
        ("UserPolicy", "reject?") => pol::user::reject(actor, record),
        ("UserPolicy", "disable?") => pol::user::disable(actor, record),

        ("AccountPolicy", "index?") => pol::account::index(actor),
        ("AccountPolicy", "show?") => pol::account::show(actor),
        ("AccountPolicy", "warn?") => pol::account::warn(actor, record),
        ("AccountPolicy", "sensitive?") => pol::account::sensitive(actor, record),
        ("AccountPolicy", "silence?") => pol::account::silence(actor, record),
        ("AccountPolicy", "remove_avatar?") => pol::account::remove_avatar(actor, record),
        ("AccountPolicy", "remove_header?") => pol::account::remove_header(actor, record),
        ("AccountPolicy", "suspend?") => pol::account::suspend(actor, record),
        ("AccountPolicy", "destroy?") => pol::account::destroy(actor, record),
        ("AccountPolicy", "unsuspend?") => pol::account::unsuspend(actor, record),
        ("AccountPolicy", "unsensitive?") => pol::account::unsensitive(actor),
        ("AccountPolicy", "unsilence?") => pol::account::unsilence(actor),
        ("AccountPolicy", "redownload?") => pol::account::redownload(actor),
        ("AccountPolicy", "memorialize?") => pol::account::memorialize(actor, record),
        ("AccountPolicy", "unblock_email?") => pol::account::unblock_email(actor),
        ("AccountPolicy", "review?") => pol::account::review(actor),

        ("AccountModerationNotePolicy", "create?") => pol::account_moderation_note::create(actor),
        ("AccountModerationNotePolicy", "destroy?") => {
            pol::account_moderation_note::destroy(actor, record)
        }
        ("InstanceModerationNotePolicy", "create?") => pol::instance_moderation_note::create(actor),
        ("InstanceModerationNotePolicy", "destroy?") => {
            pol::instance_moderation_note::destroy(actor, record)
        }
        ("ReportNotePolicy", "create?") => pol::report_note::create(actor),
        ("ReportNotePolicy", "destroy?") => pol::report_note::destroy(actor, record),

        ("AccountWarningPolicy", "show?") => pol::account_warning::show(actor, record),
        ("AccountWarningPolicy", "appeal?") => pol::account_warning::appeal(actor, record),

        ("QuotePolicy", "revoke?") => pol::quote::revoke(actor, record),

        ("UserRolePolicy", "index?") => pol::user_role::index(actor),
        ("UserRolePolicy", "create?") => pol::user_role::create(actor),
        ("UserRolePolicy", "update?") => pol::user_role::update(actor, role_record?),
        ("UserRolePolicy", "destroy?") => pol::user_role::destroy(actor, role_record?),

        ("WebhookPolicy", "index?") => pol::webhook::index(actor),
        ("WebhookPolicy", "create?") => pol::webhook::create(actor),
        ("WebhookPolicy", "show?") => pol::webhook::show(actor),
        ("WebhookPolicy", "enable?") => pol::webhook::enable(actor),
        ("WebhookPolicy", "disable?") => pol::webhook::disable(actor),
        ("WebhookPolicy", "rotate_secret?") => pol::webhook::rotate_secret(actor),
        ("WebhookPolicy", "update?") => pol::webhook::update(actor, record),
        ("WebhookPolicy", "destroy?") => pol::webhook::destroy(actor, record),

        ("CollectionItemPolicy", _) => return None,

        (policy, method) => panic!("unhandled policy {policy}#{method}"),
    };

    Some(answer)
}

#[test]
fn every_ported_policy_matches_ruby() {
    let acting_roles = role_table("policy_roles.tsv");
    let target_roles = role_table("policy_target_roles.tsv");
    let everyone = everyone_permissions();

    let corpus = rows("policies.tsv");
    assert!(corpus.len() > 45_000, "corpus shrank to {}", corpus.len());

    let mut compared = 0;
    let mut skipped = 0;
    let mut trues = 0;

    for row in &corpus {
        let (policy, method, role_name, target_name, actor_kind, facts, expected) = (
            &row[0],
            &row[1],
            &row[2],
            &row[3],
            &row[4],
            &row[5],
            boolean(&row[6]),
        );

        let signed_in = match actor_kind.as_str() {
            "signed_in" => true,
            "signed_out" => false,
            other => panic!("unknown actor kind {other:?}"),
        };

        let acting = acting_roles
            .get(role_name)
            .unwrap_or_else(|| panic!("unknown role {role_name}"))
            .as_ref()
            .expect("acting roles are never nil");

        let target = target_roles
            .get(target_name)
            .unwrap_or_else(|| panic!("unknown target {target_name}"))
            .as_ref();

        let actor = Actor {
            role: acting,
            everyone_permissions: everyone,
            current_account_id: signed_in.then_some(99),
            current_user_id: signed_in.then_some(77),
        };

        let record = parse_facts(facts, target);

        let role_record = if facts.starts_with("is_role") {
            Some(target.cloned().unwrap_or(UserRole {
                id: None,
                position: -1,
                ..UserRole::default()
            }))
        } else {
            None
        };

        match evaluate(policy, method, &actor, &record, role_record.as_ref()) {
            Some(actual) => {
                assert_eq!(
                    actual, expected,
                    "{policy}#{method} role={role_name} target={target_name} facts={facts}"
                );
                compared += 1;
                if expected {
                    trues += 1;
                }
            }
            None => skipped += 1,
        }
    }

    assert!(compared > 43_000, "only {compared} rows compared");
    assert!(
        trues > 6_000,
        "only {trues} rows answered true; the sweep is lopsided"
    );
    assert!(skipped < 800, "{skipped} rows skipped; more than expected");
}

#[test]
fn the_everyone_role_grants_invite_users() {
    let everyone = everyone_permissions();

    let plain = UserRole {
        id: Some(1),
        permissions: 0,
        position: 10,
        ..UserRole::default()
    };

    let actor = Actor {
        role: &plain,
        everyone_permissions: everyone,
        current_account_id: Some(99),
        current_user_id: Some(77),
    };

    assert!(
        pol::invite::create(&actor),
        "everyone can create invites by default"
    );
    assert!(!pol::invite::index(&actor), "...but not manage them");
}

#[test]
fn the_role_matrix_is_discriminating() {
    let roles = role_table("policy_roles.tsv");

    assert!(roles.len() > 20, "the matrix shrank to {}", roles.len());

    let single = roles
        .values()
        .flatten()
        .filter(|role| role.permissions.count_ones() == 1)
        .count();

    assert!(single >= 18, "only {single} single-privilege roles");

    let positions: Vec<i32> = roles.values().flatten().map(|role| role.position).collect();

    assert!(positions.iter().any(|&p| p < 30));
    assert!(positions.iter().any(|&p| p > 30));
}
