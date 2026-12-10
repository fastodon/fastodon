use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};

pub const BODY_CLASSES: &str = "app-body";

pub struct Show<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    /// `usable_effective_date` when it is not past.
    pub effective_date: Option<EffectiveDate<'a>>,
    pub terms_of_service_path: &'a str,
}

/// The date as `Date#to_s` writes it and as `l` formats it.
#[derive(Debug, Clone, Copy)]
pub struct EffectiveDate<'a> {
    pub iso: &'a str,
    pub localized: &'a str,
}

pub fn header_tags() -> String {
    format!(
        "{}\n",
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str("noindex, noarchive")),
                ("name".to_owned(), AttrValue::str("robots")),
            ],
        )
    )
}

pub fn render(view: &Show<'_>) -> String {
    let preamble = match view.effective_date {
        None => t(
            view.locale,
            "terms_of_service_interstitial.past_preamble_html",
        )
        .to_owned(),
        // `tag.time(l(date), class: 'formatted', datetime: date)`
        Some(date) => t_with(
            view.locale,
            "terms_of_service_interstitial.future_preamble_html",
            &[(
                "date",
                &format!(
                    "<time class=\"formatted\" datetime=\"{}\">{}</time>",
                    escape_once_html(date.iso),
                    escape_once_html(date.localized)
                ),
            )],
        ),
    };

    format!(
        "<div class=\"simple_form\">\n<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{preamble}</p>\n\
         <p class=\"lead\">{}</p>\n<div class=\"stacked-actions\">\n{}\n</div>\n</div>\n",
        escape_once_html(&t_with(
            view.locale,
            "terms_of_service_interstitial.title",
            &[("domain", view.domain)],
        )),
        escape_once_html(&t_with(
            view.locale,
            "user_mailer.terms_of_service_changed.agreement",
            &[("domain", view.domain)],
        )),
        action_view::link_to(
            Some(&action_view::Content::text(t(
                view.locale,
                "terms_of_service_interstitial.review_link"
            ))),
            view.terms_of_service_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}
