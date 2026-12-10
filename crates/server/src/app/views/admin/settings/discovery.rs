use crate::app::views::admin::settings::{
    actions, boolean, form, group, lead, recommendation, section_heading, OBJECT_NAME,
};
use crate::app::views::views_i18n::t;
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.discovery.title";

pub const FEED_ACCESS_MODES: [&str; 3] = ["public", "authenticated", "disabled"];

pub const ALTERNATE_FEED_ACCESS_MODES: [&str; 2] = ["public", "authenticated"];

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub trends: bool,
    pub trendable_by_default: bool,
    pub local_live_feed_access: &'a str,
    pub remote_live_feed_access: &'a str,
    pub local_topic_feed_access: &'a str,
    pub remote_topic_feed_access: &'a str,
    pub bootstrap_timeline_accounts: &'a str,
    pub profile_directory: bool,
    pub wrapstodon: bool,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn feed(locale: &str, attribute: &str, value: &str, modes: &[&str], errors: Vec<String>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Select, "with_label");
    input.translate_label_and_hint(locale);
    input.collection = modes
        .iter()
        .map(|mode| {
            (
                t(locale, &format!("admin.settings.feed_access.modes.{mode}")).to_owned(),
                (*mode).to_owned(),
            )
        })
        .collect();
    input.value = Some(value.to_owned());
    input.errors = errors;
    input
}

fn column(input: &Input) -> String {
    format!(
        "<div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n",
        simple_form::render(input)
    )
}

fn row(left: &Input, right: &Input) -> String {
    format!(
        "<div class=\"fields-row\">\n{}{}</div>\n",
        column(left),
        column(right)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut trendable = boolean(
        view.locale,
        "trendable_by_default",
        view.trendable_by_default,
    );
    trendable.recommended = Some(recommendation(view.locale, "not_recommended"));

    let feed_input = |attribute: &str, value: &str, modes: &[&str]| {
        feed(
            view.locale,
            attribute,
            value,
            modes,
            (view.errors)(attribute),
        )
    };

    let mut bootstrap = Input::new(
        OBJECT_NAME,
        "bootstrap_timeline_accounts",
        Kind::String,
        "with_block_label",
    );
    bootstrap.translate_label_and_hint(view.locale);
    bootstrap.value = Some(view.bootstrap_timeline_accounts.to_owned());
    bootstrap.errors = (view.errors)("bootstrap_timeline_accounts");

    let body = [
        format!("{}\n", view.error_messages),
        lead(view.locale, "admin.settings.discovery.preamble"),
        section_heading(view.locale, "admin.settings.discovery.trends"),
        group(simple_form::render(&boolean(
            view.locale,
            "trends",
            view.trends,
        ))),
        group(simple_form::render(&trendable)),
        section_heading(view.locale, "admin.settings.discovery.public_timelines"),
        row(
            &feed_input(
                "local_live_feed_access",
                view.local_live_feed_access,
                &FEED_ACCESS_MODES,
            ),
            &feed_input(
                "remote_live_feed_access",
                view.remote_live_feed_access,
                &FEED_ACCESS_MODES,
            ),
        ),
        row(
            &feed_input(
                "local_topic_feed_access",
                view.local_topic_feed_access,
                &ALTERNATE_FEED_ACCESS_MODES,
            ),
            &feed_input(
                "remote_topic_feed_access",
                view.remote_topic_feed_access,
                &FEED_ACCESS_MODES,
            ),
        ),
        section_heading(
            view.locale,
            "admin.settings.discovery.follow_recommendations",
        ),
        group(simple_form::render(&bootstrap)),
        section_heading(view.locale, "admin.settings.discovery.profile_directory"),
        group(simple_form::render(&boolean(
            view.locale,
            "profile_directory",
            view.profile_directory,
        ))),
        section_heading(view.locale, "admin.settings.discovery.wrapstodon"),
        group(simple_form::render(&boolean(
            view.locale,
            "wrapstodon",
            view.wrapstodon,
        ))),
        actions(view.locale),
    ]
    .concat();

    form(view.url, view.authenticity_token, false, &body)
}
