use crate::vendor::ruby_string::is_blank;
use serde_json::{Map, Value};

use crate::app::views::admin::shared::{preview_card, status, status_attachments, status_content};
use crate::app::views::statuses::attachment_list;
use crate::error::AppResult;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::models::status::{StatusRow, Visibility};
use crate::AppState;

pub fn status_path(account_id: i64, id: i64) -> String {
    format!("/admin/accounts/{account_id}/statuses/{id}")
}

pub struct Options<'a> {
    pub locale: &'a str,
    pub can_show: bool,
    pub current_path: Option<&'a str>,
    pub autoplay: bool,
    pub viewer_account_id: Option<i64>,
}

async fn load_emojis(
    state: &AppState,
    spoiler_text: &str,
    text: &str,
    poll_options: &[String],
    domain: Option<&str>,
) -> AppResult<Vec<crate::app::lib::emoji_formatter::CustomEmoji>> {
    let mut fields = vec![spoiler_text.to_owned(), text.to_owned()];
    fields.extend(poll_options.iter().cloned());
    let mut redis = state.redis.clone();
    let rows =
        CustomEmojiRow::from_text(state.reading(), &mut redis, &fields.join(" "), domain).await?;
    crate::app::lib::emoji_formatter::CustomEmoji::from_records(&rows, &state.runtime.renderer)
}

fn emojify(
    html: crate::app::lib::text_formatter::SafeHtml,
    emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
    autoplay: bool,
) -> String {
    crate::app::helpers::application_helper::prerender_custom_emojis(
        &html,
        emojis,
        crate::app::lib::emoji_formatter::Options::default(),
        autoplay,
    )
    .into_string()
}

#[derive(Default, sqlx::FromRow)]
struct PollData {
    options: Vec<String>,
    multiple: bool,
}

struct MediaFacts {
    kind: i32,
    url: String,
    description: Option<String>,
}

async fn media_facts(state: &AppState, status: &StatusRow) -> AppResult<Vec<MediaFacts>> {
    let rows =
        crate::models::media_attachment::MediaAttachmentRow::for_status(state.reading(), status.id)
            .await?;
    let ordered = crate::models::status::ordered_media_attachments(
        &rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        status.ordered_media_attachment_ids.as_deref(),
    );

    let routes = crate::config::Routes::from_hosts(&state.hosts());
    Ok(ordered
        .iter()
        .filter_map(|id| rows.iter().find(|row| row.id == *id))
        .map(|row| MediaFacts {
            kind: row.kind,
            url: attachment_url(&routes, row),
            description: row.description.clone(),
        })
        .collect())
}

/// `statuses/_attachment_list`: `media.remote_url.presence || media_proxy_url(media.id, :original)`.
fn attachment_url(
    routes: &crate::config::Routes,
    row: &crate::models::media_attachment::MediaAttachmentRow,
) -> String {
    Some(row.remote_url.as_str())
        .filter(|value| !is_blank(value))
        .map(str::to_owned)
        .unwrap_or_else(|| routes.media_proxy_variant_url(row.id, "original"))
}

async fn media_html(
    state: &AppState,
    options: &Options<'_>,
    status: &StatusRow,
    facts: &[MediaFacts],
) -> AppResult<Option<String>> {
    let Some(first) = facts.first() else {
        return Ok(None);
    };

    let attachments: Vec<attachment_list::Attachment<'_>> = facts
        .iter()
        .map(|entry| attachment_list::Attachment {
            url: &entry.url,
            description: entry.description.as_deref(),
        })
        .collect();
    let list = attachment_list::render(&state.web.assets, &attachments);

    let renderer = state.runtime.renderer.clone();
    let media = crate::app::helpers::media_component_helper::MediaStatus::load(
        state.reading(),
        status.id,
        &state.runtime.renderer.paperclip,
        &renderer.ctx,
    )
    .await?;

    let mut extra = Map::new();
    extra.insert("visible".to_owned(), Value::Bool(false));

    let rendered = if first.kind == crate::models::media_attachment::KIND_VIDEO {
        crate::app::helpers::media_component_helper::render_video_component(
            &media,
            options.viewer_account_id,
            &extra,
            &list,
        )
        .unwrap_or_default()
    } else if first.kind == crate::models::media_attachment::KIND_AUDIO {
        crate::app::helpers::media_component_helper::render_audio_component(
            &media,
            &Map::new(),
            &list,
        )
        .unwrap_or_default()
    } else {
        crate::app::helpers::media_component_helper::render_media_gallery_component(
            &media,
            options.viewer_account_id,
            options.autoplay,
            &extra,
            &list,
        )
    };

    Ok(Some(rendered))
}

async fn preview_card_html(
    state: &AppState,
    locale: &str,
    status_id: i64,
) -> AppResult<Option<String>> {
    let links = crate::models::preview_cards_status::PreviewCardsStatus::for_status(
        state.reading(),
        status_id,
    )
    .await?;
    let Some(link) = links.first() else {
        return Ok(None);
    };
    let card =
        crate::models::preview_card::PreviewCard::find(state.reading(), link.preview_card_id)
            .await?;

    let image_url = card
        .image_attachment()
        .url(
            &state.runtime.renderer.paperclip,
            None,
            crate::support::paperclip::attachment::UrlOverrides::NONE,
        )
        .unwrap_or_default();
    let card_type = crate::models::preview_card::Type::from_i32(card.card_type)
        .unwrap_or(crate::models::preview_card::Type::Link);
    let classname = crate::app::helpers::statuses_helper::preview_card_aspect_ratio_classname(
        card_type.name(),
        card.image_file_name
            .as_deref()
            .is_some_and(|value| !value.is_empty()),
        i64::from(card.width),
        i64::from(card.height),
    );

    let published = card.published_at.map(|stamp| {
        (
            crate::vendor::ruby_datetime::naive_time_iso8601(stamp),
            crate::vendor::ruby_datetime::localized_datetime(stamp, locale),
        )
    });

    Ok(Some(preview_card::render(&preview_card::PreviewCard {
        locale,
        aspect_ratio_classname: classname,
        blurhash: card.blurhash.as_deref(),
        image_url: &image_url,
        url: link.url.as_deref().unwrap_or(&card.url),
        language: card.language.as_deref().unwrap_or(""),
        provider_name: &card.provider_name,
        published_at_iso8601: published.as_ref().map(|(iso, _)| iso.as_str()),
        published_at_label: published.as_ref().map(|(_, label)| label.as_str()),
        title: &card.title,
        author_name: Some(card.author_name.as_str()).filter(|value| !is_blank(value)),
        description: &card.description,
    })))
}

pub async fn render_status(
    state: &AppState,
    options: &Options<'_>,
    status_id: i64,
    is_quote: bool,
) -> AppResult<String> {
    Box::pin(render_status_inner(state, options, status_id, is_quote)).await
}

async fn render_status_inner(
    state: &AppState,
    options: &Options<'_>,
    status_id: i64,
    is_quote: bool,
) -> AppResult<String> {
    let record = StatusRow::find(state.reading(), status_id).await?;
    let account = crate::models::account::find(state.reading(), record.account_id).await?;
    let proper = match record.reblog_of_id {
        Some(id) => StatusRow::find(state.reading(), id).await?,
        None => record.clone(),
    };
    let proper_account = if proper.id == record.id {
        account.clone()
    } else {
        crate::models::account::find(state.reading(), proper.account_id).await?
    };

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let quote = crate::app::lib::inline_renderer::find_quote(state.reading(), record.id).await?;
    let quote_present = quote.is_some();

    let boost = record.reblog_of_id.is_some();
    let reply = !boost && record.reply && record.in_reply_to_id.is_some();

    let mut prepend_link = String::new();
    if boost {
        prepend_link =
            crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_inline_link_to(
                state.reading(),
                Some(&proper_account),
                Some(&status_path(proper_account.id, proper.id)),
            )
            .await?
            .unwrap_or_default();
    } else if reply {
        let target = match record.in_reply_to_account_id {
            Some(id) => Some(crate::models::account::find(state.reading(), id).await?),
            None => None,
        };
        let thread = match record.in_reply_to_id {
            Some(id) => StatusRow::find_by_id(state.reading(), id).await?,
            None => None,
        };
        let path = thread
            .as_ref()
            .map(|row| status_path(row.account_id, row.id));
        prepend_link =
            crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_inline_link_to(
                state.reading(),
                target.as_ref(),
                path.as_deref(),
            )
            .await?
            .unwrap_or_default();
    }

    let visibility = Visibility::from_i32(record.visibility).unwrap_or(Visibility::Public);
    let created_iso = crate::vendor::ruby_datetime::naive_time_iso8601(record.created_at);
    let created_label =
        crate::vendor::ruby_datetime::localized_datetime(record.created_at, options.locale);

    let own_path = status_path(record.account_id, record.id);
    let current_page = options.current_path == Some(own_path.as_str());
    let history_path = format!("{own_path}#history");

    let account_admin_path = crate::config::Routes::admin_account_path(account.id);
    let avatar_url = account.avatar_original_url(&state.runtime.renderer.paperclip);
    let account_emojis =
        crate::app::helpers::accounts_helper::account_custom_emojis(state, &account).await?;
    let display_name_html = crate::app::helpers::accounts_helper::custom_emojified_display_name(
        &account,
        &account_emojis,
        options.autoplay,
    );
    let account_acct = crate::app::helpers::accounts_helper::acct(
        account.domain.is_none(),
        &account.acct(),
        &account.pretty_acct(),
        &hosts.local_domain,
    );

    let poll: PollData = match proper.poll_id {
        Some(poll_id) => sqlx::query_as("SELECT options, multiple FROM polls WHERE id = $1")
            .bind(poll_id)
            .fetch_optional(state.reading())
            .await?
            .unwrap_or_default(),
        None => PollData::default(),
    };

    let emojis = load_emojis(
        state,
        &proper.spoiler_text,
        &proper.text,
        &poll.options,
        proper_account.domain.as_deref(),
    )
    .await?;

    let attachments = build_attachments(
        state,
        options,
        &proper,
        is_quote,
        quote.as_ref(),
        &poll,
        &emojis,
    )
    .await?;

    let mut redis = state.redis.clone();
    let renderer = state.runtime.renderer.clone();
    let raw_content = crate::app::lib::inline_renderer::format_status_content(
        state.reading(),
        &mut redis,
        &renderer,
        &proper,
    )
    .await?;
    let content_html = emojify(
        crate::app::lib::text_formatter::SafeHtml::from(raw_content),
        &emojis,
        options.autoplay,
    );
    let spoiler_present = !is_blank(&proper.spoiler_text);
    let spoiler_html = if spoiler_present {
        emojify(
            crate::app::lib::text_formatter::SafeHtml::from(
                crate::vendor::action_view::escape_once_html(&proper.spoiler_text),
            ),
            &emojis,
            options.autoplay,
        )
    } else {
        String::new()
    };

    let content = status_content::render(&status_content::StatusContent {
        locale: options.locale,
        spoiler_present,
        spoiler_html: &spoiler_html,
        content_html: &content_html,
        attachments: &attachments,
    });

    let application_name = match record.application_id {
        Some(id) => {
            sqlx::query_scalar::<_, String>("SELECT name FROM oauth_applications WHERE id = $1")
                .bind(id)
                .fetch_optional(state.reading())
                .await?
        }
        None => None,
    };

    let public_url = if visibility == Visibility::Direct {
        None
    } else {
        crate::app::lib::activitypub_tag_manager::Uris::new(routes.clone()).url_for(
            &crate::app::lib::activitypub_tag_manager::Target::Status(
                crate::app::lib::inline_renderer::status_ref(&proper, &proper_account, None),
            ),
        )
    };

    let edited_iso = record
        .edited_at
        .map(crate::vendor::ruby_datetime::naive_time_iso8601);
    let edited_label = record
        .edited_at
        .map(|stamp| crate::vendor::ruby_datetime::localized_datetime(stamp, options.locale));
    let prepend = if boost {
        Some(status::Prepend::Boost {
            acct_link: &prepend_link,
        })
    } else if reply {
        Some(status::Prepend::Reply {
            acct_link: &prepend_link,
        })
    } else {
        None
    };

    let info = is_quote.then(|| status::Info {
        can_show: options.can_show,
        current_page,
        status_path: &own_path,
        visibility,
        created_at_iso8601: &created_iso,
        created_at_label: &created_label,
        account_path: &account_admin_path,
        avatar_url: &avatar_url,
        display_name_html: &display_name_html,
        acct: &account_acct,
    });

    let meta = (!is_quote).then(|| status::Meta {
        can_show: options.can_show,
        current_page,
        status_path: &own_path,
        created_at_iso8601: &created_iso,
        created_at_label: &created_label,
        edited: match (edited_iso.as_deref(), edited_label.as_deref()) {
            (Some(iso8601), Some(label)) => Some(status::Edited {
                iso8601,
                label,
                history_path: &history_path,
                current_page: options.current_path == Some(history_path.as_str()),
            }),
            _ => None,
        },
        discarded: record.deleted_at.is_some(),
        application_name: application_name.as_deref(),
        visibility: (!boost).then_some(visibility),
        sensitive: proper.sensitive,
        public_url: public_url.as_deref(),
    });

    Ok(status::render(&status::Status {
        locale: options.locale,
        classnames: crate::app::helpers::statuses_helper::status_classnames(
            is_quote,
            quote_present,
        ),
        prepend,
        info,
        content: &content,
        meta,
        assets: &state.web.assets,
    }))
}

async fn build_attachments(
    state: &AppState,
    options: &Options<'_>,
    proper: &StatusRow,
    is_quote: bool,
    quote: Option<&crate::app::lib::inline_renderer::QuoteRow>,
    poll: &PollData,
    emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
) -> AppResult<String> {
    let poll_options = poll.options.as_slice();
    let card = preview_card_html(state, options.locale, proper.id).await?;
    let facts = media_facts(state, proper).await?;
    let media = media_html(state, options, proper, &facts).await?;

    let quoted = match quote {
        Some(row) => match row.quoted_status_id {
            Some(id) => StatusRow::find_by_id(state.reading(), id).await?,
            None => None,
        },
        None => None,
    };

    let accepted = quote.is_some_and(|row| row.is_accepted()) && quoted.is_some();

    let nested = if accepted && !is_quote {
        let target = quoted.as_ref().expect("accepted quote target");
        Some(render_status(state, options, target.id, true).await?)
    } else {
        None
    };

    let author_acct = if accepted && is_quote {
        let hosts = state.hosts();
        let account = crate::models::account::find(state.reading(), proper.account_id).await?;
        Some(crate::app::helpers::accounts_helper::acct(
            account.domain.is_none(),
            &account.acct(),
            &account.pretty_acct(),
            &hosts.local_domain,
        ))
    } else {
        None
    };

    let view_link = match (&quote, quoted.as_ref()) {
        (Some(_), Some(target)) if !accepted && options.can_show => {
            Some(status_path(target.account_id, target.id))
        }
        _ => None,
    };

    let mut redis = state.redis.clone();
    let renderer = state.runtime.renderer.clone();
    let mut rendered_options: Vec<String> = Vec::with_capacity(poll_options.len());
    for option in poll_options {
        let local = proper.is_local();
        let text = option.clone();
        let raw = crate::app::lib::inline_renderer::with_resolved_mentions(
            state.reading(),
            &mut redis,
            &renderer,
            move |context| {
                let mut format_options = crate::app::lib::text_formatter::Options::new();
                format_options.multiline = false;
                crate::app::helpers::formatting_helper::html_aware_format(
                    &text,
                    local,
                    format_options,
                    context,
                )
                .into_string()
            },
        )
        .await?;
        rendered_options.push(emojify(
            crate::app::lib::text_formatter::SafeHtml::from(raw),
            emojis,
            options.autoplay,
        ));
    }
    let poll_views: Vec<status_attachments::PollOption<'_>> = poll_options
        .iter()
        .zip(rendered_options.iter())
        .map(|(label, html)| status_attachments::PollOption {
            label,
            text_html: html,
        })
        .collect();

    let quote_view = quote.map(|row| {
        if accepted {
            status_attachments::Quote::Accepted {
                author_acct: author_acct.as_deref().unwrap_or(""),
                nested_html: nested.as_deref().unwrap_or(""),
            }
        } else {
            status_attachments::Quote::Error {
                state: match row.state_name().as_str() {
                    "pending" => status_attachments::QuoteState::Pending,
                    "revoked" => status_attachments::QuoteState::Revoked,
                    _ => status_attachments::QuoteState::NotAvailable,
                },
                view_link: view_link.as_deref(),
            }
        }
    });

    Ok(status_attachments::render(
        &status_attachments::StatusAttachments {
            locale: options.locale,
            is_quote,
            poll: (!poll_options.is_empty()).then_some(status_attachments::Poll {
                multiple: poll.multiple,
                options: &poll_views,
            }),
            preview_card: card.as_deref(),
            media: media.as_deref(),
            quote: quote_view,
        },
    ))
}

pub async fn render_status_edit(
    state: &AppState,
    options: &Options<'_>,
    edit: &crate::models::status_edit::StatusEdit,
) -> AppResult<String> {
    let status = StatusRow::find(state.reading(), edit.status_id).await?;
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let poll_options = edit.poll_options.clone().unwrap_or_default();

    let emojis = load_emojis(
        state,
        &edit.spoiler_text,
        &edit.text,
        &poll_options,
        author.domain.as_deref(),
    )
    .await?;

    let mut redis = state.redis.clone();
    let renderer = state.runtime.renderer.clone();
    let local = status.is_local();

    let text = edit.text.clone();
    let raw_content = crate::app::lib::inline_renderer::with_resolved_mentions(
        state.reading(),
        &mut redis,
        &renderer,
        move |context| {
            crate::app::helpers::formatting_helper::html_aware_format(
                &text,
                local,
                crate::app::lib::text_formatter::Options::new(),
                context,
            )
            .into_string()
        },
    )
    .await?;
    let content_html = emojify(
        crate::app::lib::text_formatter::SafeHtml::from(raw_content),
        &emojis,
        options.autoplay,
    );

    let spoiler_present = !is_blank(&edit.spoiler_text);
    let spoiler_html = if spoiler_present {
        emojify(
            crate::app::lib::text_formatter::SafeHtml::from(
                crate::vendor::action_view::escape_once_html(&edit.spoiler_text),
            ),
            &emojis,
            options.autoplay,
        )
    } else {
        String::new()
    };

    let mut rendered_options: Vec<String> = Vec::with_capacity(poll_options.len());
    for option in &poll_options {
        let value = option.clone();
        let raw = crate::app::lib::inline_renderer::with_resolved_mentions(
            state.reading(),
            &mut redis,
            &renderer,
            move |context| {
                let mut format_options = crate::app::lib::text_formatter::Options::new();
                format_options.multiline = false;
                crate::app::helpers::formatting_helper::html_aware_format(
                    &value,
                    local,
                    format_options,
                    context,
                )
                .into_string()
            },
        )
        .await?;
        rendered_options.push(emojify(
            crate::app::lib::text_formatter::SafeHtml::from(raw),
            &emojis,
            options.autoplay,
        ));
    }
    let poll_views: Vec<status_attachments::PollOption<'_>> = poll_options
        .iter()
        .zip(rendered_options.iter())
        .map(|(label, html)| status_attachments::PollOption {
            label,
            text_html: html,
        })
        .collect();

    let preserved = edit.ordered_media_attachments();
    let media = if preserved.is_empty() {
        None
    } else {
        let rows = crate::models::media_attachment::MediaAttachmentRow::for_status(
            state.reading(),
            status.id,
        )
        .await?;
        let routes = crate::config::Routes::from_hosts(&state.hosts());
        let facts: Vec<MediaFacts> = preserved
            .iter()
            .filter_map(|item| {
                rows.iter()
                    .find(|row| row.id == item.media_attachment_id)
                    .map(|row| MediaFacts {
                        kind: row.kind,
                        url: attachment_url(&routes, row),
                        description: item.description.clone(),
                    })
            })
            .collect();
        media_html(state, options, &status, &facts).await?
    };

    let attachments = status_attachments::render(&status_attachments::StatusAttachments {
        locale: options.locale,
        is_quote: false,
        poll: (!poll_options.is_empty()).then_some(status_attachments::Poll {
            multiple: false,
            options: &poll_views,
        }),
        preview_card: None,
        media: media.as_deref(),
        quote: None,
    });

    Ok(status_content::render(&status_content::StatusContent {
        locale: options.locale,
        spoiler_present,
        spoiler_html: &spoiler_html,
        content_html: &content_html,
        attachments: &attachments,
    }))
}
