use crate::app::views::invites::{EXPIRATION_DURATIONS, MAX_USES_COUNTS, OBJECT_NAME};
use crate::app::views::views_i18n::{t, t_count_or};
use crate::vendor::simple_form::{self, Input, Kind};

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub max_uses: Option<i64>,
    pub expires_in: Option<i64>,
    pub autofollow: bool,
    pub error_messages: &'a str,
}

pub fn render(view: &FormFields<'_>) -> String {
    let mut max_uses = Input::new(OBJECT_NAME, "max_uses", Kind::Select, "with_label");
    max_uses.translate_label_and_hint(view.locale);
    max_uses.include_blank = view.max_uses.is_none();
    max_uses.blank_label = Some(t(view.locale, "invites.max_uses_prompt").to_owned());
    max_uses.collection = MAX_USES_COUNTS
        .iter()
        .map(|count| {
            (
                t_count_or(view.locale, "invites.max_uses", *count),
                count.to_string(),
            )
        })
        .collect();
    max_uses.value = view.max_uses.map(|value| value.to_string());

    let mut expires_in = Input::new(OBJECT_NAME, "expires_in", Kind::Select, "with_label");
    expires_in.translate_label_and_hint(view.locale);
    expires_in.include_blank = view.expires_in.is_none();
    expires_in.blank_label = Some(t(view.locale, "invites.expires_in_prompt").to_owned());
    expires_in.collection = EXPIRATION_DURATIONS
        .iter()
        .map(|seconds| {
            (
                t(view.locale, &format!("invites.expires_in.{seconds}")).to_owned(),
                seconds.to_string(),
            )
        })
        .collect();
    expires_in.value = view.expires_in.map(|value| value.to_string());

    let mut autofollow = Input::new(OBJECT_NAME, "autofollow", Kind::Boolean, "with_label");
    autofollow.translate_label_and_hint(view.locale);
    autofollow.checked = view.autofollow;

    format!(
        "{}\n<div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&max_uses),
        simple_form::render(&expires_in),
        simple_form::render(&autofollow),
        simple_form::button("button", t(view.locale, "invites.generate"), "submit")
    )
}
