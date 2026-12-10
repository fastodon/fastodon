use crate::support::views::{assets, symbol};
use std::collections::HashMap;

use mastodon::app::views::admin::accounts::moderation_actions::preview as preview_view;
use mastodon::app::views::admin::reports::{
    actions as actions_view, comment as comment_view, header_card, header_details,
    index as index_view, show as show_view,
};

struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn cases() -> HashMap<String, serde_json::Value> {
    serde_json::from_str(include_str!("fixtures/admin_reports.json")).expect("fixture parses")
}

fn partial(key: &str) -> String {
    cases()
        .get(key)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("fixture case {key}"))
}

fn page(key: &str) -> Page {
    let all = cases();
    let value = all.get(key).unwrap_or_else(|| panic!("fixture case {key}"));
    let field = |name: &str| {
        value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Page {
        body: field("body"),
        page_title: field("page_title"),
        heading_actions: field("heading_actions"),
    }
}

const CREATED_ISO: &str = "2023-11-14T22:13:20Z";
const CREATED_LABEL: &str = "Nov 14, 2023, 22:13";
const CREATED_TITLE: &str = "2023-11-14 22:13:20 UTC";
const CREATED_DATE_LABEL: &str = "Nov 14, 2023, 00:00";

fn name_tag(username: &str, acct: &str, id: i64) -> String {
    format!(
        "<a class=\"name-tag\" title=\"{acct}\" href=\"/admin/accounts/{id}\">NAMETAG({username})</a>"
    )
}

fn account_tag(username: &str, acct: &str, id: i64) -> String {
    format!(
        "<a class=\"name-tag\" title=\"{acct}\" href=\"/admin/accounts/{id}\">ACCOUNT({username})</a>"
    )
}

fn carol_card(suspended: bool) -> header_card::HeaderCard<'static> {
    if suspended {
        header_card::HeaderCard {
            locale: "en",
            suspended: true,
            suspension_origin_local: false,
            header_url: "/headers/dave.png",
            avatar_url: "/avatars/dave.png",
            display_name_html: "DISPLAY(dave)",
            acct: "@dave@remote.example",
            locked: false,
            bio_html: None,
            statuses_count: 1,
            followers_count: 2,
            following_count: 3,
            friendly_statuses_count: "1",
            friendly_followers_count: "2",
            friendly_following_count: "3",
            account_path: "/admin/accounts/5",
            joined_iso8601: CREATED_ISO,
            joined_label: CREATED_LABEL,
            last_active: None,
            previous_strikes_count: 3,
            assets: assets(),
        }
    } else {
        header_card::HeaderCard {
            locale: "en",
            suspended: false,
            suspension_origin_local: false,
            header_url: "/headers/carol.png",
            avatar_url: "/avatars/carol.png",
            display_name_html: "DISPLAY(carol)",
            acct: "@carol",
            locked: true,
            bio_html: Some("<p>A bio</p>"),
            statuses_count: 9,
            followers_count: 8,
            following_count: 7,
            friendly_statuses_count: "9",
            friendly_followers_count: "8",
            friendly_following_count: "7",
            account_path: "/admin/accounts/4",
            joined_iso8601: CREATED_ISO,
            joined_label: CREATED_LABEL,
            last_active: Some(("2023-11-15", "Nov 15, 2023, 00:00", "Nov 15, 2023, 23:13")),
            previous_strikes_count: 1,
            assets: assets(),
        }
    }
}

#[test]
fn the_report_header_card_matches_the_haml_oracle() {
    assert_eq!(
        header_card::render(&carol_card(false)),
        partial("header_card")
    );
    assert_eq!(
        header_card::render(&carol_card(true)),
        partial("header_card_suspended")
    );
}

fn assign_link() -> String {
    format!(
        "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"post\" href=\"/admin/reports/42/assign_to_self\">{}Assign to me</a>",
        symbol("person")
    )
}

fn unassign_link() -> String {
    format!(
        "<a class=\"table-action-link\" rel=\"nofollow\" data-method=\"post\" href=\"/admin/reports/42/unassign\">{}Unassign</a>",
        symbol("delete")
    )
}

#[test]
fn the_report_header_details_match_the_haml_oracle() {
    let alice = name_tag("alice", "alice", 1);
    let assign = assign_link();
    assert_eq!(
        header_details::render(&header_details::HeaderDetails {
            locale: "en",
            created_at_iso8601: CREATED_ISO,
            reporter: header_details::Reporter::Local { link: &alice },
            application_name: None,
            action_taken: false,
            forwarded: None,
            assignment: header_details::Assignment::Assigned {
                link: None,
                action: Some(&assign),
            },
        }),
        partial("header_details")
    );

    let moderator = name_tag("mod", "mod", 6);
    assert_eq!(
        header_details::render(&header_details::HeaderDetails {
            locale: "en",
            created_at_iso8601: CREATED_ISO,
            reporter: header_details::Reporter::Remote {
                domain: "remote.example"
            },
            application_name: Some("Test App"),
            action_taken: true,
            forwarded: None,
            assignment: header_details::Assignment::ActionTakenBy { link: &moderator },
        }),
        partial("header_details_remote")
    );

    assert_eq!(
        header_details::render(&header_details::HeaderDetails {
            locale: "en",
            created_at_iso8601: CREATED_ISO,
            reporter: header_details::Reporter::InstanceActor {
                hostname: "local.example"
            },
            application_name: None,
            action_taken: false,
            forwarded: Some(true),
            assignment: header_details::Assignment::Assigned {
                link: None,
                action: Some(&assign),
            },
        }),
        partial("header_details_instance_actor")
    );

    let unassign = unassign_link();
    assert_eq!(
        header_details::render(&header_details::HeaderDetails {
            locale: "en",
            created_at_iso8601: CREATED_ISO,
            reporter: header_details::Reporter::Local { link: &alice },
            application_name: None,
            action_taken: false,
            forwarded: None,
            assignment: header_details::Assignment::Assigned {
                link: Some(&moderator),
                action: Some(&unassign),
            },
        }),
        partial("header_details_assigned_self")
    );
}

#[test]
fn the_report_comment_matches_the_haml_oracle() {
    assert_eq!(
        comment_view::render(&comment_view::Comment {
            locale: "en",
            author: comment_view::Author::Local {
                username: "alice",
                path: "/admin/accounts/1",
            },
            avatar_url: "/avatars/alice.png",
            created_at_iso8601: CREATED_ISO,
            created_at_title: CREATED_TITLE,
            created_at_label: CREATED_DATE_LABEL,
            content_html: "<p>They are spamming</p>",
        }),
        partial("comment_local")
    );

    assert_eq!(
        comment_view::render(&comment_view::Comment {
            locale: "en",
            author: comment_view::Author::Remote {
                domain: "remote.example",
                path: "/admin/instances/remote.example",
            },
            avatar_url: "https://cdn.example/avatars/original/missing.png",
            created_at_iso8601: CREATED_ISO,
            created_at_title: CREATED_TITLE,
            created_at_label: CREATED_DATE_LABEL,
            content_html: "<p>They are spamming</p>",
        }),
        partial("comment_remote")
    );

    assert_eq!(
        comment_view::render(&comment_view::Comment {
            locale: "en",
            author: comment_view::Author::InstanceActor {
                hostname: "local.example"
            },
            avatar_url: "https://cdn.example/avatars/original/missing.png",
            created_at_iso8601: CREATED_ISO,
            created_at_title: CREATED_TITLE,
            created_at_label: CREATED_DATE_LABEL,
            content_html: "<p>They are spamming</p>",
        }),
        partial("comment_instance_actor")
    );
}

const ALLOW_ALL: actions_view::Permissions = actions_view::Permissions {
    warn: true,
    enable: true,
    disable: true,
    unsensitive: true,
    sensitive: true,
    unsilence: true,
    silence: true,
    suspend: true,
};

/// A report (#42) against a local account whose user is not approved, with no posts.
fn actions(target_account_id: i64) -> actions_view::Actions<'static> {
    actions_view::Actions {
        locale: "en",
        authenticity_token: None,
        report_id: 42,
        target_account_id,
        show_mark_as_sensitive: false,
        has_posts: false,
        local: true,
        user_approved: false,
        user_disabled: false,
        user_confirmed: false,
        sensitized: false,
        silenced: false,
        suspended_locally: false,
        can: ALLOW_ALL,
    }
}

#[test]
fn the_report_actions_match_the_haml_oracle() {
    assert_eq!(actions_view::render(&actions(4)), partial("actions_empty"));

    assert_eq!(
        actions_view::render(&actions_view::Actions {
            show_mark_as_sensitive: true,
            has_posts: true,
            silenced: true,
            ..actions(7)
        }),
        partial("actions_silenced")
    );

    let approved = actions_view::Actions {
        user_approved: true,
        user_confirmed: true,
        ..actions(8)
    };
    // A discarded status with media and a kept one with a preview card.
    assert_eq!(
        actions_view::render(&actions_view::Actions {
            show_mark_as_sensitive: true,
            has_posts: true,
            ..approved
        }),
        partial("actions_local_approved")
    );
    // Only a discarded status with media.
    assert_eq!(
        actions_view::render(&actions_view::Actions {
            has_posts: true,
            user_disabled: true,
            user_confirmed: false,
            sensitized: true,
            ..approved
        }),
        partial("actions_local_disabled_unconfirmed")
    );
    assert_eq!(
        actions_view::render(&actions_view::Actions {
            user_disabled: true,
            silenced: true,
            sensitized: true,
            can: actions_view::Permissions {
                warn: false,
                enable: false,
                unsilence: false,
                unsensitive: false,
                suspend: false,
                ..ALLOW_ALL
            },
            ..approved
        }),
        partial("actions_local_denied")
    );

    let remote_suspended = actions_view::Actions {
        local: false,
        ..actions(5)
    };
    assert_eq!(
        actions_view::render(&actions_view::Actions {
            has_posts: true,
            suspended_locally: true,
            ..remote_suspended
        }),
        partial("actions_remote_suspended")
    );
    assert_eq!(
        actions_view::render(&remote_suspended),
        partial("actions_remote_suspended_elsewhere")
    );
}

#[test]
fn the_report_action_previews_match_the_haml_oracle() {
    let delete = preview_view::Preview {
        locale: "en",
        action_path: "/admin/accounts/42/moderation_action",
        report_path: "/admin/reports/42",
        authenticity_token: None,
        moderation_action: "delete",
        account: "carol",
        report_id: 42,
        target_local: true,
        spam: false,
        category: "violation",
        rule_texts: &[],
        status_rows: &[],
        instance: "local.example",
    };
    let expected = page("moderation_action_preview_delete");
    assert_eq!(preview_view::render(&delete), expected.body);
    assert_eq!(preview_view::page_title(&delete), expected.page_title);

    let suspend = preview_view::Preview {
        locale: "en",
        action_path: "/admin/accounts/42/moderation_action",
        report_path: "/admin/reports/42",
        authenticity_token: None,
        moderation_action: "suspend",
        account: "dave@remote.example",
        report_id: 42,
        target_local: false,
        spam: true,
        category: "spam",
        rule_texts: &[],
        status_rows: &[],
        instance: "local.example",
    };
    let expected = page("moderation_action_preview_suspend_remote");
    assert_eq!(preview_view::render(&suspend), expected.body);
    assert_eq!(preview_view::page_title(&suspend), expected.page_title);

    let status_rows = vec![
        "<div class=\"one-liner\">\n<div class=\"emojify\">A short preview</div>\n<abbr title=\"Screenshot\">\n<svg role=\"img\" class=\"icon material-link\"></svg> \nproof.png\n</abbr>\n</div>\n<div class=\"strike-card__statuses-list__item__meta\">\n<a target=\"_blank\" rel=\"noopener\" href=\"https://local.example/@carol/101\"><time class=\"formatted\" datetime=\"2023-11-14T22:13:20Z\" title=\"Nov 14, 2023, 22:13\">Nov 14, 2023, 22:13</time>\n</a>·\nWeb client\n</div>".to_owned(),
        "<div class=\"one-liner\">Post #999</div>\n<div class=\"strike-card__statuses-list__item__meta\">\nPost already removed from system\n</div>".to_owned(),
    ];
    let statuses = preview_view::Preview {
        locale: "en",
        action_path: "/admin/accounts/42/moderation_action",
        report_path: "/admin/reports/42",
        authenticity_token: None,
        moderation_action: "mark_as_sensitive",
        account: "carol",
        report_id: 42,
        target_local: true,
        spam: false,
        category: "violation",
        rule_texts: &["No harassment".to_owned()],
        status_rows: &status_rows,
        instance: "local.example",
    };
    let expected = page("moderation_action_preview_statuses");
    assert_eq!(preview_view::render(&statuses), expected.body);
    assert_eq!(preview_view::page_title(&statuses), expected.page_title);
}

#[test]
fn the_reports_index_matches_the_haml_oracle() {
    let status_links = vec![
        "<a href=\"?\">Unresolved</a>".to_owned(),
        "<a href=\"?resolved=1\">Resolved</a>".to_owned(),
    ];
    let origin_links = vec![
        "<a href=\"?\">All</a>".to_owned(),
        "<a href=\"?target_origin=local\">Local</a>".to_owned(),
        "<a href=\"?target_origin=remote\">Remote</a>".to_owned(),
    ];

    let alice = name_tag("alice", "alice", 1);
    let moderator = name_tag("mod", "mod", 6);

    let first = index_view::card(&index_view::Card {
        locale: "en",
        account_link: &account_tag("carol", "carol", 4),
        account_path: "/admin/accounts/4",
        notes_count: 2,
        limit: index_view::Limit::None,
        summaries: &[index_view::Summary {
            reporter: header_details::Reporter::Local { link: &alice },
            report_path: "/admin/reports/42",
            comment: Some("They are spamming"),
            status_count: 0,
            media_count: 0,
            collection_count: 0,
            forwarded_to: None,
            assigned_link: None,
        }],
        assets: assets(),
    });

    let second = index_view::card(&index_view::Card {
        locale: "en",
        account_link: &account_tag("dave", "dave@remote.example", 5),
        account_path: "/admin/accounts/5",
        notes_count: 2,
        limit: index_view::Limit::Suspended,
        summaries: &[index_view::Summary {
            reporter: header_details::Reporter::Remote {
                domain: "remote.example",
            },
            report_path: "/admin/reports/43",
            comment: None,
            status_count: 2,
            media_count: 3,
            collection_count: 1,
            forwarded_to: Some("remote.example"),
            assigned_link: Some(&moderator),
        }],
        assets: assets(),
    });

    let expected = page("index");
    assert_eq!(
        index_view::render(&index_view::Index {
            locale: "en",
            status_links: &status_links,
            origin_links: &origin_links,
            search_url: "https://local.example/admin/reports",
            carried: &[],
            by_target_domain: None,
            reset_path: "/admin/reports",
            cards: &format!("{first}{second}"),
            pagination: "<!-- pagination -->",
        }),
        expected.body
    );
    assert_eq!(index_view::page_title("en"), expected.page_title);
    assert_eq!(expected.heading_actions, "");

    let filtered = page("index_filtered");
    assert_eq!(
        index_view::render(&index_view::Index {
            locale: "en",
            status_links: &status_links,
            origin_links: &origin_links,
            search_url: "https://local.example/admin/reports",
            carried: &[
                ("resolved".to_owned(), "1".to_owned()),
                ("by_target_domain".to_owned(), "remote.example".to_owned()),
            ],
            by_target_domain: Some("remote.example"),
            reset_path: "/admin/reports",
            cards: "",
            pagination: "<!-- pagination -->",
        }),
        filtered.body
    );
}

const NOTHING_HERE: &str = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";

fn note_form(create_and_resolve: bool) -> String {
    mastodon::app::views::admin::reports::note_form::render(
        &mastodon::app::views::admin::reports::note_form::NoteForm {
            locale: "en",
            url: "/admin/report_notes",
            authenticity_token: None,
            report_id: 42,
            error_messages: "",
            content: None,
            autofocus: false,
            unresolved: create_and_resolve,
        },
    )
}

#[test]
fn the_reports_show_matches_the_haml_oracle() {
    let alice = name_tag("alice", "alice", 1);
    let assign = assign_link();
    let card = header_card::render(&carol_card(false));
    let details = header_details::render(&header_details::HeaderDetails {
        locale: "en",
        created_at_iso8601: CREATED_ISO,
        reporter: header_details::Reporter::Local { link: &alice },
        application_name: None,
        action_taken: false,
        forwarded: None,
        assignment: header_details::Assignment::Assigned {
            link: None,
            action: Some(&assign),
        },
    });
    let comment = comment_view::render(&comment_view::Comment {
        locale: "en",
        author: comment_view::Author::Local {
            username: "alice",
            path: "/admin/accounts/1",
        },
        avatar_url: "/avatars/alice.png",
        created_at_iso8601: CREATED_ISO,
        created_at_title: CREATED_TITLE,
        created_at_label: CREATED_DATE_LABEL,
        content_html: "<p>They are spamming</p>",
    });
    let actions = actions_view::render(&actions(4));

    let reason_selector = "<div data-admin-component=\"ReportReasonSelector\" data-props=\"{&quot;category&quot;:&quot;spam&quot;,&quot;disabled&quot;:false,&quot;id&quot;:42,&quot;rule_ids&quot;:null}\"></div>";

    let expected = page("show");
    let rendered = show_view::render(&show_view::Show {
        locale: "en",
        forwarded_explanation: false,
        header_card: &card,
        header_details: &details,
        reason_selector,
        comment: Some(&comment),
        assets: assets(),
        statuses_open: false,
        statuses_count: 0,
        statuses: show_view::Batch {
            batch_path: "/admin/accounts/4/statuses/batch?report_id=42",
            authenticity_token: None,
            add_path: "/admin/accounts/4/statuses?report_id=42",
            removable: false,
            remove_label: "",
            rows: "",
            empty: true,
            nothing_here: NOTHING_HERE,
        },
        collections_open: false,
        collections_count: 0,
        collections: show_view::Batch {
            batch_path: "/admin/accounts/4/collections/batch?report_id=42",
            authenticity_token: None,
            add_path: "/admin/accounts/4/collections?report_id=42",
            removable: false,
            remove_label: "",
            rows: "",
            empty: true,
            nothing_here: NOTHING_HERE,
        },
        actions: Some(&actions),
        actions_description_key: "admin.reports.actions_description_html",
        action_logs: None,
        report_notes: "",
        note_form: &note_form(true),
    });
    assert_eq!(rendered, expected.body);
    assert_eq!(show_view::page_title("en", 42), expected.page_title);
    assert_eq!(
        show_view::heading_actions("en", true, "/admin/reports/42/resolve"),
        expected.heading_actions
    );
}
