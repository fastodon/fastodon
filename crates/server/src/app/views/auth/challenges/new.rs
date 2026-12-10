use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "form_challenge";
pub const DOM_CLASS: &str = "form_challenge";
pub const WRAPPER: &str = "with_block_label";

pub struct New<'a> {
    pub locale: &'a str,
    /// The method of the request that rendered the challenge, lowercase (`request_method_symbol`).
    pub request_method: &'a str,
    pub auth_challenge_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub return_to: Option<&'a str>,
    pub current_password_errors: &'a [String],
    pub links: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "challenge.prompt")
}

pub fn render(view: &New<'_>) -> String {
    let mut return_to = Input::new(OBJECT_NAME, "return_to", Kind::Hidden, "default");
    return_to.value = view.return_to.map(str::to_owned);
    return_to.show_label = false;

    let mut current_password = Input::new(OBJECT_NAME, "current_password", Kind::Password, WRAPPER);
    current_password.label = Some(t(view.locale, "challenge.prompt").to_owned());
    current_password.required = true;
    current_password.hint = simple_form::translate(
        view.locale,
        &format!("hints.{OBJECT_NAME}.current_password"),
    )
    .map(str::to_owned);
    current_password.errors = view.current_password_errors.to_vec();
    current_password.input_html = vec![
        (
            "autocomplete".to_owned(),
            AttrValue::str("current-password"),
        ),
        ("autofocus".to_owned(), AttrValue::Boolean(true)),
    ];

    let body = format!(
        "{}\n<div class=\"field-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n\
         <p class=\"hint subtle-hint\">{}</p>\n",
        simple_form::render(&return_to),
        simple_form::render(&current_password),
        simple_form::button("button", t(view.locale, "challenge.confirm"), "submit"),
        t(view.locale, "challenge.hint_html")
    );

    // `url: request.get? ? auth_challenge_path : ''`,
    // `method: request.get? ? :post : request.request_method_symbol`
    let get = view.request_method == "get";
    let url = if get { view.auth_challenge_path } else { "" };
    let method = if get { "post" } else { view.request_method };

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: None,
            },
            as_name: None,
            url,
            html: vec![("method".to_owned(), AttrValue::str(method))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    format!("{form}<div class=\"form-footer\">{}</div>\n", view.links)
}
