use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Scope<'a> {
    pub title: &'a str,
    pub access: &'a str,
}

pub struct New<'a> {
    pub locale: &'a str,
    pub client_name: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub code_challenge: Option<&'a str>,
    pub code_challenge_method: Option<&'a str>,
    pub state: Option<&'a str>,
    pub response_type: &'a str,
    pub scope: &'a str,
    pub scopes: &'a [Scope<'a>],
    pub assets: &'a Assets,
    pub action_path: &'a str,
    pub authenticity_token: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    format!("{}\n", t(locale, "doorkeeper.authorizations.new.title"))
}

fn fields(view: &New<'_>) -> String {
    [
        crate::vendor::action_view::builder_hidden_field("client_id", Some(view.client_id)),
        crate::vendor::action_view::builder_hidden_field("redirect_uri", Some(view.redirect_uri)),
        crate::vendor::action_view::builder_hidden_field("code_challenge", view.code_challenge),
        crate::vendor::action_view::builder_hidden_field(
            "code_challenge_method",
            view.code_challenge_method,
        ),
        crate::vendor::action_view::builder_hidden_field("state", view.state),
        crate::vendor::action_view::builder_hidden_field("response_type", Some(view.response_type)),
        crate::vendor::action_view::builder_hidden_field("scope", Some(view.scope)),
    ]
    .into_iter()
    .map(|field| format!("{field}\n"))
    .collect()
}

fn form(view: &New<'_>, method: Option<&str>, label: &str, class: &str) -> String {
    let method_field = method
        .map(|method| {
            action_view::self_closing(
                "input",
                &[
                    ("type".to_owned(), AttrValue::str("hidden")),
                    ("name".to_owned(), AttrValue::str("_method")),
                    ("value".to_owned(), AttrValue::str(method)),
                ],
            )
        })
        .unwrap_or_default();
    let button = action_view::button_tag(
        &Content::text(label),
        &[("class".to_owned(), AttrValue::str(class))],
    );
    let token = view
        .authenticity_token
        .map(|token| {
            action_view::self_closing(
                "input",
                &[
                    ("type".to_owned(), AttrValue::str("hidden")),
                    ("name".to_owned(), AttrValue::str("authenticity_token")),
                    ("value".to_owned(), AttrValue::str(token)),
                    ("autocomplete".to_owned(), AttrValue::str("off")),
                ],
            )
        })
        .unwrap_or_default();
    format!(
        "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}{token}{fields}{button}\n</form>",
        escape_once_html(view.action_path),
        method_field,
        fields = fields(view),
    )
}

pub fn render_show(locale: &str, code: &str) -> String {
    let input = crate::app::helpers::application_helper::copyable_input(&[
        ("value", code),
        ("class", "oauth-code"),
    ]);
    format!(
        "<div class=\"form-container\">\n<div class=\"flash-message simple_form\">\n<p>{}</p>\n<div class=\"input-copy\">\n<div class=\"input-copy__wrapper\">\n{}\n</div>\n<button class=\"button\" type=\"button\">{}</button>\n</div>\n</div>\n</div>\n",
        t(locale, "doorkeeper.authorizations.show.title"),
        input,
        t(locale, "generic.copy")
    )
}

pub fn require_reauth_page_title(locale: &str) -> String {
    format!(
        "{}\n",
        t(locale, "doorkeeper.authorizations.require_reauth.title")
    )
}

/// `require_reauth`: a `prompt=login` (or `create`) request while signed in asks the user to log
/// out and come back to the stored authorization request.
pub fn render_require_reauth(locale: &str, handle: &str, sign_out_path: &str) -> String {
    format!(
        "<div class=\"form-container simple_form\">\n<div class=\"oauth-prompt\">\n<h3>{}</h3>\n<p>{}</p>\n\
         <div class=\"actions\">\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(t(locale, "doorkeeper.authorizations.require_reauth.title")),
        t_with(
            locale,
            "doorkeeper.authorizations.require_reauth.prompt_html",
            &[("handle", &escape_once_html(handle))],
        ),
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "doorkeeper.authorizations.require_reauth.log_out_and_continue",
            ))),
            sign_out_path,
            &[
                ("method".to_owned(), AttrValue::str("delete")),
                ("class".to_owned(), AttrValue::str("button")),
            ],
        ),
    )
}

/// The script in Doorkeeper's `authorizations/form_post.html.erb` that posts the form on load.
pub const FORM_POST_SCRIPT: &str =
    "\n  window.onload = function () {\n    document.forms['redirect_form'].submit();\n  };\n";

/// Doorkeeper's `authorizations/form_post.html.erb`, which Mastodon renders in its modal
/// layout for `response_mode=form_post`. Its title comes from Doorkeeper's own English locale;
/// no Mastodon locale defines it, so every locale shows the English text.
pub fn render_form_post(redirect_uri: &str, fields: &[(&str, &str)]) -> String {
    let inputs: String = fields
        .iter()
        .map(|(name, value)| format!("    {}\n", action_view::hidden_field_tag(name, Some(value))))
        .collect();
    format!(
        "<header class=\"page-header\">\n  <h1>Submit this form</h1>\n</header>\n\n\
         <form name=\"redirect_form\" action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">\n\
         {inputs}</form>\n<script>{FORM_POST_SCRIPT}</script>\n",
        escape_once_html(redirect_uri)
    )
}

pub fn render_error(description: &str) -> String {
    format!(
        "<div class=\"form-container\">\n<div class=\"flash-message\">\n{}\n</div>\n</div>\n",
        escape_once_html(description)
    )
}

pub fn render(view: &New<'_>) -> String {
    let prompt = t_with(
        view.locale,
        "doorkeeper.authorizations.new.prompt_html",
        &[(
            "client_name",
            &format!("<strong>{}</strong>", escape_once_html(view.client_name)),
        )],
    );
    let scopes = view
        .scopes
        .iter()
        .map(|scope| {
            format!(
                "<li class=\"permissions-list__item\">\n<div class=\"permissions-list__item__icon\">\n{}\n</div>\n<div class=\"permissions-list__item__text\">\n<div class=\"permissions-list__item__text__title\">\n{}\n</div>\n<div class=\"permissions-list__item__text__type\">\n{}\n</div>\n</div>\n</li>\n",
                material_symbol(view.assets, "check"),
                escape_once_html(scope.title),
                escape_once_html(scope.access)
            )
        })
        .collect::<String>();
    format!(
        "<div class=\"form-container simple_form\">\n<div class=\"oauth-prompt\">\n<h3>{}</h3>\n<p>{prompt}</p>\n<h3>{}</h3>\n<ul class=\"permissions-list\">\n{scopes}</ul>\n<div class=\"actions\">\n{}{}</div>\n</div>\n</div>\n",
        t(view.locale, "doorkeeper.authorizations.new.title"),
        t(
            view.locale,
            "doorkeeper.authorizations.new.review_permissions"
        ),
        form(
            view,
            None,
            t(view.locale, "doorkeeper.authorizations.buttons.authorize"),
            "btn"
        ),
        form(
            view,
            Some("delete"),
            t(view.locale, "doorkeeper.authorizations.buttons.deny"),
            "btn negative"
        ),
    )
}
