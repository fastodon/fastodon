use mastodon::app::views::relationships::show;
use std::collections::HashMap;

#[derive(serde::Deserialize)]
struct Fixture {
    body: String,
    page_title: String,
}

fn fixtures() -> HashMap<String, Fixture> {
    serde_json::from_str(include_str!("fixtures/relationships.json")).expect("fixture parses")
}

fn links() -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    (
        vec![
            "<a href=\"?\">Following</a>".to_owned(),
            "<a href=\"?relationship=followed_by\">Followers</a>".to_owned(),
            "<a href=\"?relationship=mutual\">Mutual</a>".to_owned(),
        ],
        vec![
            "<a href=\"?\">All</a>".to_owned(),
            "<a href=\"?status=primary\">Primary</a>".to_owned(),
            "<a href=\"?status=moved\">Moved</a>".to_owned(),
        ],
        vec![
            "<a href=\"?\">All</a>".to_owned(),
            "<a href=\"?activity=dormant\">Dormant</a>".to_owned(),
        ],
        vec![
            "<a href=\"?\">Most recent</a>".to_owned(),
            "<a href=\"?order=active\">Last active</a>".to_owned(),
        ],
    )
}

fn rows() -> Vec<String> {
    vec![
        show::row(&show::Row {
            locale: "en",
            account_id: 1,
            assets: crate::support::views::assets(),
            following: true,
            followed_by: true,
            account_link: "<a class=\"name-tag\" href=\"/@alice\">alice</a>",
            statuses_count: 42,
            statuses_display: "42",
            followers_count: 7,
            followers_display: "7",
            last_status_at: None,
        }),
        show::row(&show::Row {
            locale: "en",
            account_id: 2,
            assets: crate::support::views::assets(),
            following: false,
            followed_by: true,
            account_link:
                "<a class=\"name-tag\" href=\"/@bob@remote.example\">bob@remote.example</a>",
            statuses_count: 3,
            statuses_display: "3",
            followers_count: 1,
            followers_display: "1",
            last_status_at: None,
        }),
    ]
}

fn body(
    relationship: &str,
    page: i64,
    carried: &[(String, String)],
    accounts: &[String],
    actions: &str,
) -> String {
    let (relationship_links, status_links, activity_links, order_links) = links();
    let nothing = "<div class=\"nothing-here nothing-here--under-tabs\">NOTHING</div>";
    show::render(&show::Show {
        locale: "en",
        token: None,
        page,
        carried,
        relationship,
        relationship_links: &relationship_links,
        status_links: &status_links,
        activity_links: &activity_links,
        order_links: &order_links,
        actions,
        accounts,
        nothing_here: nothing,
        pagination: "<!-- pagination -->",
    })
}

#[test]
fn following_view_matches_haml() {
    let fixture = fixtures();
    let actions = "<button name=\"unfollow\" type=\"submit\" class=\"table-action-link\" data-confirm=\"Are you sure you want to remove selected follows?\"><svg role=\"img\" class=\"icon material-person_remove\"></svg> Unfollow selected users</button>";
    assert_eq!(show::page_title("en"), fixture["following"].page_title);
    assert_eq!(
        body("following", 1, &[], &rows(), actions),
        fixture["following"].body
    );
}

#[test]
fn mutual_empty_view_matches_haml() {
    let fixture = fixtures();
    let carried = vec![
        ("relationship".to_owned(), "mutual".to_owned()),
        ("status".to_owned(), "primary".to_owned()),
    ];
    let actions = "<button name=\"unfollow\" type=\"submit\" class=\"table-action-link\" data-confirm=\"Are you sure you want to remove selected follows?\"><svg role=\"img\" class=\"icon material-person_remove\"></svg> Unfollow selected users</button>\n<button name=\"remove_from_followers\" type=\"submit\" class=\"table-action-link\" data-confirm=\"Are you sure you want to remove selected followers?\"><svg role=\"img\" class=\"icon material-delete\"></svg> Remove selected followers</button>";
    assert_eq!(
        body("mutual", 1, &carried, &[], actions),
        fixture["mutual_empty"].body
    );
}
