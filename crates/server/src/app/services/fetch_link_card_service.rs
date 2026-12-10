use crate::app::lib::request::Environment;
use crate::app::lib::tag_manager::TagManager;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::addressable_uri::Uri;
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedUrl {
    Some(String),
    None,
    Raised,
}

pub fn parse_urls(
    local: bool,
    text: &str,
    mention_hrefs: &HashSet<String>,
    tag_manager: &TagManager,
) -> SelectedUrl {
    let candidates = if local {
        match local_candidates(text) {
            Ok(c) => c,
            Err(()) => return SelectedUrl::Raised,
        }
    } else {
        match remote_candidates(text, mention_hrefs) {
            Ok(c) => c,
            Err(()) => return SelectedUrl::Raised,
        }
    };

    for uri in &candidates {
        if !bad_url(uri, tag_manager) {
            return SelectedUrl::Some(uri.to_s());
        }
    }
    SelectedUrl::None
}

/// Local statuses go through full entity extraction, so "@bob@example.com" is a mention, not a
/// link.
fn local_candidates(text: &str) -> Result<Vec<Uri>, ()> {
    let mut out = Vec::new();
    for entity in crate::app::lib::extractor::extract_entities(text) {
        let crate::app::lib::extractor::Entity::Url(url) = entity else {
            continue;
        };
        let uri = Uri::parse_str(&url.url).map_err(|_| ())?;
        out.push(uri.normalize().map_err(|_| ())?);
    }
    Ok(out)
}

fn remote_candidates(text: &str, mention_hrefs: &HashSet<String>) -> Result<Vec<Uri>, ()> {
    let document = crate::vendor::html_parse::parse_document(text);
    let mut out = Vec::new();
    for element in document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_element())
        .filter(|element| element.name() == "a")
    {
        if skip_link(element, mention_hrefs) {
            continue;
        }
        let Some(href) = element.attr("href") else {
            continue;
        };
        let uri = Uri::parse_str(href).map_err(|_| ())?;
        out.push(uri.normalize().map_err(|_| ())?);
    }
    Ok(out)
}

fn skip_link(element: &scraper::node::Element, mention_hrefs: &HashSet<String>) -> bool {
    let rel_tag = element.attr("rel").is_some_and(|rel| rel.contains("tag"));
    let class_micro = element
        .attr("class")
        .is_some_and(|class| class.contains("u-url") || class.contains("h-card"));
    let mention = element
        .attr("href")
        .is_some_and(|href| mention_hrefs.contains(href));
    rel_tag || class_micro || mention
}

fn bad_url(uri: &Uri, tag_manager: &TagManager) -> bool {
    let host_blank = uri.host().is_none_or(|host| host.trim().is_empty());
    host_blank
        || tag_manager.local_url(&uri.to_s())
        || !matches!(uri.scheme(), Some("http") | Some("https"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tm() -> TagManager {
        TagManager::new("example.com", "example.com")
    }

    fn no_mentions() -> HashSet<String> {
        HashSet::new()
    }

    #[test]
    fn local_picks_the_first_non_bad_url() {
        let text = "see https://example.com/@a/1 and https://good.org/post";
        assert_eq!(
            parse_urls(true, text, &no_mentions(), &tm()),
            SelectedUrl::Some("https://good.org/post".to_owned())
        );
    }

    #[test]
    fn local_uppercase_scheme_and_host_normalize() {
        let text = "HTTPS://Good.ORG/Path";
        assert_eq!(
            parse_urls(true, text, &no_mentions(), &tm()),
            SelectedUrl::Some("https://good.org/Path".to_owned())
        );
    }

    #[test]
    fn local_only_local_url_yields_none() {
        let text = "just https://example.com/@a/1 here";
        assert_eq!(
            parse_urls(true, text, &no_mentions(), &tm()),
            SelectedUrl::None
        );
    }

    #[test]
    fn local_no_url_yields_none() {
        assert_eq!(
            parse_urls(true, "no links at all", &no_mentions(), &tm()),
            SelectedUrl::None
        );
    }

    #[test]
    fn remote_skips_tag_and_microformats_and_mentions() {
        let mentions: HashSet<String> = ["https://m.example/@bob".to_owned()].into_iter().collect();
        let html = r#"<p>
            <a rel="tag" href="https://good.example/tag">#x</a>
            <a class="u-url" href="https://good.example/uurl">card</a>
            <a href="https://m.example/@bob">@bob</a>
            <a href="https://good.example/real">real</a>
        </p>"#;
        assert_eq!(
            parse_urls(false, html, &mentions, &tm()),
            SelectedUrl::Some("https://good.example/real".to_owned())
        );
    }

    #[test]
    fn remote_rel_substring_tag_is_skipped() {
        let html = r#"<a rel="stagnant" href="https://good.example/x">x</a>"#;
        assert_eq!(
            parse_urls(false, html, &no_mentions(), &tm()),
            SelectedUrl::None
        );
    }

    #[test]
    fn remote_non_http_scheme_is_bad() {
        let html = r#"<a href="ftp://good.example/x">x</a><a href="javascript:alert(1)">y</a>"#;
        assert_eq!(
            parse_urls(false, html, &no_mentions(), &tm()),
            SelectedUrl::None
        );
    }

    #[test]
    fn remote_empty_href_is_bad_not_dropped() {
        let html = r#"<a href="">x</a>"#;
        assert_eq!(
            parse_urls(false, html, &no_mentions(), &tm()),
            SelectedUrl::None
        );
    }
}

use crate::models::preview_card::Type as CardType;

pub const CARD_REFRESH_AFTER_SECONDS: i64 = 14 * 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusFacts {
    pub local: bool,
    pub with_preview_card: bool,
    pub with_media: bool,
    pub with_quote: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Skip,
    Rescued,
    Fetch(String),
}

pub fn call_decision(
    facts: StatusFacts,
    text: &str,
    mention_hrefs: &HashSet<String>,
    tag_manager: &TagManager,
) -> Call {
    match parse_urls(facts.local, text, mention_hrefs, tag_manager) {
        SelectedUrl::Raised => Call::Rescued,
        SelectedUrl::None => Call::Skip,
        SelectedUrl::Some(url) => {
            if facts.with_preview_card || facts.with_media || facts.with_quote {
                Call::Skip
            } else {
                Call::Fetch(url)
            }
        }
    }
}

pub fn fetch_lock_name(original_url: &str) -> String {
    format!("fetch:{original_url}")
}

pub fn attach_card_lock_name(status_id: i64) -> String {
    format!("attach_card:{status_id}")
}

pub fn should_process_url(
    card: Option<&crate::models::preview_card::PreviewCard>,
    now_epoch: i64,
) -> bool {
    let Some(card) = card else { return true };

    let stale = card.updated_at.and_utc().timestamp() <= now_epoch - CARD_REFRESH_AFTER_SECONDS;
    let missing_image = crate::models::preview_card::missing_image(
        Some(i64::from(card.width)),
        Some(i64::from(card.height)),
        card.image_file_name.as_deref(),
    );
    stale || missing_image
}

pub fn redirected_url(card_url: &str, final_url: &str) -> Option<String> {
    (card_url != final_url).then(|| final_url.to_owned())
}

pub fn html_response_usable(code: u16, mime_type: Option<&str>) -> bool {
    code == 200 && mime_type == Some("text/html")
}

pub fn accept_language(default_locale: &str) -> String {
    format!("{default_locale}, *;q=0.5")
}

pub fn user_agent(base: &str) -> String {
    format!("{base} Bot")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OembedOutcome {
    Declined,
    Card(Box<OembedCard>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OembedCard {
    pub card_type: CardType,
    pub title: String,
    pub author_name: String,
    pub author_url: String,
    pub provider_name: String,
    pub provider_url: String,
    pub width: i32,
    pub height: i32,
    pub html: String,
    pub embed_url: String,
    pub image_remote_url: Option<String>,
}

pub fn attempt_oembed(embed: &serde_json::Value, endpoint_url: &str) -> OembedOutcome {
    let base = match Uri::parse_str(endpoint_url) {
        Ok(base) => base,
        Err(_) => return OembedOutcome::Declined,
    };

    let join = |value: &str| -> String {
        match Uri::parse_str(value) {
            Ok(relative) => base
                .join(&relative)
                .map_or_else(|_| String::new(), |u| u.to_s()),
            Err(_) => String::new(),
        }
    };
    let string = |key: &str| -> Option<String> {
        embed
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let present =
        |key: &str| -> Option<String> { string(key).filter(|value| !value.trim().is_empty()) };
    let dimension = |key: &str| -> i32 {
        match embed.get(key) {
            Some(serde_json::Value::Number(number)) => number
                .as_i64()
                .unwrap_or(0)
                .clamp(i32::MIN as i64, i32::MAX as i64)
                as i32,
            Some(serde_json::Value::String(text)) if !text.trim().is_empty() => {
                crate::vendor::ruby_coerce::to_i(text).clamp(i32::MIN as i64, i32::MAX as i64)
                    as i32
            }
            _ => 0,
        }
    };

    let Some(card_type) = oembed_type(embed.get("type")) else {
        return OembedOutcome::Declined;
    };

    let mut card = OembedCard {
        card_type,
        title: string("title").unwrap_or_default(),
        author_name: string("author_name").unwrap_or_default(),
        author_url: present("author_url")
            .map(|value| join(&value))
            .unwrap_or_default(),
        provider_name: string("provider_name").unwrap_or_default(),
        provider_url: present("provider_url")
            .map(|value| join(&value))
            .unwrap_or_default(),
        width: 0,
        height: 0,
        html: String::new(),
        embed_url: String::new(),
        image_remote_url: None,
    };

    match card_type {
        CardType::Link => {
            if let Some(thumbnail) = present("thumbnail_url") {
                card.image_remote_url = Some(join(&thumbnail));
            }
        }
        CardType::Photo => {
            let Some(url) = present("url") else {
                return OembedOutcome::Declined;
            };
            card.embed_url = join(&url);
            card.image_remote_url = Some(join(&url));
            card.width = dimension("width");
            card.height = dimension("height");
        }
        CardType::Video => {
            card.width = dimension("width");
            card.height = dimension("height");
            card.html = crate::vendor::sanitize::sanitize_oembed_fragment(
                &string("html").unwrap_or_default(),
            );
            if let Some(thumbnail) = present("thumbnail_url") {
                card.image_remote_url = Some(join(&thumbnail));
            }
        }
        CardType::Rich => return OembedOutcome::Declined,
    }

    OembedOutcome::Card(Box::new(card))
}

fn oembed_type(value: Option<&serde_json::Value>) -> Option<CardType> {
    match value? {
        serde_json::Value::String(name) => CardType::from_name(name),
        serde_json::Value::Number(number) => {
            CardType::from_i32(i32::try_from(number.as_i64()?).ok()?)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attribution {
    pub author_account: bool,
    pub unverified_author_account: bool,
}

pub fn attribution(
    linked_account: bool,
    can_be_attributed_from_domain: bool,
    provider_trendable: Option<bool>,
    account_local: bool,
) -> Attribution {
    if !linked_account {
        return Attribution::default();
    }

    Attribution {
        author_account: can_be_attributed_from_domain || provider_trendable == Some(true),
        unverified_author_account: account_local && !can_be_attributed_from_domain,
    }
}

pub fn opengraph_worth_saving(title: &str, html: &str) -> bool {
    !(title.trim().is_empty() && html.trim().is_empty())
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub locales: &'a crate::app::lib::link_details_extractor::SupportedLocales,
    pub redis: &'a mut ConnectionManager,
    pub storage: &'a Storage<'a>,
    pub tag_manager: &'a TagManager,
    pub uris: &'a crate::app::lib::activitypub_tag_manager::Uris,
    pub default_locale: &'a str,
    pub user_agent_base: &'a str,
    pub date: &'a str,
    pub environment: &'a Environment,
    pub now: chrono::DateTime<chrono::Utc>,
}

pub struct Facts {
    pub local: bool,
    pub text: String,
    pub mention_hrefs: HashSet<String>,
    pub with_preview_card: bool,
    pub with_media: bool,
    pub with_quote: bool,
}

pub async fn call(
    context: &mut Context<'_>,
    status_id: i64,
    facts: &Facts,
    supplied_url: Option<&str>,
) -> AppResult<()> {
    match call_unrescued(context, status_id, facts, supplied_url).await {
        // `rescue Addressable::URI::InvalidURIError`
        Err(crate::error::AppError::InvalidUri) => Ok(()),
        result => result,
    }
}

async fn call_unrescued(
    context: &mut Context<'_>,
    status_id: i64,
    facts: &Facts,
    supplied_url: Option<&str>,
) -> AppResult<()> {
    let original_url = match supplied_url {
        Some(url) if !facts.with_preview_card && !facts.with_media && !facts.with_quote => {
            url.to_owned()
        }
        _ => {
            let Call::Fetch(url) = call_decision(
                StatusFacts {
                    local: facts.local,
                    with_preview_card: facts.with_preview_card,
                    with_media: facts.with_media,
                    with_quote: facts.with_quote,
                },
                &facts.text,
                &facts.mention_hrefs,
                context.tag_manager,
            ) else {
                return Ok(());
            };
            url
        }
    };

    let mut url = original_url.clone();
    let existing =
        crate::models::preview_card::PreviewCard::find_by_url(context.pool, &url).await?;

    let card = if should_process_url(existing.as_ref(), context.now.timestamp()) {
        process_url(context, &mut url).await?
    } else {
        existing
    };

    let Some(card) = card else { return Ok(()) };

    attach_card(context, status_id, &card, &original_url).await
}

async fn attach_card(
    context: &mut Context<'_>,
    status_id: i64,
    card: &crate::models::preview_card::PreviewCard,
    original_url: &str,
) -> AppResult<()> {
    let already: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM preview_cards_statuses WHERE status_id = $1)",
    )
    .bind(status_id)
    .fetch_one(context.pool)
    .await?;
    if already {
        return Ok(());
    }

    crate::models::preview_cards_status::PreviewCardsStatus::create(
        context.pool,
        status_id,
        card.id,
        Some(original_url),
    )
    .await?;

    let status = crate::models::status::StatusRow::find(context.pool, status_id).await?;
    crate::config::cache::delete(context.redis, &format!("v3:statuses/{status_id}")).await?;
    crate::models::trends::links::register(context.pool, context.redis, &status, context.now)
        .await?;
    Ok(())
}

struct Page {
    bytes: Vec<u8>,
    charset: Option<String>,
}

impl Page {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

async fn process_url(
    context: &mut Context<'_>,
    url: &mut String,
) -> AppResult<Option<crate::models::preview_card::PreviewCard>> {
    let page = fetch_html(context, url).await;

    if let Some(card) = try_oembed(context, url, page.as_ref()).await? {
        return Ok(Some(card));
    }

    let Some(page) = page else { return Ok(None) };
    try_opengraph(context, url, &page).await
}

async fn fetch_html(context: &Context<'_>, url: &mut String) -> Option<Page> {
    let mut request = crate::app::lib::request::PreparedRequest::new(
        "get",
        url,
        context.date,
        None,
        context.environment,
    )
    .ok()?;
    request.add_headers("Accept", "text/html");
    request.add_headers("Accept-Language", &accept_language(context.default_locale));
    request.add_headers("User-Agent", &user_agent(context.user_agent_base));

    let (final_url, page) = crate::app::lib::request::detached(move || {
        let mut response = request.perform(None).ok()?;
        if !html_response_usable(response.code, response.mime_type().as_deref()) {
            return None;
        }
        let charset = response.charset().map(str::to_owned);
        let page = response
            .truncated_body(crate::app::lib::request::DEFAULT_BODY_LIMIT)
            .ok()
            .map(|bytes| Page { bytes, charset });
        Some((response.url, page))
    })
    .await?;

    if let Some(redirected) = redirected_url(url, &final_url) {
        *url = redirected;
    }
    page
}

async fn try_oembed(
    context: &mut Context<'_>,
    url: &str,
    page: Option<&Page>,
) -> AppResult<Option<crate::models::preview_card::PreviewCard>> {
    let cached = match crate::app::services::fetch_oembed_service::cache_key(url) {
        Some(key) => crate::config::cache::read(context.redis, &key).await?,
        None => None,
    };

    let mut fetched = None;
    if let Some(cached) = cached.as_ref() {
        let endpoint = cached.get("endpoint").and_then(serde_json::Value::as_str);
        let format = cached
            .get("format")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| match value {
                "json" => Some(crate::app::services::fetch_oembed_service::Format::Json),
                "xml" => Some(crate::app::services::fetch_oembed_service::Format::Xml),
                _ => None,
            });
        fetched = crate::app::services::fetch_oembed_service::call(
            context.redis,
            url,
            &crate::app::services::fetch_oembed_service::CallOptions {
                html: None,
                cached_endpoint: endpoint,
                cached_format: format,
                format: None,
            },
            context.date,
            context.environment,
        )
        .await?;
    }

    if fetched.is_none() {
        let Some(page) = page else { return Ok(None) };
        fetched = crate::app::services::fetch_oembed_service::call(
            context.redis,
            url,
            &crate::app::services::fetch_oembed_service::CallOptions {
                html: Some(&page.text()),
                cached_endpoint: None,
                cached_format: None,
                format: None,
            },
            context.date,
            context.environment,
        )
        .await?;
    }

    let Some(fetched) = fetched else {
        return Ok(None);
    };

    let OembedOutcome::Card(embed) = attempt_oembed(&fetched.oembed, &fetched.endpoint_url) else {
        return Ok(None);
    };

    let mut new = crate::models::preview_card::NewPreviewCard::link(url.to_owned());
    new.card_type = embed.card_type;
    new.title = embed.title.clone();
    new.author_name = embed.author_name.clone();
    new.author_url = embed.author_url.clone();
    new.provider_name = embed.provider_name.clone();
    new.provider_url = embed.provider_url.clone();
    new.width = embed.width;
    new.height = embed.height;
    new.html = embed.html.clone();
    new.embed_url = embed.embed_url.clone();

    let saved =
        crate::models::preview_card::PreviewCard::save_with_optional_image(context.pool, new)
            .await?;

    Ok(Some(
        download_card_image(context, saved, embed.image_remote_url.as_deref()).await?,
    ))
}

async fn try_opengraph(
    context: &mut Context<'_>,
    url: &str,
    page: &Page,
) -> AppResult<Option<crate::models::preview_card::PreviewCard>> {
    let Ok(extractor) = crate::app::lib::link_details_extractor::LinkDetailsExtractor::new_bytes(
        url,
        &page.bytes,
        page.charset.as_deref(),
        context.locales,
    ) else {
        return Ok(None);
    };
    let canonical_url = extractor.canonical_url();
    let attributes = extractor.to_preview_card_attributes();

    if !opengraph_worth_saving(&attributes.title, &attributes.html) {
        return Ok(None);
    }

    let mut new = crate::models::preview_card::NewPreviewCard::link(canonical_url.clone());
    new.title = attributes.title.clone();
    new.description = attributes.description.clone();
    new.image_description = attributes.image_description.clone();
    new.card_type = crate::models::preview_card::Type::from_name(attributes.kind)
        .unwrap_or(crate::models::preview_card::Type::Link);
    new.link_type = crate::models::preview_card::LinkType::from_name(attributes.link_type);
    new.width = crate::vendor::ruby_coerce::to_i(&attributes.width) as i32;
    new.height = crate::vendor::ruby_coerce::to_i(&attributes.height) as i32;
    new.html = attributes.html.clone();
    new.provider_name = attributes.provider_name.clone();
    new.provider_url = attributes.provider_url.clone();
    new.author_name = attributes.author_name.clone();
    new.author_url = attributes.author_url.clone();
    new.embed_url = attributes.embed_url.clone();
    new.language = attributes.language.clone();
    new.published_at = attributes
        .published_at
        .as_deref()
        .and_then(crate::vendor::ruby_datetime::parse_activitypub_datetime);

    let saved =
        crate::models::preview_card::PreviewCard::save_with_optional_image(context.pool, new)
            .await?;

    Ok(Some(
        download_card_image(context, saved, attributes.image_remote_url.as_deref()).await?,
    ))
}

async fn download_card_image(
    context: &mut Context<'_>,
    card: crate::models::preview_card::PreviewCard,
    image_remote_url: Option<&str>,
) -> AppResult<crate::models::preview_card::PreviewCard> {
    let Some(image_remote_url) = image_remote_url else {
        return Ok(card);
    };

    match card
        .download_image(
            context.pool,
            Some(image_remote_url),
            context.storage,
            crate::models::concerns::remotable::Fetch {
                date: context.date,
                environment: context.environment,
                signer: None,
            },
        )
        .await
    {
        Ok(card) => Ok(card),
        Err(crate::models::preview_card::UploadError::Application(error)) => Err(error),
        Err(
            crate::models::preview_card::UploadError::Paperclip(_)
            | crate::models::preview_card::UploadError::Attachment(_),
        ) => Ok(card),
    }
}
