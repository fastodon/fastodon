use crate::app::views::views_i18n::{t, t_count_or, t_with, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::number_helper;
use crate::vendor::ruby_datetime::localized_datetime;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "account_migration";

pub const DOM_CLASS: &str = "account_migration";

pub struct PastMigration<'a> {
    pub acct: &'a str,
    pub followers_count: i64,
    pub created_at: chrono::NaiveDateTime,
    pub target_link: Option<&'a str>,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub moved_card: Option<&'a str>,
    pub moved_pretty_acct: &'a str,
    pub cancel_path: &'a str,
    pub new_redirect_path: &'a str,
    pub aliases_path: &'a str,
    pub cooldown_days: Option<i64>,
    pub with_password: bool,
    /// The form record's `acct`; a new `AccountMigration` holds the column default, "".
    pub acct: &'a str,
    pub acct_errors: &'a [String],
    pub challenge_errors: &'a [String],
    pub past: &'a [PastMigration<'a>],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.migrate")
}

const WARNINGS: [&str; 6] = [
    "migrations.warning.followers",
    "migrations.warning.other_data",
    "migrations.warning.redirect",
    "migrations.warning.backreference_required",
    "migrations.warning.cooldown",
    "migrations.warning.disabled_account",
];

pub fn render(view: &Show<'_>) -> String {
    let header = match view.moved_card {
        Some(card) => format!(
            "<div class=\"simple_form\">\n<div class=\"fields-row\">\n\
             <div class=\"fields-row__column fields-group fields-row__column-6\">\n{card}\n</div>\n\
             <div class=\"fields-row__column fields-group fields-row__column-6\">\n\
             <p class=\"hint\">\n<span class=\"positive-hint\">{}</span>\n</p>\n\
             <p class=\"hint\">{}</p>\n<p class=\"hint\">{}</p>\n</div>\n</div>\n</div>\n",
            escape_once_html(&t_with(
                view.locale,
                "migrations.redirecting_to",
                &[("acct", view.moved_pretty_acct)],
            )),
            escape_once_html(t(view.locale, "migrations.cancel_explanation")),
            action_view::link_to(
                Some(&Content::text(t(view.locale, "migrations.cancel"))),
                view.cancel_path,
                &[("data-method".to_owned(), AttrValue::str("delete"))],
            ),
        ),
        None => format!(
            "<div class=\"simple_form\">\n<p class=\"hint\">\n<span class=\"positive-hint\">{}</span>\n</p>\n</div>\n",
            escape_once_html(t(view.locale, "migrations.not_redirecting"))
        ),
    };

    let disabled = view.cooldown_days.is_some();
    let notice = match view.cooldown_days {
        Some(days) => format!(
            "<p class=\"hint\">\n<span class=\"warning-hint\">{}</span>\n</p>\n",
            escape_once_html(&t_count_or(view.locale, "migrations.on_cooldown", days))
        ),
        None => {
            let items: String = WARNINGS
                .iter()
                .map(|key| {
                    format!(
                        "<li class=\"warning-hint\">{}</li>\n",
                        escape_once_html(t(view.locale, key))
                    )
                })
                .collect();
            format!(
                "<p class=\"hint\">{}</p>\n<ul class=\"hint\">\n{items}</ul>\n",
                escape_once_html(t(view.locale, "migrations.warning.before"))
            )
        }
    };

    let mut acct = Input::new(OBJECT_NAME, "acct", Kind::String, "with_block_label");
    acct.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["account_migration"],
        None,
        "acct",
    )
    .map(str::to_owned);
    acct.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["account_migration"],
        None,
        "acct",
    )
    .map(escape_once_html);
    // `validates :acct, presence: true`
    acct.required_class_only = true;
    acct.value = Some(view.acct.to_owned());
    acct.errors = view.acct_errors.to_vec();
    acct.disabled = disabled;
    acct.input_html = vec![
        ("autocapitalize".to_owned(), AttrValue::str("none")),
        ("autocorrect".to_owned(), AttrValue::str("off")),
    ];

    let challenge = challenge_input(
        view.locale,
        OBJECT_NAME,
        view.with_password,
        disabled,
        view.challenge_errors,
    );

    let body = format!(
        "{notice}<p class=\"hint\">{}</p>\n<hr class=\"spacer\">\n{}\n<div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-group fields-row__column-6\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-group fields-row__column-6\">\n{}\n</div>\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        t_with(
            view.locale,
            "migrations.warning.only_redirect_html",
            &[("path", view.new_redirect_path)],
        ),
        view.error_messages,
        simple_form::render(&acct),
        simple_form::render(&challenge),
        simple_form::button_with(
            "button",
            t(view.locale, "migrations.proceed_with_move"),
            "submit",
            Some("button button--destructive"),
            disabled,
        ),
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    let past = if view.past.is_empty() {
        String::new()
    } else {
        let rows: String = view
            .past
            .iter()
            .map(|migration| {
                let target = match migration.target_link {
                    Some(link) => format!("{link}\n"),
                    None => format!("{}\n", escape_once_html(migration.acct)),
                };
                let formatted = localized_datetime(migration.created_at, view.locale);
                format!(
                    "<tr>\n<td>\n{target}</td>\n<td>{}</td>\n<td>\n\
                     <time class=\"time-ago\" datetime=\"{}\" title=\"{}\">{}</time>\n</td>\n</tr>\n",
                    escape_once_html(
                        &number_helper::number_with_delimiter_for_locale(
                            migration.followers_count,
                            view.locale
                        )
                        .unwrap_or_else(|| migration.followers_count.to_string())
                    ),
                    crate::vendor::ruby_datetime::naive_time_iso8601(migration.created_at),
                    escape_once_html(&formatted),
                    escape_once_html(&formatted),
                )
            })
            .collect();
        format!(
            "<hr class=\"spacer\">\n<h3 class=\"heading-medium\">{}</h3>\n<hr class=\"spacer\">\n\
             <div class=\"table-wrapper\">\n<table class=\"table inline-table\">\n<thead>\n<tr>\n\
             <th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n<tbody>\n{rows}</tbody>\n\
             </table>\n</div>\n",
            escape_once_html(t(view.locale, "migrations.past_migrations")),
            escape_once_html(t(view.locale, "migrations.acct")),
            escape_once_html(t(view.locale, "migrations.followers_count")),
        )
    };

    format!(
        "{header}<hr class=\"spacer\">\n<h3 class=\"heading-medium\">{}</h3>\n{form}{past}\
         <hr class=\"spacer\">\n<h3 class=\"heading-medium\">{}</h3>\n<p class=\"muted-hint\">{}</p>\n",
        escape_once_html(t(view.locale, "auth.migrate_account")),
        escape_once_html(t(view.locale, "migrations.incoming_migrations")),
        t_with(
            view.locale,
            "migrations.incoming_migrations_html",
            &[("path", view.aliases_path)],
        ),
    )
}

pub fn challenge_input(
    locale: &str,
    object_name: &str,
    with_password: bool,
    disabled: bool,
    errors: &[String],
) -> Input {
    let (attribute, kind, autocomplete) = if with_password {
        ("current_password", Kind::Password, "current-password")
    } else {
        ("current_username", Kind::String, "off")
    };
    let scope = object_name;
    let mut input = Input::new(object_name, attribute, kind, "with_block_label");
    input.label = Some(
        simple_form::translate_from_namespace(locale, "labels", &[scope], None, attribute)
            .map(str::to_owned)
            .unwrap_or_else(|| simple_form::humanize(attribute)),
    );
    input.hint = simple_form::translate_from_namespace(locale, "hints", &[scope], None, attribute)
        .map(escape_once_html);
    input.required = true;
    input.disabled = disabled;
    input.errors = errors.to_vec();
    input.input_html = vec![("autocomplete".to_owned(), AttrValue::str(autocomplete))];
    input
}
