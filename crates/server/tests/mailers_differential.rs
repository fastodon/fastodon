use std::collections::BTreeMap;

use chrono::DateTime;
use mastodon::app::mailers::{
    admin_mailer, application_mailer, email_subscription_mailer, notification_mailer, user_mailer,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/mailer_metadata.json")).unwrap()
}

fn parsed_mime_shape(message: &mastodon::app::mailers::delivery::PreparedMessage) -> Value {
    fn part(part: &mailparse::ParsedMail<'_>) -> Value {
        let charset = part
            .ctype
            .params
            .get("charset")
            .map(|value| value.to_ascii_uppercase())
            .unwrap_or_else(|| "UTF-8".to_owned());
        let transfer_encoding = part
            .headers
            .get_first_value("Content-Transfer-Encoding")
            .unwrap_or_else(|| "7bit".to_owned());
        serde_json::json!({
            "mime_type": part.ctype.mimetype,
            "charset": charset,
            "transfer_encoding": transfer_encoding,
        })
    }
    use mailparse::MailHeaderMap;
    let parsed = mailparse::parse_mail(message.formatted()).unwrap();
    let message_id = parsed.headers.get_first_value("Message-ID").unwrap();
    let mut shape = part(&parsed);
    shape["from"] = Value::String(parsed.headers.get_first_value("From").unwrap());
    shape["message_id_domain"] = Value::String(
        message_id
            .split_once('@')
            .unwrap()
            .1
            .trim_end_matches('>')
            .to_owned(),
    );
    shape["parts"] = Value::Array(parsed.subparts.iter().map(part).collect());
    shape
}

fn normalized_html(value: &str) -> Value {
    fn collapse(value: &str) -> String {
        let mut output = String::new();
        let mut whitespace = false;
        for character in value.chars() {
            if character.is_ascii_whitespace() {
                whitespace = true;
            } else {
                if whitespace && !output.is_empty() {
                    output.push(' ');
                }
                whitespace = false;
                output.push(character);
            }
        }
        output
    }

    fn node(value: &mastodon::vendor::html5_serialize::Dom) -> Option<Value> {
        use mastodon::vendor::html5_serialize::Dom;
        match value {
            Dom::Element {
                name,
                attributes,
                children,
            } => {
                let attributes = attributes
                    .iter()
                    .cloned()
                    .collect::<BTreeMap<String, String>>();
                Some(serde_json::json!({
                    "name": name,
                    "attributes": attributes,
                    "children": children.iter().filter_map(node).collect::<Vec<_>>(),
                }))
            }
            Dom::Text(text) => {
                let text = collapse(text);
                (!text.is_empty()).then(|| Value::String(text))
            }
            Dom::Raw(raw) => Some(Value::String(raw.clone())),
            Dom::Comment(_) | Dom::Doctype(_) => None,
        }
    }

    let document = mastodon::vendor::html_parse::parse_document(value);
    Value::Array(
        mastodon::vendor::html5_serialize::Dom::from_html(&document)
            .iter()
            .filter_map(node)
            .collect(),
    )
}

fn first_difference(left: &Value, right: &Value, path: &str) -> Option<String> {
    match (left, right) {
        (Value::Array(left), Value::Array(right)) => {
            if left.len() != right.len() {
                return Some(format!("{path}.length: {} != {}", left.len(), right.len()));
            }
            left.iter()
                .zip(right)
                .enumerate()
                .find_map(|(index, (left, right))| {
                    first_difference(left, right, &format!("{path}[{index}]"))
                })
        }
        (Value::Object(left), Value::Object(right)) => {
            if left.keys().collect::<Vec<_>>() != right.keys().collect::<Vec<_>>() {
                return Some(format!(
                    "{path}.keys: {:?} != {:?}",
                    left.keys().collect::<Vec<_>>(),
                    right.keys().collect::<Vec<_>>()
                ));
            }
            left.iter().find_map(|(key, left)| {
                first_difference(left, &right[key], &format!("{path}.{key}"))
            })
        }
        _ if left != right => Some(format!("{path}: {left:?} != {right:?}")),
        _ => None,
    }
}

fn metadata_value(metadata: application_mailer::Metadata) -> Value {
    serde_json::json!({
        "to": metadata.to,
        "subject": metadata.subject,
        "headers": metadata.headers,
    })
}

fn subscription_html_context<'a>(
    input: &'a Value,
    unsubscribe_url: &'a str,
) -> email_subscription_mailer::HtmlContext<'a> {
    email_subscription_mailer::HtmlContext {
        locale: "en",
        root_url: input["root_url"].as_str().unwrap(),
        logo_url: input["logo_url"].as_str().unwrap(),
        site_hostname: input["local_domain"].as_str().unwrap(),
        account_username: input["account_username"].as_str().unwrap(),
        account_display_name: input["account_display_name"].as_str().unwrap(),
        account_avatar_url: input["account_avatar_url"].as_str().unwrap(),
        unsubscribe_url,
        privacy_policy_url: input["privacy_policy_url"].as_str().unwrap(),
        available_sign_up_url: input["available_sign_up_url"].as_str().unwrap(),
        email_footer_text: None,
    }
}

fn html_account(value: &Value) -> application_mailer::HtmlAccount<'_> {
    application_mailer::HtmlAccount {
        name: value["name"].as_str().unwrap(),
        acct: value["acct"].as_str().unwrap(),
        avatar_url: value["avatar_url"].as_str().unwrap(),
        header_url: value["header_url"].as_str().unwrap(),
        statuses_count: value["statuses_count"].as_str().unwrap(),
        statuses_label: value["statuses_label"].as_str().unwrap(),
        following_count: value["following_count"].as_str().unwrap(),
        following_label: value["following_label"].as_str().unwrap(),
        followers_count: value["followers_count"].as_str().unwrap(),
        followers_label: value["followers_label"].as_str().unwrap(),
    }
}

fn html_media(value: &Value) -> Vec<notification_mailer::HtmlMedia<'_>> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| match item["kind"].as_str().unwrap() {
            "image" => notification_mailer::HtmlMedia::Image {
                url: item["url"].as_str().unwrap(),
                description: item["description"].as_str().unwrap(),
            },
            "link" => notification_mailer::HtmlMedia::Link {
                url: item["url"].as_str().unwrap(),
            },
            _ => unreachable!(),
        })
        .collect()
}

fn nested_html_status<'a>(
    value: &'a Value,
    media: &'a [notification_mailer::HtmlMedia<'a>],
) -> notification_mailer::NestedHtmlStatus<'a> {
    notification_mailer::NestedHtmlStatus {
        account_name: value["account"]["name"].as_str().unwrap(),
        account_acct: value["account"]["pretty_acct"].as_str().unwrap(),
        account_avatar_url: value["account"]["avatar_url"].as_str().unwrap(),
        spoiler_text: value["spoiler_text"].as_str().unwrap(),
        content_html: value["content_html"].as_str().unwrap(),
        media,
        created_at: value["created_at"].as_str().unwrap(),
        url: value["url"].as_str().unwrap(),
    }
}

fn html_status<'a>(
    value: &'a Value,
    media: &'a [notification_mailer::HtmlMedia<'a>],
    quote_media: &'a [notification_mailer::HtmlMedia<'a>],
) -> notification_mailer::HtmlStatus<'a> {
    notification_mailer::HtmlStatus {
        account_name: value["account"]["name"].as_str().unwrap(),
        account_acct: value["account"]["pretty_acct"].as_str().unwrap(),
        account_avatar_url: value["account"]["avatar_url"].as_str().unwrap(),
        spoiler_text: value["spoiler_text"].as_str().unwrap(),
        content_html: value["content_html"].as_str().unwrap(),
        media,
        created_at: value["created_at"].as_str().unwrap(),
        url: value["url"].as_str().unwrap(),
        quote: value["quote"]
            .as_object()
            .map(|_| nested_html_status(&value["quote"], quote_media)),
    }
}

#[test]
fn application_admin_and_notification_metadata_match_rails() {
    let fixture = fixture();
    for row in fixture["email_addresses"].as_array().unwrap() {
        assert_eq!(
            application_mailer::email_address_with_name(
                row[0].as_str().unwrap(),
                row[1].as_str().unwrap()
            ),
            row[2]
        );
    }

    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let admin = &fixture["admin"];
    let recipient = admin["recipient_email"].as_str().unwrap();
    let domain = admin["local_domain"].as_str().unwrap();
    assert_eq!(
        metadata_value(
            admin_mailer::metadata(
                admin_mailer::Action::NewCriticalSoftwareUpdates,
                &translations,
                recipient,
                domain,
            )
            .unwrap()
        ),
        admin["critical"]
    );
    assert_eq!(
        metadata_value(
            admin_mailer::metadata(
                admin_mailer::Action::AutoCloseRegistrations,
                &translations,
                recipient,
                domain,
            )
            .unwrap()
        ),
        admin["auto_close"]
    );
    let routes = mastodon::config::Routes::new(domain, true);
    assert_eq!(
        admin_mailer::auto_close_registrations_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            domain,
            &routes,
        ),
        admin["auto_close_text"]
    );
    assert_eq!(
        admin_mailer::software_updates_text(
            true,
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            &[],
            &routes,
        ),
        admin["critical_text"]
    );
    assert_eq!(
        admin_mailer::software_updates_text(
            false,
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            &[],
            &routes,
        ),
        admin["software_text"]
    );
    let report = &admin["report_input"];
    assert_eq!(
        admin_mailer::report_text(
            true,
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            report["target"].as_str().unwrap(),
            report["reporter"].as_str().unwrap(),
            report["local_report_url"].as_str().unwrap(),
        ),
        admin["local_report_text"]
    );
    assert_eq!(
        admin_mailer::report_text(
            false,
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            report["target"].as_str().unwrap(),
            report["remote_reporter_domain"].as_str().unwrap(),
            report["remote_report_url"].as_str().unwrap(),
        ),
        admin["remote_report_text"]
    );
    let appeal = &admin["appeal_input"];
    assert_eq!(
        admin_mailer::appeal_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            &admin_mailer::Appeal {
                target: appeal["target"].as_str().unwrap(),
                action_taken_by: appeal["action_taken_by"].as_str().unwrap(),
                date: appeal["date"].as_str().unwrap(),
                action: appeal["action"].as_str().unwrap(),
                text: appeal["text"].as_str().unwrap(),
                strike_url: appeal["url"].as_str().unwrap(),
            },
        ),
        admin["appeal_text"]
    );
    let pending = &admin["pending_input"];
    assert_eq!(
        admin_mailer::pending_account_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            pending["email"].as_str().unwrap(),
            pending["username"].as_str().unwrap(),
            pending["sign_up_ip"].as_str().unwrap(),
            pending["invite_text"].as_str(),
            pending["url"].as_str().unwrap(),
        ),
        admin["pending_text"]
    );
    assert_eq!(
        metadata_value(
            admin_mailer::metadata(
                admin_mailer::Action::NewModerationSuggestions,
                &translations,
                recipient,
                domain,
            )
            .unwrap()
        ),
        admin["moderation_suggestions"]
    );
    assert_eq!(
        admin_mailer::moderation_suggestions_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            admin["moderation_suggestions_url"].as_str().unwrap(),
        ),
        admin["moderation_suggestions_text"]
    );
    let pending_accounts = admin["pending_accounts_input"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| admin_mailer::PendingAccount {
            email: account["email"].as_str().unwrap(),
            username: account["username"].as_str().unwrap(),
            sign_up_ip: account["sign_up_ip"].as_str().unwrap(),
            invite_text: account["invite_text"].as_str(),
            account_url: account["url"].as_str().unwrap(),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        admin_mailer::pending_accounts_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            domain,
            &pending_accounts,
        ),
        admin["pending_accounts_text"]
    );
    assert_eq!(
        metadata_value(
            admin_mailer::metadata(
                admin_mailer::Action::NewPendingAccounts,
                &translations,
                recipient,
                domain,
            )
            .unwrap()
        ),
        admin["pending_accounts"]
    );
    let trends = &admin["trends_input"];
    let links = [admin_mailer::TrendingLink {
        title: trends["link"]["title"].as_str().unwrap(),
        url: trends["link"]["url"].as_str().unwrap(),
        language: trends["link"]["language"].as_str().unwrap(),
        today: trends["link"]["today"].as_u64().unwrap(),
        yesterday: trends["link"]["yesterday"].as_u64().unwrap(),
        score: trends["link"]["score"].as_str().unwrap(),
    }];
    let tags = [admin_mailer::TrendingTag {
        display_name: trends["tag"]["display_name"].as_str().unwrap(),
        today: trends["tag"]["today"].as_u64().unwrap(),
        yesterday: trends["tag"]["yesterday"].as_u64().unwrap(),
        score: trends["tag"]["score"].as_str().unwrap(),
    }];
    let statuses = [admin_mailer::TrendingStatus {
        url: trends["status"]["url"].as_str().unwrap(),
        language: trends["status"]["language"].as_str().unwrap(),
        score: trends["status"]["score"].as_str().unwrap(),
    }];
    assert_eq!(
        admin_mailer::trends_text(
            &translations,
            admin["recipient_name"].as_str().unwrap(),
            &links,
            &tags,
            &statuses,
            &routes,
        )
        .unwrap(),
        admin["trends_text"]
    );
    assert!(admin_mailer::trends_text(
        &translations,
        admin["recipient_name"].as_str().unwrap(),
        &[],
        &[],
        &[],
        &routes,
    )
    .is_none());
    assert!(admin_mailer::metadata(
        admin_mailer::Action::NewTrends { any_present: false },
        &translations,
        recipient,
        domain,
    )
    .is_none());

    let subscription = &fixture["email_subscription"];
    let input = &subscription["input"];
    let confirmation = email_subscription_mailer::metadata(
        email_subscription_mailer::Action::Confirmation,
        &translations,
        input["email"].as_str().unwrap(),
        input["account_username"].as_str().unwrap(),
        input["account_display_name"].as_str().unwrap(),
        input["local_domain"].as_str().unwrap(),
        input["confirmation_unsubscribe_url"].as_str().unwrap(),
    );
    assert_eq!(
        metadata_value(confirmation.metadata),
        subscription["confirmation"]
    );
    assert!(!confirmation.use_bulk_delivery);
    assert!(confirmation.skip_preferences_link);
    assert_eq!(
        email_subscription_mailer::confirmation_text(
            &translations,
            input["account_username"].as_str().unwrap(),
            input["account_display_name"].as_str().unwrap(),
            input["local_domain"].as_str().unwrap(),
            input["confirmation_url"].as_str().unwrap(),
            input["confirmation_unsubscribe_url"].as_str().unwrap(),
        ),
        subscription["confirmation_text"]
    );
    let notification = email_subscription_mailer::metadata(
        email_subscription_mailer::Action::Notification {
            status_count: 1,
            first_status_text: input["first_status_text"].as_str().unwrap(),
        },
        &translations,
        input["email"].as_str().unwrap(),
        input["account_username"].as_str().unwrap(),
        input["account_display_name"].as_str().unwrap(),
        input["local_domain"].as_str().unwrap(),
        input["notification_unsubscribe_url"].as_str().unwrap(),
    );
    assert_eq!(
        metadata_value(notification.metadata),
        subscription["notification"]
    );
    assert!(notification.use_bulk_delivery);
    let statuses = [notification_mailer::TextStatus {
        spoiler_text: input["first_status_spoiler_text"].as_str().unwrap(),
        text: input["first_status_text"].as_str().unwrap(),
        quoted_text: input["first_status_quoted_text"].as_str(),
        url: input["first_status_url"].as_str().unwrap(),
    }];
    assert_eq!(
        email_subscription_mailer::notification_text(
            &translations,
            input["account_username"].as_str().unwrap(),
            input["account_display_name"].as_str().unwrap(),
            &statuses,
            input["notification_unsubscribe_url"].as_str().unwrap(),
        ),
        subscription["notification_text"]
    );

    let user = &fixture["user"];
    for (action, expected) in user["cases"].as_object().unwrap() {
        let plan = user_mailer::metadata(
            &user_mailer::Input {
                action,
                email: user["input"]["email"].as_str().unwrap(),
                unconfirmed_email: None,
                pending_reconfirmation: false,
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                date: None,
                warning_action: None,
                account_address: None,
                reply_to: None,
            },
            &translations,
        )
        .unwrap();
        assert_eq!(metadata_value(plan.metadata), *expected);
        let links = user["links"][action]
            .as_array()
            .unwrap()
            .iter()
            .map(|link| link.as_str().unwrap())
            .collect::<Vec<_>>();
        let routes =
            mastodon::config::Routes::new(user["input"]["local_domain"].as_str().unwrap(), true);
        assert_eq!(
            user_mailer::text(
                &user_mailer::TextInput {
                    action,
                    local_domain: user["input"]["local_domain"].as_str().unwrap(),
                    approved: user["input"]["approved"].as_bool().unwrap(),
                    remote_ip: user["input"]["suspicious_remote_ip"].as_str(),
                    user_agent: user["input"]["suspicious_user_agent"].as_str(),
                    timestamp: user["input"]["suspicious_timestamp"].as_str(),
                    sign_in_token: None,
                    new_email: None,
                    links: &links,
                    preferences_url: &routes.settings_preferences_url(),
                },
                &translations,
            )
            .unwrap(),
            user["texts"][action]
        );
    }
    let reconfirmation = &user["special"]["reconfirmation"];
    let reconfirmation_input = &reconfirmation["input"];
    let reconfirmation_plan = user_mailer::metadata(
        &user_mailer::Input {
            action: "confirmation_instructions",
            email: reconfirmation_input["email"].as_str().unwrap(),
            unconfirmed_email: reconfirmation_input["unconfirmed_email"].as_str(),
            pending_reconfirmation: reconfirmation_input["pending_reconfirmation"]
                .as_bool()
                .unwrap(),
            local_domain: user["input"]["local_domain"].as_str().unwrap(),
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        &translations,
    )
    .unwrap();
    assert_eq!(
        metadata_value(reconfirmation_plan.metadata),
        reconfirmation["expected"]
    );
    let reconfirmation_links = reconfirmation["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|link| link.as_str().unwrap())
        .collect::<Vec<_>>();
    let preferences_url =
        mastodon::config::Routes::new(user["input"]["local_domain"].as_str().unwrap(), true)
            .settings_preferences_url();
    assert_eq!(
        user_mailer::text(
            &user_mailer::TextInput {
                action: "reconfirmation_instructions",
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                approved: true,
                remote_ip: None,
                user_agent: None,
                timestamp: None,
                sign_in_token: None,
                new_email: reconfirmation_input["unconfirmed_email"].as_str(),
                links: &reconfirmation_links,
                preferences_url: &preferences_url,
            },
            &translations,
        )
        .unwrap(),
        reconfirmation["text"]
    );
    let email_changed = &user["special"]["email_changed"];
    let email_changed_input = &email_changed["input"];
    let email_changed_plan = user_mailer::metadata(
        &user_mailer::Input {
            action: "email_changed",
            email: email_changed_input["email"].as_str().unwrap(),
            unconfirmed_email: email_changed_input["unconfirmed_email"].as_str(),
            pending_reconfirmation: false,
            local_domain: user["input"]["local_domain"].as_str().unwrap(),
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        &translations,
    )
    .unwrap();
    assert_eq!(
        metadata_value(email_changed_plan.metadata),
        email_changed["expected"]
    );
    assert_eq!(
        user_mailer::text(
            &user_mailer::TextInput {
                action: "email_changed",
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                approved: true,
                remote_ip: None,
                user_agent: None,
                timestamp: None,
                sign_in_token: None,
                new_email: email_changed_input["unconfirmed_email"].as_str(),
                links: &[],
                preferences_url: &preferences_url,
            },
            &translations,
        )
        .unwrap(),
        email_changed["text"]
    );
    for action in [
        "announcement_published",
        "appeal_approved",
        "appeal_rejected",
        "backup_ready",
        "terms_of_service_changed",
    ] {
        let case = &user["special"][action];
        let date = case["subject_date"].as_str();
        let plan = user_mailer::metadata(
            &user_mailer::Input {
                action,
                email: user["input"]["email"].as_str().unwrap(),
                unconfirmed_email: None,
                pending_reconfirmation: false,
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                date,
                warning_action: None,
                account_address: None,
                reply_to: None,
            },
            &translations,
        )
        .unwrap();
        assert_eq!(metadata_value(plan.metadata), case["expected"]);
        assert_eq!(
            plan.use_bulk_delivery,
            matches!(
                action,
                "announcement_published" | "terms_of_service_changed"
            )
        );
    }
    let announcement = &user["special"]["announcement_published"];
    assert_eq!(
        user_mailer::announcement_text(
            &translations,
            user["input"]["local_domain"].as_str().unwrap(),
            announcement["announcement_text"].as_str().unwrap(),
            &preferences_url,
        ),
        announcement["text"]
    );
    for (action, approved) in [("appeal_approved", true), ("appeal_rejected", false)] {
        let case = &user["special"][action];
        assert_eq!(
            user_mailer::appeal_text(
                approved,
                &translations,
                case["appeal_date"].as_str().unwrap(),
                case["strike_date"].as_str().unwrap(),
                case["links"][0].as_str().unwrap(),
                &preferences_url,
            ),
            case["text"]
        );
    }
    let backup = &user["special"]["backup_ready"];
    assert_eq!(
        user_mailer::backup_text(
            &translations,
            backup["links"][0].as_str().unwrap(),
            &preferences_url,
        ),
        backup["text"]
    );
    let terms = &user["special"]["terms_of_service_changed"];
    assert_eq!(
        user_mailer::terms_of_service_text(
            &translations,
            user["input"]["local_domain"].as_str().unwrap(),
            terms["effective_date"].as_str().unwrap(),
            terms["links"][0].as_str().unwrap(),
            terms["changelog"].as_str().unwrap(),
            &preferences_url,
        ),
        terms["text"]
    );
    let warning = &user["special"]["warning"];
    let warning_input = &warning["input"];
    let warning_plan = user_mailer::metadata(
        &user_mailer::Input {
            action: "warning",
            email: user["input"]["email"].as_str().unwrap(),
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: user["input"]["local_domain"].as_str().unwrap(),
            date: None,
            warning_action: warning_input["action"].as_str(),
            account_address: warning_input["account_address"].as_str(),
            reply_to: None,
        },
        &translations,
    )
    .unwrap();
    assert_eq!(metadata_value(warning_plan.metadata), warning["expected"]);
    let warning_statuses = [notification_mailer::TextStatus {
        spoiler_text: warning_input["status"]["spoiler_text"].as_str().unwrap(),
        text: warning_input["status"]["text"].as_str().unwrap(),
        quoted_text: warning_input["status"]["quoted_text"].as_str(),
        url: warning_input["status"]["url"].as_str().unwrap(),
    }];
    let warning_rules = warning_input["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        user_mailer::warning_text(
            &user_mailer::WarningTextInput {
                action: warning_input["action"].as_str().unwrap(),
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                moderator_text: warning_input["moderator_text"].as_str().unwrap(),
                report_category: warning_input["report_category"].as_str(),
                rules: &warning_rules,
                statuses: &warning_statuses,
                appeal_url: warning_input["appeal_url"].as_str().unwrap(),
                preferences_url: &preferences_url,
            },
            &translations,
        ),
        warning["text"]
    );
    // `include_rule_violations: false`: the worker drops the report category, which hides the
    // rules with it.
    let rule_free = &user["special"]["warning_without_rule_violations"];
    let rule_free_input = &rule_free["input"];
    let rule_free_rules = rule_free_input["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        user_mailer::warning_text(
            &user_mailer::WarningTextInput {
                action: rule_free_input["action"].as_str().unwrap(),
                local_domain: user["input"]["local_domain"].as_str().unwrap(),
                moderator_text: rule_free_input["moderator_text"].as_str().unwrap(),
                report_category: None,
                rules: &rule_free_rules,
                statuses: &[],
                appeal_url: rule_free_input["appeal_url"].as_str().unwrap(),
                preferences_url: &preferences_url,
            },
            &translations,
        ),
        rule_free["text"]
    );
    let welcome = &user["special"]["welcome"];
    let welcome_plan = user_mailer::metadata(
        &user_mailer::Input {
            action: "welcome",
            email: user["input"]["email"].as_str().unwrap(),
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: user["input"]["local_domain"].as_str().unwrap(),
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        &translations,
    )
    .unwrap();
    assert_eq!(metadata_value(welcome_plan.metadata), welcome["expected"]);
    let suggestions = welcome["input"]["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| user_mailer::WelcomeSuggestion {
            name: row["name"].as_str().unwrap(),
            acct: row["acct"].as_str().unwrap(),
            url: row["url"].as_str().unwrap(),
        })
        .collect::<Vec<_>>();
    let tags = welcome["input"]["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| user_mailer::WelcomeTag {
            display_name: row["display_name"].as_str().unwrap(),
            recent_usage: row["recent_usage"].as_str().unwrap(),
            url: row["url"].as_str().unwrap(),
        })
        .collect::<Vec<_>>();
    let welcome_routes =
        mastodon::config::Routes::new(user["input"]["local_domain"].as_str().unwrap(), true);
    assert_eq!(
        user_mailer::welcome_text(
            &translations,
            welcome["input"]["username"].as_str().unwrap(),
            &suggestions,
            &tags,
            &welcome_routes,
            &preferences_url,
        ),
        welcome["text"]
    );

    for action in notification_mailer::ACTIONS {
        let case = &fixture["notifications"][action];
        let input = &case["input"];
        let conversation = input["conversation_id"].as_i64().map(|id| {
            let created_at =
                DateTime::parse_from_rfc3339(input["conversation_created_at"].as_str().unwrap())
                    .unwrap()
                    .naive_utc();
            (id, created_at)
        });
        let metadata = notification_mailer::metadata(&notification_mailer::Input {
            action,
            locale: input["locale"].as_str().unwrap(),
            recipient_email: input["recipient_email"].as_str().unwrap(),
            recipient_username: input["recipient_username"].as_str().unwrap(),
            sender_acct: input["sender_acct"].as_str().unwrap(),
            local_domain: input["local_domain"].as_str().unwrap(),
            unsubscribe_url: input["unsubscribe_url"].as_str().unwrap(),
            functional_user: input["functional_user"].as_bool().unwrap(),
            target_status_present: input["target_status_present"].as_bool().unwrap(),
            conversation,
        })
        .unwrap();
        assert_eq!(metadata_value(metadata), case["expected"]);
        let status = input["status_text"]
            .as_str()
            .map(|text| notification_mailer::TextStatus {
                spoiler_text: input["status_spoiler_text"].as_str().unwrap(),
                text,
                quoted_text: input["status_quoted_text"].as_str(),
                url: input["status_url"].as_str().unwrap(),
            });
        let routes = mastodon::config::Routes::new(input["local_domain"].as_str().unwrap(), true);
        assert_eq!(
            notification_mailer::text(
                &translations,
                &notification_mailer::TextInput {
                    action,
                    recipient_name: input["recipient_name"].as_str().unwrap(),
                    sender_pretty_acct: input["sender_pretty_acct"].as_str().unwrap(),
                    status: status.as_ref(),
                    action_url: input["action_url"].as_str(),
                    preferences_url: &routes.settings_preferences_url(),
                    unsubscribe_url: input["unsubscribe_url"].as_str().unwrap(),
                },
            )
            .unwrap(),
            case["expected_text"]
        );
    }
}

#[tokio::test]
async fn delivery_builds_rails_compatible_plain_and_multipart_messages() {
    fn metadata(value: &Value) -> application_mailer::Metadata {
        application_mailer::Metadata {
            to: value["to"].as_str().unwrap().to_owned(),
            subject: value["subject"].as_str().unwrap().to_owned(),
            headers: serde_json::from_value::<BTreeMap<String, String>>(value["headers"].clone())
                .unwrap(),
        }
    }

    let fixture = fixture();
    let domain = fixture["admin"]["local_domain"].as_str().unwrap();
    let config =
        mastodon::app::mailers::delivery::DeliveryConfig::from_env(&BTreeMap::new(), domain);
    let plain = mastodon::app::mailers::delivery::build_message(
        &config,
        &metadata(&fixture["admin"]["critical"]),
        fixture["admin"]["critical_text"]
            .as_str()
            .unwrap()
            .to_owned(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(parsed_mime_shape(&plain), fixture["mime"]["admin_text"]);

    let mut env = BTreeMap::new();
    env.insert(
        "SMTP_RETURN_PATH".to_owned(),
        "bounces@example.com".to_owned(),
    );
    let config = mastodon::app::mailers::delivery::DeliveryConfig::from_env(&env, domain);
    let subscription = &fixture["email_subscription"];
    let input = &subscription["input"];
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let html_context = subscription_html_context(
        input,
        input["confirmation_unsubscribe_url"].as_str().unwrap(),
    );
    let html = email_subscription_mailer::confirmation_html(
        &translations,
        &html_context,
        input["confirmation_html_url"].as_str().unwrap(),
    );
    let multipart = mastodon::app::mailers::delivery::build_message(
        &config,
        &metadata(&subscription["confirmation"]),
        subscription["confirmation_text"]
            .as_str()
            .unwrap()
            .to_owned(),
        Some(html),
    )
    .await
    .unwrap();
    assert_eq!(
        multipart.envelope().from().unwrap().to_string(),
        "bounces@example.com"
    );
    assert_eq!(
        parsed_mime_shape(&multipart),
        fixture["mime"]["subscription_multipart"]
    );

    let sparse_unicode = mastodon::app::mailers::delivery::build_message(
        &config,
        &metadata(&fixture["admin"]["critical"]),
        "What's new: caf\u{e9}\n".to_owned(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        parsed_mime_shape(&sparse_unicode)["transfer_encoding"],
        "quoted-printable"
    );

    let dense_unicode = mastodon::app::mailers::delivery::build_message(
        &config,
        &metadata(&fixture["admin"]["critical"]),
        "\u{4f60}\u{597d}\u{4e16}\u{754c}\n".to_owned(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        parsed_mime_shape(&dense_unicode)["transfer_encoding"],
        "base64"
    );
}

#[test]
fn email_subscription_html_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let subscription = &fixture["email_subscription"];
    let input = &subscription["input"];
    let confirmation_context = subscription_html_context(
        input,
        input["confirmation_unsubscribe_url"].as_str().unwrap(),
    );
    let confirmation = email_subscription_mailer::confirmation_html(
        &translations,
        &confirmation_context,
        input["confirmation_html_url"].as_str().unwrap(),
    );
    assert_eq!(
        normalized_html(&confirmation),
        normalized_html(subscription["confirmation_html"].as_str().unwrap())
    );

    let quote = &input["first_status_quote"];
    let quote_media = html_media(&quote["media"]);
    let quote = notification_mailer::NestedHtmlStatus {
        account_name: quote["account_name"].as_str().unwrap(),
        account_acct: quote["account_acct"].as_str().unwrap(),
        account_avatar_url: quote["account_avatar_url"].as_str().unwrap(),
        spoiler_text: quote["spoiler_text"].as_str().unwrap(),
        content_html: quote["content_html"].as_str().unwrap(),
        media: &quote_media,
        created_at: quote["created_at"].as_str().unwrap(),
        url: quote["url"].as_str().unwrap(),
    };
    let status_media = html_media(&input["first_status_media"]);
    let status = notification_mailer::HtmlStatus {
        account_name: input["first_status_account_name"].as_str().unwrap(),
        account_acct: input["first_status_account_acct"].as_str().unwrap(),
        account_avatar_url: input["first_status_account_avatar_url"].as_str().unwrap(),
        spoiler_text: input["first_status_spoiler_text"].as_str().unwrap(),
        content_html: input["first_status_content_html"].as_str().unwrap(),
        media: &status_media,
        created_at: input["first_status_created_at"].as_str().unwrap(),
        url: input["first_status_url"].as_str().unwrap(),
        quote: Some(quote),
    };
    let notification_context = subscription_html_context(
        input,
        input["notification_unsubscribe_url"].as_str().unwrap(),
    );
    let notification = email_subscription_mailer::notification_html(
        &translations,
        &notification_context,
        &[status],
    );
    assert_eq!(
        normalized_html(&notification),
        normalized_html(subscription["notification_html"].as_str().unwrap())
    );
}

#[test]
fn notification_html_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    for action in notification_mailer::ACTIONS {
        let case = &fixture["notifications"][action];
        let input = &case["input"];
        let context = notification_mailer::HtmlContext {
            locale: input["locale"].as_str().unwrap(),
            root_url: input["root_url"].as_str().unwrap(),
            logo_url: input["logo_url"].as_str().unwrap(),
            footer_logo_url: input["footer_logo_url"].as_str().unwrap(),
            site_hostname: input["local_domain"].as_str().unwrap(),
            heading_image_url: input["heading_image_url"].as_str().unwrap(),
            preferences_url: input["preferences_url"].as_str().unwrap(),
            unsubscribe_url: input["unsubscribe_url"].as_str().unwrap(),
            sender_pretty_acct: input["sender_pretty_acct"].as_str().unwrap(),
        };
        let account = html_account(&input["account"]);
        let media = html_media(&input["status_html"]["media"]);
        let quote_media = html_media(&input["status_html"]["quote"]["media"]);
        let status = input["status_html"]
            .as_object()
            .map(|_| html_status(&input["status_html"], &media, &quote_media));
        let action_url = if status.is_some() {
            input["status_url"].as_str().unwrap()
        } else {
            input["action_url"].as_str().unwrap()
        };
        let html = notification_mailer::html(
            action,
            &translations,
            &context,
            status.as_ref(),
            status.is_none().then_some(&account),
            action_url,
        )
        .unwrap();
        assert_eq!(
            normalized_html(&html),
            normalized_html(case["expected_html"].as_str().unwrap()),
            "{action}"
        );
    }
}

#[test]
fn user_security_html_matches_rails() {
    fn heading_key(action: &str) -> &str {
        match action {
            "confirmation_instructions" => "email",
            "reset_password_instructions" | "password_change" => "password",
            "two_factor_enabled" => "2fa-enabled",
            "two_factor_disabled" => "2fa-disabled",
            "two_factor_recovery_codes_changed" => "2fa-recovery",
            "webauthn_enabled" => "key-enabled",
            "webauthn_disabled" => "key-disabled",
            "webauthn_credential_added" => "key-added",
            "webauthn_credential_deleted" => "key-deleted",
            "suspicious_sign_in" | "failed_2fa" => "login",
            "reconfirmation_instructions" | "email_changed" => "email",
            _ => unreachable!(),
        }
    }

    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let user = &fixture["user"];
    let common = &user["input"];
    let actions = [
        "confirmation_instructions",
        "reset_password_instructions",
        "password_change",
        "two_factor_enabled",
        "two_factor_disabled",
        "two_factor_recovery_codes_changed",
        "webauthn_enabled",
        "webauthn_disabled",
        "webauthn_credential_added",
        "webauthn_credential_deleted",
        "suspicious_sign_in",
        "failed_2fa",
    ];
    for action in actions {
        let links = user["links"][action]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        let input = user_mailer::HtmlInput {
            action,
            locale: "en",
            root_url: common["root_url"].as_str().unwrap(),
            logo_url: common["logo_url"].as_str().unwrap(),
            footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
            site_hostname: common["local_domain"].as_str().unwrap(),
            heading_image_url: common["heading_images"][heading_key(action)]
                .as_str()
                .unwrap(),
            preferences_url: common["preferences_url"].as_str().unwrap(),
            account_settings_url: common["account_settings_url"].as_str().unwrap(),
            approved: common["approved"].as_bool().unwrap(),
            remote_ip: common["suspicious_remote_ip"].as_str(),
            user_agent: common["suspicious_user_agent"].as_str(),
            timestamp: common["suspicious_timestamp"].as_str(),
            sign_in_token: None,
            new_email: None,
            webauthn_credential_nickname: common["webauthn_credential_nickname"].as_str(),
            links: &links,
        };
        let html = user_mailer::html(&input, &translations).unwrap();
        assert_eq!(
            normalized_html(&html),
            normalized_html(user["htmls"][action].as_str().unwrap()),
            "{action}"
        );
    }

    for (action, special_key) in [
        ("reconfirmation_instructions", "reconfirmation"),
        ("email_changed", "email_changed"),
    ] {
        let special = &user["special"][special_key];
        let links = special["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        let input = user_mailer::HtmlInput {
            action,
            locale: "en",
            root_url: common["root_url"].as_str().unwrap(),
            logo_url: common["logo_url"].as_str().unwrap(),
            footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
            site_hostname: common["local_domain"].as_str().unwrap(),
            heading_image_url: common["heading_images"][heading_key(action)]
                .as_str()
                .unwrap(),
            preferences_url: common["preferences_url"].as_str().unwrap(),
            account_settings_url: common["account_settings_url"].as_str().unwrap(),
            approved: common["approved"].as_bool().unwrap(),
            remote_ip: None,
            user_agent: None,
            timestamp: None,
            sign_in_token: None,
            new_email: special["input"]["unconfirmed_email"].as_str(),
            webauthn_credential_nickname: None,
            links: &links,
        };
        let html = user_mailer::html(&input, &translations).unwrap();
        assert_eq!(
            normalized_html(&html),
            normalized_html(special["html"].as_str().unwrap()),
            "{action}"
        );
    }
}

#[test]
fn the_sign_in_token_mail_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let user = &fixture["user"];
    let common = &user["input"];
    let mail = &user["special"]["sign_in_token"];
    let local_domain = common["local_domain"].as_str().unwrap();
    let account_settings_url = common["account_settings_url"].as_str().unwrap();

    for (reply_to, expected) in [
        (mail["contact"].as_str().unwrap(), &mail["expected"]),
        ("", &mail["blank_contact_expected"]),
    ] {
        let plan = user_mailer::metadata(
            &user_mailer::Input {
                action: "sign_in_token",
                email: expected["to"].as_str().unwrap(),
                unconfirmed_email: None,
                pending_reconfirmation: false,
                local_domain,
                date: None,
                warning_action: None,
                account_address: None,
                reply_to: Some(reply_to),
            },
            &translations,
        )
        .unwrap();
        assert_eq!(metadata_value(plan.metadata), *expected, "{reply_to:?}");
    }

    let routes = mastodon::config::Routes::new(local_domain, true);
    assert_eq!(
        user_mailer::text(
            &user_mailer::TextInput {
                action: "sign_in_token",
                local_domain,
                approved: common["approved"].as_bool().unwrap(),
                remote_ip: common["suspicious_remote_ip"].as_str(),
                user_agent: common["suspicious_user_agent"].as_str(),
                timestamp: mail["text_timestamp"].as_str(),
                sign_in_token: mail["token"].as_str(),
                new_email: None,
                links: &[account_settings_url],
                preferences_url: &routes.settings_preferences_url(),
            },
            &translations,
        )
        .unwrap(),
        mail["text"]
    );

    let html = user_mailer::html(
        &user_mailer::HtmlInput {
            action: "sign_in_token",
            locale: "en",
            root_url: common["root_url"].as_str().unwrap(),
            logo_url: common["logo_url"].as_str().unwrap(),
            footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
            site_hostname: local_domain,
            heading_image_url: common["heading_images"]["login"].as_str().unwrap(),
            preferences_url: common["preferences_url"].as_str().unwrap(),
            account_settings_url,
            approved: common["approved"].as_bool().unwrap(),
            remote_ip: common["suspicious_remote_ip"].as_str(),
            user_agent: common["suspicious_user_agent"].as_str(),
            timestamp: common["suspicious_timestamp"].as_str(),
            sign_in_token: mail["token"].as_str(),
            new_email: None,
            webauthn_credential_nickname: None,
            links: &[account_settings_url],
        },
        &translations,
    )
    .unwrap();
    assert_eq!(
        normalized_html(&html),
        normalized_html(mail["html"].as_str().unwrap())
    );
}

#[test]
fn user_notice_html_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let user = &fixture["user"];
    let common = &user["input"];
    for (action, heading_key) in [
        ("announcement_published", "user"),
        ("appeal_approved", "appeal-approved"),
        ("appeal_rejected", "appeal-rejected"),
        ("backup_ready", "archive"),
        ("terms_of_service_changed", "user"),
    ] {
        let special = &user["special"][action];
        let input = user_mailer::NoticeHtmlInput {
            action,
            locale: "en",
            root_url: common["root_url"].as_str().unwrap(),
            logo_url: common["logo_url"].as_str().unwrap(),
            footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
            site_hostname: common["local_domain"].as_str().unwrap(),
            heading_image_url: common["heading_images"][heading_key].as_str().unwrap(),
            preferences_url: common["preferences_url"].as_str().unwrap(),
            action_url: special["links"]
                .as_array()
                .and_then(|links| links.first())
                .and_then(Value::as_str),
            content_html: match action {
                "announcement_published" => special["announcement_html"].as_str(),
                "terms_of_service_changed" => special["changelog_html"].as_str(),
                _ => None,
            },
            appeal_date: special["appeal_date"].as_str(),
            strike_date: special["strike_date"].as_str(),
            effective_date: special["effective_date"].as_str(),
        };
        let html = user_mailer::notice_html(&input, &translations).unwrap();
        assert_eq!(
            normalized_html(&html),
            normalized_html(special["html"].as_str().unwrap()),
            "{action}"
        );
    }
}

#[test]
fn user_warning_html_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let user = &fixture["user"];
    let common = &user["input"];
    let warning = &user["special"]["warning"];
    let warning_input = &warning["input"];
    let media = html_media(&warning_input["status_html"]["media"]);
    let quote_media = html_media(&warning_input["status_html"]["quote"]["media"]);
    let status = html_status(&warning_input["status_html"], &media, &quote_media);
    let rules = warning_input["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    let input = user_mailer::WarningHtmlInput {
        locale: "en",
        root_url: common["root_url"].as_str().unwrap(),
        logo_url: common["logo_url"].as_str().unwrap(),
        footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
        site_hostname: common["local_domain"].as_str().unwrap(),
        heading_image_url: common["heading_images"]["warning"].as_str().unwrap(),
        preferences_url: common["preferences_url"].as_str().unwrap(),
        action: warning_input["action"].as_str().unwrap(),
        moderator_html: warning_input["moderator_html"].as_str().unwrap(),
        report_category: warning_input["report_category"].as_str(),
        rules: &rules,
        statuses: &[status],
        appeal_url: warning_input["appeal_url"].as_str().unwrap(),
    };
    let html = user_mailer::warning_html(&input, &translations);
    assert_eq!(
        normalized_html(&html),
        normalized_html(warning["html"].as_str().unwrap())
    );

    let rule_free = &user["special"]["warning_without_rule_violations"];
    let rule_free_input = &rule_free["input"];
    let rule_free_rules = rule_free_input["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect::<Vec<_>>();
    let html = user_mailer::warning_html(
        &user_mailer::WarningHtmlInput {
            action: rule_free_input["action"].as_str().unwrap(),
            moderator_html: rule_free_input["moderator_html"].as_str().unwrap(),
            report_category: None,
            rules: &rule_free_rules,
            statuses: &[],
            appeal_url: rule_free_input["appeal_url"].as_str().unwrap(),
            ..input
        },
        &translations,
    );
    assert_eq!(
        normalized_html(&html),
        normalized_html(rule_free["html"].as_str().unwrap())
    );
}

#[test]
fn user_welcome_html_matches_rails() {
    let fixture = fixture();
    let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let translations = application_mailer::Translations::load(root, "en").unwrap();
    let user = &fixture["user"];
    let common = &user["input"];
    let welcome = &user["special"]["welcome"];
    let value = &welcome["input"];
    let assets = &value["assets"];
    let suggestions = value["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|suggestion| user_mailer::WelcomeHtmlSuggestion {
            name: suggestion["name"].as_str().unwrap(),
            acct: suggestion["acct"].as_str().unwrap(),
            avatar_url: suggestion["avatar_url"].as_str().unwrap(),
            url: suggestion["url"].as_str().unwrap(),
        })
        .collect::<Vec<_>>();
    let tag_avatar_urls = value["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| {
            tag["recent_user_avatar_urls"]
                .as_array()
                .unwrap()
                .iter()
                .map(|url| url.as_str().unwrap())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let tags = value["tags"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&tag_avatar_urls)
        .map(|(tag, avatar_urls)| user_mailer::WelcomeHtmlTag {
            display_name: tag["display_name"].as_str().unwrap(),
            recent_usage: tag["recent_usage"].as_str().unwrap(),
            recent_user_avatar_urls: avatar_urls,
        })
        .collect::<Vec<_>>();
    let input = user_mailer::WelcomeHtmlInput {
        locale: "en",
        root_url: common["root_url"].as_str().unwrap(),
        logo_url: common["logo_url"].as_str().unwrap(),
        footer_logo_url: common["footer_logo_url"].as_str().unwrap(),
        site_hostname: common["local_domain"].as_str().unwrap(),
        preferences_url: common["preferences_url"].as_str().unwrap(),
        username: value["username"].as_str().unwrap(),
        instance_description: value["instance_description"].as_str().unwrap(),
        instance_thumbnail_url: value["instance_thumbnail_url"].as_str().unwrap(),
        sign_in_url: value["sign_in_url"].as_str().unwrap(),
        has_account_fields: value["has_account_fields"].as_bool().unwrap(),
        has_active_relationships: value["has_active_relationships"].as_bool().unwrap(),
        has_statuses: value["has_statuses"].as_bool().unwrap(),
        profile_url: value["profile_url"].as_str().unwrap(),
        follows_url: value["follows_url"].as_str().unwrap(),
        post_url: value["post_url"].as_str().unwrap(),
        suggestions_url: value["suggestions_url"].as_str().unwrap(),
        tags_url: value["tags_url"].as_str().unwrap(),
        app_store_url_ios: value["app_store_url_ios"].as_str().unwrap(),
        app_store_url_android: value["app_store_url_android"].as_str().unwrap(),
        assets: user_mailer::WelcomeHtmlAssets {
            checkbox_on: assets["checkbox_on"].as_str().unwrap(),
            checkbox_off: assets["checkbox_off"].as_str().unwrap(),
            edit_profile_step_on: assets["steps"]["edit_profile"]["on"].as_str().unwrap(),
            edit_profile_step_off: assets["steps"]["edit_profile"]["off"].as_str().unwrap(),
            follow_step_on: assets["steps"]["follow"]["on"].as_str().unwrap(),
            follow_step_off: assets["steps"]["follow"]["off"].as_str().unwrap(),
            post_step_on: assets["steps"]["post"]["on"].as_str().unwrap(),
            post_step_off: assets["steps"]["post"]["off"].as_str().unwrap(),
            apps_step_off: assets["steps"]["apps"]["off"].as_str().unwrap(),
            app_store: assets["app_store"].as_str().unwrap(),
            google_play: assets["google_play"].as_str().unwrap(),
            feature_control: assets["features"]["control"].as_str().unwrap(),
            feature_audience: assets["features"]["audience"].as_str().unwrap(),
            feature_moderation: assets["features"]["moderation"].as_str().unwrap(),
            feature_creativity: assets["features"]["creativity"].as_str().unwrap(),
        },
        suggestions: &suggestions,
        tags: &tags,
    };
    let html = user_mailer::welcome_html(&input, &translations);
    let actual = normalized_html(&html);
    let expected = normalized_html(welcome["html"].as_str().unwrap());
    if let Some(difference) = first_difference(&actual, &expected, "$.") {
        panic!("{difference}");
    }
}
