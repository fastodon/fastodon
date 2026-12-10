use crate::support::views::assets;
use std::collections::HashMap;

use mastodon::app::views::admin::shared::{
    collection, collection_batch_row, preview_card, status, status_attachments, status_batch_row,
    status_content,
};
use mastodon::app::views::admin::status_edits::status_edit;
use mastodon::app::views::statuses::attachment_list;
use mastodon::models::status::Visibility;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/admin_shared.json")).expect("fixture parses")
}

const LOCALS_COMMENT: &str = "<!-- # locals: (preview_card:) -->\n";

fn expected(cases: &HashMap<String, String>, key: &str) -> String {
    cases
        .get(key)
        .unwrap_or_else(|| panic!("fixture case {key}"))
        .replace(LOCALS_COMMENT, "")
}

const CREATED_ISO: &str = "2023-11-14T22:13:20Z";
const CREATED_LABEL: &str = "Nov 14, 2023, 22:13";
const EDITED_ISO: &str = "2023-11-16T02:00:00Z";
const EDITED_LABEL: &str = "Nov 16, 2023, 02:00";

const STATUS_BATCH_OBJECT: &str = "admin_status_batch_action";
const COLLECTION_BATCH_OBJECT: &str = "admin_collection_batch_action";

struct Account {
    id: i64,
    username: &'static str,
    domain: Option<&'static str>,
    suspended: bool,
}

const ALICE: Account = Account {
    id: 1,
    username: "alice",
    domain: None,
    suspended: false,
};
const BOB: Account = Account {
    id: 2,
    username: "bob",
    domain: Some("remote.example"),
    suspended: false,
};
const CAROL: Account = Account {
    id: 3,
    username: "carol",
    domain: None,
    suspended: true,
};

impl Account {
    fn acct(&self) -> String {
        match self.domain {
            Some(domain) => format!("{}@{}", self.username, domain),
            None => self.username.to_owned(),
        }
    }

    fn admin_path(&self) -> String {
        format!("/admin/accounts/{}", self.id)
    }

    fn avatar_url(&self) -> String {
        format!("/avatars/{}.png", self.username)
    }

    fn inline_link(&self, path: &str) -> String {
        format!(
            "<a class=\"{}\" title=\"{}\" href=\"{path}\">@{}</a>",
            if self.suspended {
                "inline-name-tag suspended"
            } else {
                "inline-name-tag"
            },
            self.acct(),
            self.username
        )
    }
}

fn status_path(account_id: i64, id: i64) -> String {
    format!("/admin/accounts/{account_id}/statuses/{id}")
}

fn public_url(username: &str, id: i64) -> String {
    format!("https://example.test/@{username}/{id}")
}

fn content(body: &str, attachments: &str) -> String {
    status_content::render(&status_content::StatusContent {
        locale: "en",
        spoiler_present: false,
        spoiler_html: "",
        content_html: &format!("<p>{body}</p>"),
        attachments,
    })
}

fn spoiler_content(spoiler: &str, body: &str, attachments: &str) -> String {
    status_content::render(&status_content::StatusContent {
        locale: "en",
        spoiler_present: true,
        spoiler_html: spoiler,
        content_html: &format!("<p>{body}</p>"),
        attachments,
    })
}

struct MetaSpec {
    account: &'static Account,
    id: i64,
    visibility: &'static str,
    reblog: bool,
    proper_username: &'static str,
    proper_id: i64,
    proper_sensitive: bool,
    edited: bool,
    discarded: bool,
    application: Option<&'static str>,
    can_show: bool,
    current_page: bool,
}

impl Default for MetaSpec {
    fn default() -> Self {
        MetaSpec {
            account: &ALICE,
            id: 0,
            visibility: "public",
            reblog: false,
            proper_username: "alice",
            proper_id: 0,
            proper_sensitive: false,
            edited: false,
            discarded: false,
            application: None,
            can_show: true,
            current_page: false,
        }
    }
}

fn meta_of(spec: &MetaSpec) -> status::Meta<'static> {
    let path: &'static str = Box::leak(status_path(spec.account.id, spec.id).into_boxed_str());
    let history: &'static str = Box::leak(format!("{path}#history").into_boxed_str());
    let url: &'static str =
        Box::leak(public_url(spec.proper_username, spec.proper_id).into_boxed_str());

    status::Meta {
        can_show: spec.can_show,
        current_page: spec.current_page,
        status_path: path,
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        edited: spec.edited.then_some(status::Edited {
            iso8601: EDITED_ISO,
            label: EDITED_LABEL,
            history_path: history,
            current_page: false,
        }),
        discarded: spec.discarded,
        application_name: spec.application,
        visibility: if spec.reblog {
            None
        } else {
            Visibility::from_name(spec.visibility)
        },
        sensitive: spec.proper_sensitive,
        public_url: (spec.visibility != "direct").then_some(url),
    }
}

fn plain_status(id: i64, account: &'static Account, body: &str, attachments: &str) -> String {
    status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content(body, attachments),
        meta: Some(meta_of(&MetaSpec {
            account,
            id,
            proper_username: account.username,
            proper_id: id,
            ..Default::default()
        })),
    })
}

fn quote_info(id: i64, account: &'static Account, can_show: bool) -> status::Info<'static> {
    let path: &'static str = Box::leak(status_path(account.id, id).into_boxed_str());
    let account_path: &'static str = Box::leak(account.admin_path().into_boxed_str());
    let avatar: &'static str = Box::leak(account.avatar_url().into_boxed_str());
    let display: &'static str =
        Box::leak(format!("DISPLAY({})", account.username).into_boxed_str());
    let acct: &'static str = Box::leak(format!("@{}", account.acct()).into_boxed_str());

    status::Info {
        can_show,
        current_page: false,
        status_path: path,
        visibility: Visibility::Public,
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        account_path,
        avatar_url: avatar,
        display_name_html: display,
        acct,
    }
}

#[test]
fn status_matches_the_rails_partial() {
    let cases = oracle();

    assert_eq!(
        plain_status(100, &ALICE, "Hello world", ""),
        expected(&cases, "status_plain")
    );

    let boost = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: Some(status::Prepend::Boost {
            acct_link: &BOB.inline_link(&status_path(BOB.id, 102)),
        }),
        info: None,
        content: &content("Boosted body", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 101,
            reblog: true,
            proper_username: "bob",
            proper_id: 102,
            ..Default::default()
        })),
    });
    assert_eq!(boost, expected(&cases, "status_reblog"));

    let reply = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: Some(status::Prepend::Reply {
            acct_link: &BOB.inline_link(&status_path(9, 55)),
        }),
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 103,
            proper_id: 103,
            ..Default::default()
        })),
    });
    assert_eq!(reply, expected(&cases, "status_reply"));

    let reply_no_thread = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: Some(status::Prepend::Reply {
            acct_link: &CAROL.inline_link(&CAROL.admin_path()),
        }),
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 104,
            proper_id: 104,
            ..Default::default()
        })),
    });
    assert_eq!(reply_no_thread, expected(&cases, "status_reply_no_thread"));

    let spoiler = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &spoiler_content("CW &lt;text&gt;", "Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 105,
            proper_id: 105,
            ..Default::default()
        })),
    });
    assert_eq!(spoiler, expected(&cases, "status_spoiler"));
}

#[test]
fn status_attachments_match_the_rails_partial() {
    let cases = oracle();

    let single = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: Some(status_attachments::Poll {
            multiple: false,
            options: &[
                status_attachments::PollOption {
                    label: "Yes",
                    text_html: "<p>Yes</p>",
                },
                status_attachments::PollOption {
                    label: "No & maybe",
                    text_html: "<p>No & maybe</p>",
                },
            ],
        }),
        preview_card: None,
        media: None,
        quote: None,
    });
    assert_eq!(
        plain_status(106, &ALICE, "Hello world", &single),
        expected(&cases, "status_poll_single")
    );

    let multiple = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: Some(status_attachments::Poll {
            multiple: true,
            options: &[
                status_attachments::PollOption {
                    label: "Alpha",
                    text_html: "<p>Alpha</p>",
                },
                status_attachments::PollOption {
                    label: "Beta",
                    text_html: "<p>Beta</p>",
                },
            ],
        }),
        preview_card: None,
        media: None,
        quote: None,
    });
    assert_eq!(
        plain_status(107, &ALICE, "Hello world", &multiple),
        expected(&cases, "status_poll_multiple")
    );

    for (id, key, component) in [
        (111, "status_video", "<div class=\"video-player\"></div>"),
        (112, "status_audio", "<div class=\"audio-player\"></div>"),
        (113, "status_gallery", "<div class=\"media-gallery\"></div>"),
    ] {
        let media = status_attachments::render(&status_attachments::StatusAttachments {
            locale: "en",
            is_quote: false,
            poll: None,
            preview_card: None,
            media: Some(component),
            quote: None,
        });
        assert_eq!(
            plain_status(id, &ALICE, "Hello world", &media),
            expected(&cases, key)
        );
    }
}

#[test]
fn preview_cards_match_the_rails_partial() {
    let cases = oracle();

    let card = preview_card::render(&preview_card::PreviewCard {
        locale: "en",
        aspect_ratio_classname: "status-card__image--large",
        blurhash: Some("UZLNfk"),
        image_url: "/preview/card.png",
        url: "https://example.test/article",
        language: "en",
        provider_name: "example.test",
        published_at_iso8601: Some(CREATED_ISO),
        published_at_label: Some(CREATED_LABEL),
        title: "A title",
        author_name: None,
        description: "A description",
    });
    let attachments = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: Some(&card),
        media: None,
        quote: None,
    });
    assert_eq!(
        plain_status(108, &ALICE, "Hello world", &attachments),
        expected(&cases, "status_preview_card")
    );

    let author_card = preview_card::render(&preview_card::PreviewCard {
        locale: "en",
        aspect_ratio_classname: "status-card__image--video",
        blurhash: Some("UZLNfk"),
        image_url: "/preview/card.png",
        url: "https://example.test/article",
        language: "de",
        provider_name: "example.test",
        published_at_iso8601: None,
        published_at_label: None,
        title: "A title",
        author_name: Some("The Author"),
        description: "A description",
    });
    let attachments = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: Some(&author_card),
        media: None,
        quote: None,
    });
    assert_eq!(
        plain_status(109, &ALICE, "Hello world", &attachments),
        expected(&cases, "status_preview_card_author")
    );

    let small_card = preview_card::render(&preview_card::PreviewCard {
        locale: "en",
        aspect_ratio_classname: "status-card__image--normal",
        blurhash: None,
        image_url: "",
        url: "https://example.test/article",
        language: "",
        provider_name: "example.test",
        published_at_iso8601: None,
        published_at_label: None,
        title: "A title",
        author_name: None,
        description: "A description",
    });
    let attachments = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: Some(&small_card),
        media: None,
        quote: None,
    });
    assert_eq!(
        plain_status(110, &ALICE, "Hello world", &attachments),
        expected(&cases, "status_preview_card_small")
    );
}

fn quoted_status() -> String {
    status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--is-quote"),
        prepend: None,
        info: Some(quote_info(200, &BOB, true)),
        content: &content("Quoted body", ""),
        meta: None,
    })
}

#[test]
fn quotes_match_the_rails_partial() {
    let cases = oracle();

    let accepted = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: None,
        media: None,
        quote: Some(status_attachments::Quote::Accepted {
            author_acct: "",
            nested_html: &quoted_status(),
        }),
    });
    let rendered = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--has-quote"),
        prepend: None,
        info: None,
        content: &content("Hello world", &accepted),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 114,
            proper_id: 114,
            ..Default::default()
        })),
    });
    assert_eq!(rendered, expected(&cases, "status_quote_accepted"));

    for (id, key, state, link) in [
        (
            115,
            "status_quote_pending",
            status_attachments::QuoteState::Pending,
            None,
        ),
        (
            116,
            "status_quote_revoked",
            status_attachments::QuoteState::Revoked,
            Some(status_path(BOB.id, 200)),
        ),
        (
            117,
            "status_quote_unavailable",
            status_attachments::QuoteState::NotAvailable,
            None,
        ),
        (
            118,
            "status_quote_revoked_denied",
            status_attachments::QuoteState::Revoked,
            None,
        ),
    ] {
        let attachments = status_attachments::render(&status_attachments::StatusAttachments {
            locale: "en",
            is_quote: false,
            poll: None,
            preview_card: None,
            media: None,
            quote: Some(status_attachments::Quote::Error {
                state,
                view_link: link.as_deref(),
            }),
        });
        let rendered = status::render(&status::Status {
            locale: "en",
            assets: assets(),
            classnames: Some("status--has-quote"),
            prepend: None,
            info: None,
            content: &content("Hello world", &attachments),
            meta: Some(meta_of(&MetaSpec {
                account: &ALICE,
                id,
                proper_id: id,
                can_show: id != 118,
                ..Default::default()
            })),
        });
        assert_eq!(rendered, expected(&cases, key), "case {key}");
    }
}

#[test]
fn quote_rendering_matches_the_rails_partial() {
    let cases = oracle();

    let is_quote = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--is-quote"),
        prepend: None,
        info: Some(quote_info(119, &BOB, true)),
        content: &content("Hello world", ""),
        meta: None,
    });
    assert_eq!(is_quote, expected(&cases, "status_is_quote"));

    let denied = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--is-quote"),
        prepend: None,
        info: Some(quote_info(120, &BOB, false)),
        content: &content("Hello world", ""),
        meta: None,
    });
    assert_eq!(denied, expected(&cases, "status_is_quote_denied"));

    let author_button = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: true,
        poll: None,
        preview_card: None,
        media: None,
        quote: Some(status_attachments::Quote::Accepted {
            author_acct: "@alice",
            nested_html: "",
        }),
    });
    let nested = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--is-quote"),
        prepend: None,
        info: Some(quote_info(121, &ALICE, true)),
        content: &content("Hello world", &author_button),
        meta: None,
    });
    assert_eq!(nested, expected(&cases, "status_is_quote_nested"));
}

#[test]
fn status_meta_matches_the_rails_partial() {
    let cases = oracle();

    let full = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 123,
            proper_id: 123,
            visibility: "direct",
            edited: true,
            discarded: true,
            application: Some("Test <App>"),
            proper_sensitive: true,
            ..Default::default()
        })),
    });
    assert_eq!(full, expected(&cases, "status_meta_full"));

    let unlisted = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 124,
            proper_id: 124,
            visibility: "unlisted",
            edited: true,
            ..Default::default()
        })),
    });
    assert_eq!(unlisted, expected(&cases, "status_meta_unlisted"));

    let private = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 125,
            proper_id: 125,
            visibility: "private",
            ..Default::default()
        })),
    });
    assert_eq!(private, expected(&cases, "status_meta_private"));

    let current_page = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 126,
            proper_id: 126,
            current_page: true,
            ..Default::default()
        })),
    });
    assert_eq!(current_page, expected(&cases, "status_current_page"));

    let denied = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &content("Hello world", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 127,
            proper_id: 127,
            can_show: false,
            ..Default::default()
        })),
    });
    assert_eq!(denied, expected(&cases, "status_denied"));

    let reblog_meta = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: Some(status::Prepend::Boost {
            acct_link: &BOB.inline_link(&status_path(BOB.id, 129)),
        }),
        info: None,
        content: &content("Boosted sensitive", ""),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 128,
            reblog: true,
            proper_username: "bob",
            proper_id: 129,
            proper_sensitive: true,
            visibility: "unlisted",
            ..Default::default()
        })),
    });
    assert_eq!(reblog_meta, expected(&cases, "status_reblog_meta"));
}

#[test]
fn spoilers_with_attachments_match_the_rails_partial() {
    let cases = oracle();

    let media = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: None,
        media: Some("<div class=\"video-player\"></div>"),
        quote: None,
    });
    let rendered = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: None,
        prepend: None,
        info: None,
        content: &spoiler_content("CW", "Hello world", &media),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 132,
            proper_id: 132,
            ..Default::default()
        })),
    });
    assert_eq!(rendered, expected(&cases, "status_spoiler_media"));

    let quote = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: None,
        media: None,
        quote: Some(status_attachments::Quote::Accepted {
            author_acct: "",
            nested_html: &quoted_status(),
        }),
    });
    let rendered = status::render(&status::Status {
        locale: "en",
        assets: assets(),
        classnames: Some("status--has-quote"),
        prepend: None,
        info: None,
        content: &spoiler_content("CW", "Hello world", &quote),
        meta: Some(meta_of(&MetaSpec {
            account: &ALICE,
            id: 133,
            proper_id: 133,
            ..Default::default()
        })),
    });
    assert_eq!(rendered, expected(&cases, "status_spoiler_quote"));
}

#[test]
fn batch_rows_match_the_rails_partials() {
    let cases = oracle();

    let rows: String = [(130, &ALICE), (131, &BOB)]
        .iter()
        .map(|(id, account)| {
            status_batch_row::render(&status_batch_row::StatusBatchRow {
                object_name: STATUS_BATCH_OBJECT,
                id: *id,
                status: &plain_status(*id, account, "Hello world", ""),
            })
        })
        .collect();
    assert_eq!(rows, expected(&cases, "status_batch_row"));

    let rows: String = [collection_full(), collection_plain()]
        .iter()
        .zip([7, 8])
        .map(|(rendered, id)| {
            collection_batch_row::render(&collection_batch_row::CollectionBatchRow {
                object_name: COLLECTION_BATCH_OBJECT,
                id,
                collection: rendered,
            })
        })
        .collect();
    assert_eq!(rows, expected(&cases, "collection_batch_row"));
}

fn collection_full() -> String {
    collection::render(&collection::Collection {
        locale: "en",
        tag: Some(collection::Tag {
            admin_path: "/admin/tags/31",
            formatted_name: "#books",
        }),
        name: "My <collection>",
        description: "A description & more",
        can_show: true,
        current_page: false,
        admin_path: "/admin/accounts/1/collections/7",
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        sensitive: true,
        accepted_items_count: 4,
        assets: assets(),
        public_path: "/collections/7",
    })
}

fn collection_plain() -> String {
    collection::render(&collection::Collection {
        locale: "en",
        tag: None,
        name: "Plain",
        description: "Nothing here",
        can_show: true,
        current_page: false,
        admin_path: "/admin/accounts/2/collections/8",
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        sensitive: false,
        accepted_items_count: 1,
        assets: assets(),
        public_path: "/collections/8",
    })
}

#[test]
fn collections_match_the_rails_partial() {
    let cases = oracle();

    assert_eq!(collection_full(), expected(&cases, "collection_full"));
    assert_eq!(collection_plain(), expected(&cases, "collection_plain"));

    let denied = collection::render(&collection::Collection {
        locale: "en",
        tag: None,
        name: "Plain",
        description: "Nothing here",
        can_show: false,
        current_page: false,
        admin_path: "/admin/accounts/2/collections/8",
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        sensitive: false,
        accepted_items_count: 1,
        assets: assets(),
        public_path: "/collections/8",
    });
    assert_eq!(denied, expected(&cases, "collection_denied"));

    let current_page = collection::render(&collection::Collection {
        locale: "en",
        tag: Some(collection::Tag {
            admin_path: "/admin/tags/31",
            formatted_name: "#books",
        }),
        name: "My <collection>",
        description: "A description & more",
        can_show: true,
        current_page: true,
        admin_path: "/admin/accounts/1/collections/7",
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        sensitive: true,
        accepted_items_count: 4,
        assets: assets(),
        public_path: "/collections/7",
    });
    assert_eq!(current_page, expected(&cases, "collection_current_page"));
}

#[test]
fn status_edits_match_the_rails_partial() {
    let cases = oracle();

    let first = status_edit::render(&status_edit::StatusEdit {
        locale: "en",
        first: true,
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        content: &content("Edited body", ""),
        sensitive: false,
        assets: assets(),
    });
    assert_eq!(first, expected(&cases, "status_edit_first"));

    let other = status_edit::render(&status_edit::StatusEdit {
        locale: "en",
        first: false,
        created_at_iso8601: EDITED_ISO,
        created_at_label: EDITED_LABEL,
        content: &spoiler_content("Edit CW", "Edited body", ""),
        sensitive: true,
        assets: assets(),
    });
    assert_eq!(other, expected(&cases, "status_edit_other"));

    let media = status_attachments::render(&status_attachments::StatusAttachments {
        locale: "en",
        is_quote: false,
        poll: None,
        preview_card: None,
        media: Some("<div class=\"audio-player\"></div>"),
        quote: None,
    });
    let with_media = status_edit::render(&status_edit::StatusEdit {
        locale: "en",
        first: false,
        created_at_iso8601: CREATED_ISO,
        created_at_label: CREATED_LABEL,
        content: &content("Edited body", &media),
        sensitive: false,
        assets: assets(),
    });
    assert_eq!(with_media, expected(&cases, "status_edit_media"));

    let collection: String = [(true, false), (false, true)]
        .iter()
        .map(|(first, sensitive)| {
            status_edit::render(&status_edit::StatusEdit {
                locale: "en",
                first: *first,
                created_at_iso8601: CREATED_ISO,
                created_at_label: CREATED_LABEL,
                content: &content("Edited body", ""),
                sensitive: *sensitive,
                assets: assets(),
            })
        })
        .collect();
    assert_eq!(collection, expected(&cases, "status_edit_collection"));
}

#[test]
fn the_attachment_list_matches_the_rails_partial() {
    let cases = oracle();

    let rendered = attachment_list::render(
        assets(),
        &[
            attachment_list::Attachment {
                url: "https://cb6e6126.ngrok.io/media_proxy/41/original",
                description: Some("A photo"),
            },
            attachment_list::Attachment {
                url: "https://remote.example/clip.mp4",
                description: None,
            },
            attachment_list::Attachment {
                url: "https://remote.example/media/",
                description: Some(""),
            },
        ],
    );
    assert_eq!(rendered, expected(&cases, "attachment_list"));
}
