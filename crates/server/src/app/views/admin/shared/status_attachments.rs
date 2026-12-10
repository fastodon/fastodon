use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct PollOption<'a> {
    pub label: &'a str,
    pub text_html: &'a str,
}

pub struct Poll<'a> {
    pub multiple: bool,
    pub options: &'a [PollOption<'a>],
}

pub enum QuoteState {
    Pending,
    Revoked,
    NotAvailable,
}

impl QuoteState {
    fn key(&self) -> &'static str {
        match self {
            QuoteState::Pending => "statuses.quote_error.pending_approval",
            QuoteState::Revoked => "statuses.quote_error.revoked",
            QuoteState::NotAvailable => "statuses.quote_error.not_available",
        }
    }
}

pub enum Quote<'a> {
    Accepted {
        author_acct: &'a str,
        nested_html: &'a str,
    },
    Error {
        state: QuoteState,
        view_link: Option<&'a str>,
    },
}

pub struct StatusAttachments<'a> {
    pub locale: &'a str,
    pub is_quote: bool,
    pub poll: Option<Poll<'a>>,
    pub preview_card: Option<&'a str>,
    pub media: Option<&'a str>,
    pub quote: Option<Quote<'a>>,
}

fn poll_html(locale: &str, poll: &Poll<'_>) -> String {
    let items: String = poll
        .options
        .iter()
        .map(|option| {
            let input = if poll.multiple {
                format!(
                    "<span aria-label=\"{}\" class=\"poll__input checkbox\" role=\"checkbox\"></span>\n",
                    escape_once_html(option.label)
                )
            } else {
                format!(
                    "<span aria-label=\"{}\" class=\"poll__input\" role=\"radio\"></span>",
                    escape_once_html(option.label)
                )
            };
            format!(
                "<li><label class=\"poll__option disabled\">{input}\
                 <span class=\"poll__option__text\">\n{}\n</span></label></li>\n",
                option.text_html
            )
        })
        .collect();

    format!(
        "<div class=\"poll\">\n<ul>\n{items}</ul>\n\
         <button class=\"button button-secondary\" disabled>\n{}\n</button>\n</div>\n",
        escape_once_html(t(locale, "polls.vote"))
    )
}

fn quote_html(locale: &str, is_quote: bool, quote: &Quote<'_>) -> String {
    match quote {
        Quote::Accepted {
            author_acct,
            nested_html,
        } => {
            if is_quote {
                format!(
                    "<div class=\"status__quote-author-button\">\n<span>{}</span>\n</div>\n",
                    escape_once_html(&t_with(
                        locale,
                        "statuses.quote_post_author",
                        &[("acct", author_acct)],
                    ))
                )
            } else {
                format!("<div class=\"status__quote\">\n{nested_html}\n</div>\n")
            }
        }
        Quote::Error { state, view_link } => {
            let link = view_link
                .map(|path| {
                    format!(
                        "<a class=\"link-button\" href=\"{}\">{}\n</a>",
                        escape_once_html(path),
                        escape_once_html(t(locale, "admin.statuses.view_quoted_post"))
                    )
                })
                .unwrap_or_default();
            format!(
                "<div class=\"status__quote status__quote--error\">\n<span>{}</span>\n{link}</div>\n",
                escape_once_html(t(locale, state.key()))
            )
        }
    }
}

pub fn render(view: &StatusAttachments<'_>) -> String {
    let mut output = String::new();

    if let Some(poll) = &view.poll {
        output.push_str(&poll_html(view.locale, poll));
    }

    if let Some(preview_card) = view.preview_card {
        output.push_str(preview_card);
        output.push('\n');
    }

    if let Some(media) = view.media {
        output.push_str(media);
        output.push('\n');
    }

    if let Some(quote) = &view.quote {
        output.push_str(&quote_html(view.locale, view.is_quote, quote));
    }

    output
}
