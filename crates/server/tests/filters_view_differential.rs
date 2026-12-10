use std::collections::HashMap;

use mastodon::app::views::filters::filter::{self, Filter};
use mastodon::app::views::filters::index::{self, Index};
use mastodon::models::status::Visibility;

use crate::support::views::assets_class_first;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    #[serde(default)]
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/filters.json")).expect("fixture parses")
}

fn edit_link(id: i64) -> String {
    format!(
        "<a class=\"table-action-link\" href=\"/filters/{id}/edit\">\
         <svg class=\"icon material-edit\" role=\"img\"></svg> Edit filter</a>"
    )
}

fn delete_link(id: i64) -> String {
    format!(
        "<a data-confirm=\"Are you sure?\" class=\"table-action-link\" rel=\"nofollow\" \
         data-method=\"delete\" href=\"/filters/{id}\">\
         <svg class=\"icon material-close\" role=\"img\"></svg> Delete</a>"
    )
}

fn base<'a>() -> Filter<'a> {
    Filter {
        locale: "en",
        title: "Spoilers",
        edit_path: "/filters/1/edit",
        delete_path: "/filters/1",
        expired: false,
        expires: false,
        expires_at_title: "",
        expires_distance: "",
        keyword_count: 1,
        keywords: "spoiler",
        status_count: 0,
        contexts: "Home and lists, Public timelines",
        assets: assets_class_first(),
        edit_link: "",
        delete_link: "",
    }
}

#[test]
fn the_filters_index_matches_the_haml_oracle() {
    let cases = oracle();

    let empty = &cases["index_empty"];
    assert_eq!(
        index::render(&Index {
            locale: "en",
            filters: &[],
        }),
        empty.body
    );
    assert_eq!(index::page_title("en"), empty.page_title);
    assert_eq!(
        index::heading_actions("en", "/filters/new"),
        empty.heading_actions
    );

    let first_edit = edit_link(1);
    let first_delete = delete_link(1);
    let first = filter::render(&Filter {
        edit_link: &first_edit,
        delete_link: &first_delete,
        ..base()
    });

    let second_edit = edit_link(2);
    let second_delete = delete_link(2);
    let second = filter::render(&Filter {
        title: "Politics",
        edit_path: "/filters/2/edit",
        delete_path: "/filters/2",
        keyword_count: 0,
        keywords: "",
        status_count: 2,
        edit_link: &second_edit,
        delete_link: &second_delete,
        ..base()
    });

    assert_eq!(
        index::render(&Index {
            locale: "en",
            filters: &[first, second],
        }),
        cases["index"].body
    );
}

const ADD_SYMBOL: &str = "<svg class=\"icon material-add\" role=\"img\"></svg> ";

fn add_keyword_link(template: &str) -> String {
    format!(
        "<a class=\"table-action-link add_fields\" data-association-insertion-node=\".keywords-table tbody\" \
         data-association-insertion-method=\"append\" data-association=\"keyword\" \
         data-associations=\"keywords\" data-association-insertion-template=\"{}\" href=\"#\">{ADD_SYMBOL}{}\n</a>",
        mastodon::vendor::action_view::escape_once_html(template),
        "Add keyword"
    )
}

#[test]
fn the_filter_form_matches_the_simple_form_oracle() {
    use mastodon::app::views::filters::edit::{self, Edit};
    use mastodon::app::views::filters::filter_fields::{self, FilterFields};
    use mastodon::app::views::filters::keyword_fields::{self, KeywordFields};
    use mastodon::app::views::filters::new::{self, New};

    let cases = oracle();

    let blank_row = keyword_fields::render(&KeywordFields {
        locale: "en",
        index: "0",
        id: None,
        keyword: Some(""),
        whole_word: true,
        keyword_errors: &[],
        assets: assets_class_first(),
    });
    let template_row = keyword_fields::render(&KeywordFields {
        locale: "en",
        index: "new_keywords",
        id: None,
        keyword: Some(""),
        whole_word: true,
        keyword_errors: &[],
        assets: assets_class_first(),
    });
    let link = add_keyword_link(&template_row);

    let fields = filter_fields::render(&FilterFields {
        locale: "en",
        title: Some(""),
        expires_in: None,
        context: &[],
        filter_action: "warn",
        has_statuses: false,
        statuses_path: "",
        keyword_rows: &blank_row,
        add_keyword_link: &link,
        title_errors: &[],
        context_errors: &[],
    });

    let page = &cases["new"];
    assert_eq!(
        new::render(&New {
            locale: "en",
            url: "/filters",
            authenticity_token: None,
            fields: &fields,
        }),
        page.body
    );
    assert_eq!(new::page_title("en"), page.page_title);

    let existing_row = keyword_fields::render(&KeywordFields {
        locale: "en",
        index: "0",
        id: Some(11),
        keyword: Some("spoiler"),
        whole_word: true,
        keyword_errors: &[],
        assets: assets_class_first(),
    });
    let context = ["home".to_owned(), "public".to_owned()];
    let edit_fields = filter_fields::render(&FilterFields {
        locale: "en",
        title: Some("Spoilers"),
        expires_in: None,
        context: &context,
        filter_action: "warn",
        has_statuses: false,
        statuses_path: "",
        keyword_rows: &existing_row,
        add_keyword_link: &link,
        title_errors: &[],
        context_errors: &[],
    });

    let page = &cases["edit"];
    assert_eq!(
        edit::render(&Edit {
            locale: "en",
            url: "/filters/1",
            authenticity_token: None,
            persisted_id: 1,
            fields: &edit_fields,
        }),
        page.body
    );
    assert_eq!(edit::page_title("en"), page.page_title);

    let with_statuses = filter_fields::render(&FilterFields {
        locale: "en",
        title: Some("Spoilers"),
        expires_in: None,
        context: &context,
        filter_action: "warn",
        has_statuses: true,
        statuses_path: "/filters/1/statuses",
        keyword_rows: &existing_row,
        add_keyword_link: &link,
        title_errors: &[],
        context_errors: &[],
    });
    assert_eq!(
        edit::render(&Edit {
            locale: "en",
            url: "/filters/1",
            authenticity_token: None,
            persisted_id: 1,
            fields: &with_statuses,
        }),
        cases["edit_with_statuses"].body
    );
}

#[test]
fn the_filter_statuses_page_matches_the_haml_oracle() {
    use mastodon::app::views::filters::statuses::index::{
        self as statuses_index, Index as StatusesIndex,
    };
    use mastodon::app::views::filters::statuses::status_filter::{self, Media, StatusFilter};

    let cases = oracle();
    let nothing =
        "<div class=\"nothing-here nothing-here--under-tabs\">There is nothing here!</div>";

    let empty = &cases["statuses_empty"];
    assert_eq!(
        statuses_index::render(&StatusesIndex {
            locale: "en",
            edit_path: "/filters/1/edit",
            batch_path: "/filters/1/statuses/batch",
            page: "2",
            extra_params: &[],
            rows: &[],
            nothing_here: nothing,
            paginator: "<!--paginator-->",
            assets: assets_class_first(),
        }),
        empty.body
    );
    assert_eq!(
        statuses_index::page_title("en", "Spoilers"),
        empty.page_title
    );

    let created_at = chrono::NaiveDate::from_ymd_opt(2026, 5, 6)
        .and_then(|date| date.and_hms_opt(7, 8, 9))
        .expect("timestamp");
    let base = StatusFilter {
        locale: "en",
        id: 1,
        spoiler_text: "",
        content: "<p>hello &lt;world&gt;</p>",
        media: &[],
        account_url: "https://local.example/@alice",
        account_acct: "alice",
        avatar_url: "https://local.example/avatar.png",
        status_url: "https://local.example/@alice/1",
        created_at,
        edited_at: None,
        visibility: Visibility::Public,
        sensitive: false,
        assets: assets_class_first(),
    };
    let media = [Media {
        description: "a picture",
        file_name: "pic.png",
    }];
    let rows = [
        status_filter::render(&base),
        status_filter::render(&StatusFilter {
            id: 2,
            spoiler_text: "cw text",
            media: &media,
            status_url: "https://local.example/@alice/2",
            edited_at: Some(created_at),
            visibility: Visibility::Private,
            sensitive: true,
            ..base
        }),
    ];

    assert_eq!(
        statuses_index::render(&StatusesIndex {
            locale: "en",
            edit_path: "/filters/1/edit",
            batch_path: "/filters/1/statuses/batch",
            page: "2",
            extra_params: &[],
            rows: &rows,
            nothing_here: nothing,
            paginator: "<!--paginator-->",
            assets: assets_class_first(),
        }),
        cases["statuses"].body
    );
}
