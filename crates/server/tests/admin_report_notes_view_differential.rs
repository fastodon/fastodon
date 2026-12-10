use std::collections::HashMap;

use mastodon::app::views::admin::report_notes::report_note;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_report_notes.json")).expect("fixture parses")
}

fn delete_link(path: &str) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        crate::support::views::assets(),
        "delete",
        "Delete",
        path,
        &[("method", "delete")],
    )
}

fn note(kind: report_note::Kind, id: i64, content: &str, delete: &str) -> String {
    report_note::render(&report_note::ReportNote {
        dom_id: &report_note::dom_id(kind, id),
        avatar_url: "/avatars/original/missing.png",
        account_username: "moderator",
        account_path: "/admin/accounts/5",
        created_at_iso8601: "2023-11-14T22:13:20Z",
        created_at_title: "2023-11-14 22:13:20 UTC",
        created_at_date: "Nov 14, 2023",
        content_html: &format!("<p>{content}</p>"),
        delete_link: delete,
    })
}

#[test]
fn the_admin_report_note_partial_matches_the_haml_oracle() {
    let cases = oracle();

    assert_eq!(
        note(
            report_note::Kind::ReportNote,
            1,
            "A note about the report",
            &delete_link("/admin/report_notes/1")
        ),
        cases["report_note"].body
    );
    assert_eq!(
        note(
            report_note::Kind::AccountModerationNote,
            2,
            "A note about the account",
            &delete_link("/admin/account_moderation_notes/2")
        ),
        cases["account_note"].body
    );
    assert_eq!(
        note(
            report_note::Kind::InstanceModerationNote,
            3,
            "A note about the instance",
            &delete_link("/admin/instances/remote.example/moderation_notes/3")
        ),
        cases["instance_note"].body
    );
    assert_eq!(
        note(
            report_note::Kind::ReportNote,
            1,
            "A note about the report",
            ""
        ),
        cases["read_only"].body
    );
}
