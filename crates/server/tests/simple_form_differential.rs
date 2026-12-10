use std::collections::HashMap;

use mastodon::vendor::action_view::AttrValue;
use mastodon::vendor::simple_form::{self, Input, Kind};

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/simple_form.json")).expect("fixture parses")
}

fn body(html: &str) -> String {
    let open = html.find('>').expect("form tag") + 1;
    let close = html.rfind("</form>").expect("form close");
    html[open..close].to_owned()
}

fn expect(cases: &HashMap<String, String>, key: &str, rendered: String) {
    let wanted = body(
        cases
            .get(key)
            .unwrap_or_else(|| panic!("missing case {key}")),
    );
    assert_eq!(rendered, wanted, "case {key}");
}

fn title(wrapper: &str) -> Input {
    Input {
        value: Some("Mastodon".to_owned()),
        label: Some("Site title".to_owned()),
        ..Input::new("form", "site_title", Kind::String, wrapper)
    }
}

#[test]
fn wrappers_and_components_match_the_simple_form_oracle() {
    let cases = oracle();

    expect(
        &cases,
        "string_default",
        simple_form::render(&title("default")),
    );
    expect(
        &cases,
        "string_with_label",
        simple_form::render(&title("with_label")),
    );
    expect(
        &cases,
        "string_with_block_label",
        simple_form::render(&title("with_block_label")),
    );
    expect(
        &cases,
        "string_with_floating_label",
        simple_form::render(&title("with_floating_label")),
    );
    expect(
        &cases,
        "string_with_hint",
        simple_form::render(&Input {
            hint: Some("Some hint".to_owned()),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_with_warning_hint",
        simple_form::render(&Input {
            warning_hint: Some("Careful".to_owned()),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_with_append",
        simple_form::render(&Input {
            append: Some("suffix".to_owned()),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_required",
        simple_form::render(&Input {
            required: true,
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_custom_label",
        simple_form::render(&Input {
            label: Some("Custom label".to_owned()),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_label_false",
        simple_form::render(&Input {
            show_label: false,
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_wrapper_html",
        simple_form::render(&Input {
            wrapper_html_class: Some("extra".to_owned()),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_error",
        simple_form::render(&Input {
            value: Some("x".repeat(40)),
            errors: vec!["is too long (maximum is 30 characters)".to_owned()],
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "hidden",
        simple_form::render(&Input {
            value: Some("default".to_owned()),
            ..Input::new("form", "theme", Kind::Hidden, "default")
        }),
    );
    expect(
        &cases,
        "text",
        simple_form::render(&Input {
            value: Some("A short one".to_owned()),
            label: Some("Site short description".to_owned()),
            ..Input::new(
                "form",
                "site_short_description",
                Kind::Text,
                "with_block_label",
            )
        }),
    );
    expect(
        &cases,
        "boolean",
        simple_form::render(&Input {
            checked: true,
            label: Some("Timeline preview".to_owned()),
            ..Input::new("form", "timeline_preview", Kind::Boolean, "with_label")
        }),
    );
    expect(
        &cases,
        "file",
        simple_form::render(&Input {
            label: Some("Thumbnail".to_owned()),
            ..Input::new("form", "thumbnail", Kind::File, "with_block_label")
        }),
    );
    expect(
        &cases,
        "string_disabled",
        simple_form::render(&Input {
            disabled: true,
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "string_hint_false",
        simple_form::render(&title("with_label")),
    );
    expect(
        &cases,
        "string_recommended",
        simple_form::render(&Input {
            recommended: Some(("recommended".to_owned(), "Recommended".to_owned())),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "url",
        simple_form::render(&Input {
            kind: Some(Kind::Url),
            ..title("with_label")
        }),
    );
    expect(
        &cases,
        "boolean_false",
        simple_form::render(&Input {
            label: Some("Trends".to_owned()),
            ..Input::new("form", "trends", Kind::Boolean, "with_label")
        }),
    );
    expect(
        &cases,
        "numeric",
        simple_form::render(&Input {
            value: Some("7".to_owned()),
            label: Some("Backups retention period".to_owned()),
            ..Input::new(
                "form",
                "backups_retention_period",
                Kind::String,
                "with_label",
            )
        }),
    );
    expect(
        &cases,
        "string_input_html",
        simple_form::render(&Input {
            input_html: vec![
                ("maxlength".to_owned(), AttrValue::str("30")),
                ("autocomplete".to_owned(), AttrValue::str("off")),
                ("aria-label".to_owned(), AttrValue::str("Title")),
            ],
            ..title("with_label")
        }),
    );
}

#[test]
fn collections_and_buttons_match_the_simple_form_oracle() {
    let cases = oracle();

    let modes = || {
        vec![
            ("open".to_owned(), "open".to_owned()),
            ("approved".to_owned(), "approved".to_owned()),
            ("none".to_owned(), "none".to_owned()),
        ]
    };
    let base = |kind: Kind, wrapper: &str| Input {
        value: Some("open".to_owned()),
        label: Some("Registrations mode".to_owned()),
        collection: modes(),
        ..Input::new("form", "registrations_mode", kind, wrapper)
    };

    expect(
        &cases,
        "select",
        simple_form::render(&base(Kind::Select, "with_label")),
    );
    expect(
        &cases,
        "select_blank",
        simple_form::render(&Input {
            include_blank: true,
            ..base(Kind::Select, "with_label")
        }),
    );
    expect(
        &cases,
        "select_pairs",
        simple_form::render(&Input {
            collection: vec![
                ("Open".to_owned(), "open".to_owned()),
                ("Approved".to_owned(), "approved".to_owned()),
            ],
            ..base(Kind::Select, "with_label")
        }),
    );
    expect(
        &cases,
        "radio_buttons",
        simple_form::render(&base(Kind::RadioButtons, "with_block_label")),
    );
    expect(
        &cases,
        "check_boxes",
        simple_form::render(&base(Kind::CheckBoxes, "with_block_label")),
    );
    expect(
        &cases,
        "button",
        simple_form::button("button", "Save", "submit"),
    );
    expect(&cases, "submit", simple_form::submit("Save changes"));
    expect(
        &cases,
        "error_notification",
        simple_form::error_notification("Please review the problems below:"),
    );
}

#[test]
fn the_form_tag_matches_the_simple_form_oracle() {
    let cases = oracle();
    let form = |form: &simple_form::Form<'_>, key: &str| {
        assert_eq!(
            simple_form::form_for(form, ""),
            *cases.get(key).unwrap_or_else(|| panic!("missing {key}")),
            "case {key}"
        );
    };

    form(
        &simple_form::Form {
            record: simple_form::Record::Model {
                dom_class: "setting",
                persisted_id: None,
            },
            as_name: Some("form"),
            url: "/admin/settings",
            html: Vec::new(),
            authenticity_token: None,
        },
        "form_new",
    );
    form(
        &simple_form::Form {
            record: simple_form::Record::Model {
                dom_class: "setting",
                persisted_id: None,
            },
            as_name: Some("form_admin_settings"),
            url: "/admin/settings",
            html: Vec::new(),
            authenticity_token: None,
        },
        "form_named",
    );
    form(
        &simple_form::Form {
            record: simple_form::Record::Model {
                dom_class: "setting",
                persisted_id: None,
            },
            as_name: Some("user"),
            url: "/settings/preferences/other",
            html: vec![
                ("id".to_owned(), AttrValue::str("edit_preferences")),
                ("class".to_owned(), AttrValue::str("auth_edit")),
                ("novalidate".to_owned(), AttrValue::Boolean(false)),
                ("method".to_owned(), AttrValue::str("put")),
            ],
            authenticity_token: None,
        },
        "form_html_options",
    );
    form(
        &simple_form::Form {
            record: simple_form::Record::Scope("new_webauthn_credential"),
            as_name: None,
            url: "/settings/webauthn_credentials",
            html: vec![("id".to_owned(), AttrValue::str("new_webauthn_credential"))],
            authenticity_token: None,
        },
        "form_symbol_scope",
    );
    form(
        &simple_form::Form {
            record: simple_form::Record::Model {
                dom_class: "setting",
                persisted_id: Some(7),
            },
            as_name: None,
            url: "/admin/settings",
            html: Vec::new(),
            authenticity_token: None,
        },
        "form_persisted",
    );
}

#[test]
fn the_i18n_lookup_chain_matches_the_simple_form_oracle() {
    let cases = oracle();
    let lookups: HashMap<String, String> =
        serde_json::from_str(&cases["i18n_lookups"]).expect("lookups parse");

    for (key, wanted) in &lookups {
        let parts: Vec<&str> = key.split('/').collect();
        let (namespace, model, action, attribute) = (parts[0], parts[1], parts[2], parts[3]);
        let found = simple_form::translate_from_namespace(
            "en",
            namespace,
            &[model],
            Some(action),
            attribute,
        )
        .unwrap_or("");
        assert_eq!(found, wanted, "lookup {key}");
    }

    let humanized: HashMap<String, String> =
        serde_json::from_str(&cases["humanized"]).expect("humanized parse");
    for (attribute, wanted) in &humanized {
        assert_eq!(
            &simple_form::humanize(attribute),
            wanted,
            "humanize {attribute}"
        );
    }

    assert_eq!(
        simple_form::label_translation("en", &["nosuchmodel"], Some("new"), "nosuch", "Fallback"),
        "Fallback"
    );
}

#[test]
fn the_date_of_birth_input_matches_the_ruby_oracle() {
    use mastodon::app::inputs::date_of_birth_input::{self as dob, Fields, Values};

    let cases = oracle();
    let order: Vec<String> =
        serde_json::from_str(&cases["date_order_en"]).expect("date order parses");
    assert_eq!(dob::ordered_parts("en"), order);
    assert_eq!(dob::label_target("date_of_birth", "en"), "date_of_birth_1i");

    let aria = |index: u8| {
        match index {
            1 => "Year",
            2 => "Month",
            _ => "Day",
        }
        .to_owned()
    };
    let fields = |raw: &str| Fields {
        object_name: "user",
        attribute: "date_of_birth",
        locale: "en",
        values: Values::parse(raw),
        aria_labels: &aria,
        input_html: Vec::new(),
    };

    let wrapped = |body: String| {
        simple_form::render(&Input {
            input_type: Some(dob::INPUT_TYPE.to_owned()),
            custom_input: Some(body),
            label: Some("Date of birth".to_owned()),
            label_for: Some("user_date_of_birth_1i".to_owned()),
            ..Input::new("user", "date_of_birth", Kind::String, "with_block_label")
        })
    };

    expect(
        &cases,
        "date_of_birth",
        wrapped(dob::render(&fields("1988-02-29"))),
    );
    expect(
        &cases,
        "date_of_birth_blank",
        wrapped(dob::render(&fields(""))),
    );
}

#[test]
fn the_shared_error_messages_partial_matches_the_ruby_oracle() {
    use mastodon::app::views::shared::error_messages;

    let cases = oracle();
    let check = |key: &str, rendered: String| {
        assert_eq!(rendered, cases[key], "case {key}");
    };

    check("error_messages_one", error_messages::render("en", 1, &[]));
    check("error_messages_many", error_messages::render("en", 3, &[]));
    check(
        "error_messages_base",
        error_messages::render(
            "en",
            4,
            &["Base is broken".to_owned(), "Another & one".to_owned()],
        ),
    );
    check("error_messages_none", error_messages::render("en", 0, &[]));
}
