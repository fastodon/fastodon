use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, NaiveDate, SecondsFormat, Timelike, Utc};
use serde_json::{json, Map, Value};

pub use crate::app::presenters::domain_block_preview_presenter::DomainBlockPreview;
pub use crate::app::presenters::filter_result_presenter::FilterResult;
pub use crate::app::presenters::language_presenter::Language;
pub use crate::models::context::Context;
pub use crate::models::search::Search;

use crate::app::lib::activitypub::tag_manager::{AccountRef, StatusRef, Target};
use crate::app::lib::interaction_policy::POLICY_FLAGS;
use crate::app::serializers::ap_serializer::{opt, Assoc, Ctx, Doc};
use crate::vendor::sanitize::{sanitize_fragment, sanitize_oembed_fragment};

pub type RestTime = DateTime<Utc>;

#[derive(Debug, Clone)]
pub enum TermsEffectiveDate {
    EffectiveDate(NaiveDate),
    PublishedAt(RestTime),
}

impl TermsEffectiveDate {
    fn iso8601(&self) -> String {
        match self {
            Self::EffectiveDate(date) => date.to_string(),
            Self::PublishedAt(time) => iso_time(time),
        }
    }
}

fn raw_time(value: &RestTime) -> String {
    crate::vendor::ruby_datetime::json_time(*value)
}

fn iso_time(value: &RestTime) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn raw_datetime(value: &RestTime) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, false)
}

fn opt_raw_datetime(value: &Option<RestTime>) -> Value {
    value
        .as_ref()
        .map_or(Value::Null, |time| Value::String(raw_datetime(time)))
}

fn opt_raw_time(value: &Option<RestTime>) -> Value {
    value
        .as_ref()
        .map_or(Value::Null, |time| Value::String(raw_time(time)))
}

fn opt_iso_time(value: &Option<RestTime>) -> Value {
    value
        .as_ref()
        .map_or(Value::Null, |time| Value::String(iso_time(time)))
}

fn opt_date(value: &Option<NaiveDate>) -> Value {
    value
        .as_ref()
        .map_or(Value::Null, |date| Value::String(date.to_string()))
}

#[derive(Debug, Clone, Default)]
pub struct Relationship {
    pub account_id: String,
    pub following: Option<FollowFlags>,
    pub requested: Option<FollowFlags>,
    pub followed_by: Option<Value>,
    pub blocking: Option<Value>,
    pub blocked_by: Option<Value>,
    pub muting: Option<MuteFlags>,
    pub requested_by: Option<Value>,
    pub domain_blocking: Option<Value>,
    pub endorsed: Option<Value>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FollowFlags {
    pub reblogs: Option<bool>,
    pub notify: Option<bool>,
    pub languages: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct MuteFlags {
    pub notifications: Option<bool>,
    pub expires_at: Option<RestTime>,
}

fn truthy(value: Option<&Value>) -> bool {
    value.is_some_and(crate::vendor::ruby_json::truthy)
}

fn or_false(value: &Option<Value>) -> Value {
    match value {
        Some(inner) if truthy(Some(inner)) => inner.clone(),
        _ => Value::Bool(false),
    }
}

impl Relationship {
    fn follow_flag(&self, pick: impl Fn(&FollowFlags) -> Option<bool>) -> bool {
        self.following
            .as_ref()
            .and_then(&pick)
            .filter(|flag| *flag)
            .or_else(|| self.requested.as_ref().and_then(&pick).filter(|flag| *flag))
            .unwrap_or(false)
    }

    fn languages(&self) -> Value {
        let pick = |flags: &FollowFlags| flags.languages.as_ref().cloned();

        match self
            .following
            .as_ref()
            .and_then(pick)
            .or_else(|| self.requested.as_ref().and_then(pick))
        {
            Some(list) => json!(list),
            None => Value::Null,
        }
    }
}

pub fn relationship(record: &Relationship) -> Doc {
    Doc::new()
        .attr("id", record.account_id.clone())
        .attr("following", record.following.is_some())
        .attr("showing_reblogs", record.follow_flag(|flags| flags.reblogs))
        .attr("notifying", record.follow_flag(|flags| flags.notify))
        .attr("languages", record.languages())
        .attr("followed_by", or_false(&record.followed_by))
        .attr("blocking", or_false(&record.blocking))
        .attr("blocked_by", or_false(&record.blocked_by))
        .attr("muting", record.muting.is_some())
        .attr(
            "muting_notifications",
            record
                .muting
                .as_ref()
                .and_then(|flags| flags.notifications)
                .unwrap_or(false),
        )
        .attr(
            "muting_expires_at",
            match record
                .muting
                .as_ref()
                .and_then(|flags| flags.expires_at.as_ref())
            {
                Some(at) => Value::String(iso_time(at)),
                None => Value::Null,
            },
        )
        .attr("requested", record.requested.is_some())
        .attr("requested_by", truthy(record.requested_by.as_ref()))
        .attr("domain_blocking", or_false(&record.domain_blocking))
        .attr("endorsed", or_false(&record.endorsed))
        .attr(
            "note",
            record
                .note
                .clone()
                .filter(|note| !note.is_empty())
                .unwrap_or_default(),
        )
}

#[derive(Debug, Clone)]
pub struct Marker {
    pub last_read_id: Option<i64>,
    pub version: i64,
    pub updated_at: Option<RestTime>,
}

pub fn marker(record: &Marker) -> Doc {
    Doc::new()
        .attr(
            "last_read_id",
            record
                .last_read_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
        )
        .attr("version", record.version)
        .attr("updated_at", opt_raw_time(&record.updated_at))
}

#[derive(Debug, Clone)]
pub struct List {
    pub id: Option<i64>,
    pub title: Option<String>,
    pub replies_policy: Option<String>,
    pub exclusive: Option<bool>,
}

pub fn list(record: &List) -> Doc {
    Doc::new()
        .attr("id", record.id.map(|id| id.to_string()).unwrap_or_default())
        .attr("title", opt(&record.title))
        .attr("replies_policy", opt(&record.replies_policy))
        .attr(
            "exclusive",
            match record.exclusive {
                Some(flag) => Value::Bool(flag),
                None => Value::Null,
            },
        )
}

#[derive(Debug, Clone)]
pub struct AccountField {
    pub name: Option<String>,
    pub value: String,
    pub verified_at: Option<RestTime>,
}

pub fn account_field(record: &AccountField) -> Doc {
    Doc::new()
        .attr("name", opt(&record.name))
        .attr("value", record.value.clone())
        .attr("verified_at", opt_raw_datetime(&record.verified_at))
}

#[derive(Debug, Clone)]
pub struct AccountRole {
    pub id: i64,
    pub name: Option<String>,
    pub color: Option<String>,
}

pub fn account_role(record: &AccountRole) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("name", opt(&record.name))
        .attr("color", opt(&record.color))
}

#[derive(Debug, Clone)]
pub struct CustomEmoji {
    pub shortcode: Option<String>,
    pub url: String,
    pub static_url: String,
    pub visible_in_picker: Option<bool>,
    pub category: Option<CustomEmojiCategory>,
}

#[derive(Debug, Clone)]
pub struct CustomEmojiCategory {
    pub name: Option<String>,
    pub featured: bool,
}

pub fn custom_emoji(ctx: &Ctx, record: &CustomEmoji) -> Doc {
    let doc = Doc::new()
        .attr("shortcode", opt(&record.shortcode))
        .attr("url", ctx.full_asset_url(&record.url))
        .attr("static_url", ctx.full_asset_url(&record.static_url))
        .attr(
            "visible_in_picker",
            match record.visible_in_picker {
                Some(flag) => Value::Bool(flag),
                None => Value::Null,
            },
        );

    match &record.category {
        Some(category) => doc
            .attr("category", opt(&category.name))
            .attr("featured", category.featured),
        None => doc,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Account {
    pub id: i64,
    pub username: String,
    pub acct: String,
    pub display_name: Option<String>,
    pub locked: bool,
    pub bot: bool,
    pub discoverable: Option<bool>,
    pub indexable: Option<bool>,
    pub group: bool,
    pub created_at: RestTime,
    pub note: String,
    pub reference: AccountRef,
    pub avatar_original_url: String,
    pub avatar_static_url: String,
    pub avatar_default_url: String,
    pub avatar_description: Option<String>,
    pub header_original_url: String,
    pub header_static_url: String,
    pub header_default_url: String,
    pub header_description: Option<String>,
    pub followers_count: i64,
    pub following_count: i64,
    pub statuses_count: i64,
    pub last_status_at: Option<NaiveDate>,
    pub hide_collections: Option<bool>,
    pub show_media: Option<bool>,
    pub show_media_replies: Option<bool>,
    pub show_featured: Option<bool>,
    pub unavailable: bool,
    pub suspended: bool,
    pub invalid_handle: bool,
    pub silenced: bool,
    pub local: bool,
    pub memorial: bool,
    pub moved: bool,
    pub moved_to: Option<Box<Account>>,
    pub noindex: Option<bool>,
    pub feature_approval: Value,
    pub email_subscriptions: Option<bool>,
    pub emojis: Vec<CustomEmoji>,
    pub roles: Vec<AccountRole>,
    pub fields: Vec<AccountField>,
}

fn redacted(unavailable: bool, value: &Option<String>) -> Value {
    if unavailable {
        Value::String(String::new())
    } else {
        match value {
            Some(text) => Value::String(text.clone()),
            None => Value::Null,
        }
    }
}

pub fn account(ctx: &Ctx, record: &Account) -> Doc {
    let hidden = record.unavailable;
    let target = Target::Account(record.reference.clone());
    let account_uri = ctx.uri_for(&target);
    let account_url = ctx.uris.url_for(&target).or_else(|| account_uri.clone());
    let asset = |own: &str, default: &str| ctx.full_asset_url(if hidden { default } else { own });

    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("username", record.username.clone())
        .attr("acct", record.acct.clone())
        .attr("display_name", redacted(hidden, &record.display_name))
        .attr("locked", !hidden && record.locked)
        .attr("bot", !hidden && record.bot)
        .attr(
            "discoverable",
            if hidden {
                Value::Bool(false)
            } else {
                opt_bool(record.discoverable)
            },
        )
        .attr("indexable", !hidden && record.indexable.unwrap_or(false))
        .attr("group", record.group)
        .attr(
            "created_at",
            raw_time(
                &record
                    .created_at
                    .with_hour(0)
                    .unwrap()
                    .with_minute(0)
                    .unwrap()
                    .with_second(0)
                    .unwrap()
                    .with_nanosecond(0)
                    .unwrap(),
            ),
        )
        .attr(
            "note",
            if hidden {
                String::new()
            } else {
                record.note.clone()
            },
        )
        .attr("url", opt(&account_url))
        .attr("uri", opt(&account_uri))
        .attr(
            "avatar",
            asset(&record.avatar_original_url, &record.avatar_default_url),
        )
        .attr(
            "avatar_static",
            asset(&record.avatar_static_url, &record.avatar_default_url),
        )
        .attr(
            "avatar_description",
            redacted(hidden, &record.avatar_description),
        )
        .attr(
            "header",
            asset(&record.header_original_url, &record.header_default_url),
        )
        .attr(
            "header_static",
            asset(&record.header_static_url, &record.header_default_url),
        )
        .attr(
            "header_description",
            redacted(hidden, &record.header_description),
        )
        .attr("followers_count", record.followers_count)
        .attr("following_count", record.following_count)
        .attr("statuses_count", record.statuses_count)
        .attr("last_status_at", opt_date(&record.last_status_at))
        .attr("hide_collections", opt_bool(record.hide_collections))
        .attr("show_media", opt_bool(record.show_media))
        .attr("show_media_replies", opt_bool(record.show_media_replies))
        .attr("show_featured", opt_bool(record.show_featured));

    if record.suspended {
        doc = doc.attr("suspended", record.unavailable);
    }
    if record.invalid_handle {
        doc = doc.attr("invalid_handle", true);
    }
    if record.silenced {
        doc = doc.attr("limited", true);
    }
    if record.local {
        doc = doc.attr("noindex", opt_bool(record.noindex));
    }
    if record.memorial {
        doc = doc.attr("memorial", true);
    }
    doc = doc.attr("feature_approval", record.feature_approval.clone());
    if let Some(enabled) = record.email_subscriptions {
        doc = doc.attr("email_subscriptions", enabled);
    }

    if record.moved {
        let nested = if hidden {
            None
        } else {
            record.moved_to.as_ref().map(|inner| {
                account(
                    ctx,
                    &Account {
                        moved: false,
                        ..(**inner).clone()
                    },
                )
            })
        };
        doc = doc.one_or_null("moved", nested);
    }

    let empty_emojis = Vec::new();
    let empty_fields = Vec::new();

    doc = doc.many(
        "emojis",
        if hidden {
            &empty_emojis
        } else {
            &record.emojis
        }
        .iter()
        .map(|emoji| Assoc::One(Box::new(custom_emoji(ctx, emoji))))
        .collect(),
    );

    if record.local {
        doc = doc.many(
            "roles",
            if hidden {
                Vec::new()
            } else {
                record.roles.clone()
            }
            .iter()
            .map(|role| Assoc::One(Box::new(account_role(role))))
            .collect(),
        );
    }

    doc.many(
        "fields",
        if hidden {
            &empty_fields
        } else {
            &record.fields
        }
        .iter()
        .map(|field| Assoc::One(Box::new(account_field(field))))
        .collect(),
    )
}

fn opt_bool(value: Option<bool>) -> Value {
    match value {
        Some(flag) => Value::Bool(flag),
        None => Value::Null,
    }
}

pub const PINNABLE_VISIBILITIES: [&str; 3] = ["public", "unlisted", "private"];

#[derive(Debug, Clone, Default)]
pub struct ViewerFlags {
    pub favourited: bool,
    pub reblogged: bool,
    pub muted: bool,
    pub bookmarked: bool,
    pub pinned: bool,
    pub filtered: Vec<Doc>,
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub id: i64,
    pub created_at: RestTime,
    pub in_reply_to_id: Option<i64>,
    pub in_reply_to_account_id: Option<i64>,
    pub sensitive: bool,
    pub account_sensitized: bool,
    pub spoiler_text: Option<String>,
    pub visibility: String,
    pub limited_visibility: bool,
    pub language: Option<String>,
    pub reference: StatusRef,
    pub replies_count: i64,
    pub untrusted_reblogs_count: Option<i64>,
    pub presenter_reblogs_count: Option<i64>,
    pub reblogs_count: i64,
    pub untrusted_favourites_count: Option<i64>,
    pub presenter_favourites_count: Option<i64>,
    pub favourites_count: i64,
    pub presenter_quotes_count: Option<i64>,
    pub quotes_count: i64,
    pub edited_at: Option<RestTime>,
    pub viewer: Option<ViewerFlags>,
    pub viewer_is_author: bool,
    pub is_reblog: bool,
    pub source_requested: bool,
    pub content: String,
    pub text: Option<String>,
    pub reblog: Option<Doc>,
    pub show_application: bool,
    pub application: Option<Doc>,
    pub account: Doc,
    pub media_attachments: Vec<Doc>,
    pub mentions: Vec<Doc>,
    pub tags: Vec<Doc>,
    pub emojis: Vec<CustomEmoji>,
    pub tagged_collections: Vec<Doc>,
    pub quote: Option<Doc>,
    pub card: Option<Doc>,
    pub poll: Option<Doc>,
    pub quote_approval: Value,
}

impl Status {
    fn is_pinnable(&self) -> bool {
        self.viewer.is_some()
            && self.viewer_is_author
            && !self.is_reblog
            && PINNABLE_VISIBILITIES.contains(&self.visibility.as_str())
    }

    fn count(untrusted: Option<i64>, presenter: Option<i64>, column: i64) -> i64 {
        untrusted.or(presenter).unwrap_or(column)
    }
}

#[derive(Debug, Clone)]
pub struct Mention {
    pub account_id: i64,
    pub username: Option<String>,
    pub account: AccountRef,
    pub acct: String,
}

pub fn mention(ctx: &Ctx, record: &Mention) -> Doc {
    Doc::new()
        .attr("id", record.account_id.to_string())
        .attr("username", opt(&record.username))
        .attr(
            "url",
            opt(&ctx.uris.url_for(&Target::Account(record.account.clone()))),
        )
        .attr("acct", record.acct.clone())
}

#[derive(Debug, Clone)]
pub struct Tag {
    pub name: Option<String>,
}

pub fn tag(ctx: &Ctx, record: &Tag) -> Doc {
    Doc::new().attr("name", opt(&record.name)).attr(
        "url",
        ctx.routes
            .tag_url(record.name.as_deref().unwrap_or_default()),
    )
}

#[derive(Debug, Clone)]
pub struct Application {
    pub name: Option<String>,
    pub website: Option<String>,
}

pub fn application(record: &Application) -> Doc {
    let website = record.website.as_ref().filter(|site| !is_blank(site));

    Doc::new()
        .attr("name", opt(&record.name))
        .attr("website", opt(&website.cloned()))
}

pub fn status(ctx: &Ctx, record: &Status) -> Doc {
    let status_target = Target::Status(record.reference.clone());
    let sensitive = if record.viewer.is_some() && record.viewer_is_author {
        record.sensitive
    } else {
        record.account_sensitized || record.sensitive
    };

    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("created_at", raw_time(&record.created_at))
        .attr(
            "in_reply_to_id",
            match record.in_reply_to_id {
                Some(id) => Value::String(id.to_string()),
                None => Value::Null,
            },
        )
        .attr(
            "in_reply_to_account_id",
            match record.in_reply_to_account_id {
                Some(id) => Value::String(id.to_string()),
                None => Value::Null,
            },
        )
        .attr("sensitive", sensitive)
        .attr("spoiler_text", opt(&record.spoiler_text))
        .attr(
            "visibility",
            if record.limited_visibility {
                "private".to_owned()
            } else {
                record.visibility.clone()
            },
        )
        .attr("language", opt(&record.language))
        .attr("uri", opt(&ctx.uri_for(&status_target)))
        .attr("url", opt(&ctx.uris.url_for(&status_target)))
        .attr("replies_count", record.replies_count)
        .attr(
            "reblogs_count",
            Status::count(
                record.untrusted_reblogs_count,
                record.presenter_reblogs_count,
                record.reblogs_count,
            ),
        )
        .attr(
            "favourites_count",
            Status::count(
                record.untrusted_favourites_count,
                record.presenter_favourites_count,
                record.favourites_count,
            ),
        )
        .attr(
            "quotes_count",
            record.presenter_quotes_count.unwrap_or(record.quotes_count),
        )
        .attr("edited_at", opt_raw_time(&record.edited_at));

    if let Some(viewer) = &record.viewer {
        doc = doc
            .attr("favourited", viewer.favourited)
            .attr("reblogged", viewer.reblogged)
            .attr("muted", viewer.muted)
            .attr("bookmarked", viewer.bookmarked);
    }
    if record.is_pinnable() {
        doc = doc.attr(
            "pinned",
            record.viewer.as_ref().is_some_and(|viewer| viewer.pinned),
        );
    }

    doc = if record.source_requested {
        doc.attr("text", opt(&record.text))
    } else {
        doc.attr("content", record.content.clone())
    };

    if let Some(viewer) = &record.viewer {
        doc = doc.many(
            "filtered",
            viewer
                .filtered
                .iter()
                .map(|filter| Assoc::One(Box::new(filter.clone())))
                .collect(),
        );
    }

    doc = doc.one_or_null("reblog", record.reblog.clone());

    if record.show_application {
        doc = doc.one_or_null("application", record.application.clone());
    }

    doc.one("account", record.account.clone())
        .many(
            "media_attachments",
            record
                .media_attachments
                .iter()
                .map(|media| Assoc::One(Box::new(media.clone())))
                .collect(),
        )
        .many(
            "mentions",
            record
                .mentions
                .iter()
                .map(|item| Assoc::One(Box::new(item.clone())))
                .collect(),
        )
        .many(
            "tags",
            record
                .tags
                .iter()
                .map(|item| Assoc::One(Box::new(item.clone())))
                .collect(),
        )
        .many(
            "emojis",
            record
                .emojis
                .iter()
                .map(|emoji| Assoc::One(Box::new(custom_emoji(ctx, emoji))))
                .collect(),
        )
        .many(
            "tagged_collections",
            record
                .tagged_collections
                .iter()
                .map(|item| Assoc::One(Box::new(item.clone())))
                .collect(),
        )
        .one_or_null("quote", record.quote.clone())
        .one_or_null("card", record.card.clone())
        .one_or_null("poll", record.poll.clone())
        .raw("quote_approval", record.quote_approval.clone())
}

#[derive(Debug, Clone)]
pub struct PollOption {
    pub title: Option<String>,
    pub votes_count: Option<i64>,
}

pub fn poll_option(record: &PollOption) -> Doc {
    Doc::new().attr("title", opt(&record.title)).attr(
        "votes_count",
        match record.votes_count {
            Some(count) => Value::from(count),
            None => Value::Null,
        },
    )
}

#[derive(Debug, Clone, Default)]
pub struct PollViewer {
    pub voted: bool,
    pub own_votes: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Poll {
    pub id: i64,
    pub expires_at: Option<RestTime>,
    pub expired: bool,
    pub multiple: bool,
    pub votes_count: i64,
    pub voters_count: Option<i64>,
    pub options: Vec<PollOption>,
    pub emojis: Vec<CustomEmoji>,
    pub viewer: Option<PollViewer>,
}

pub fn poll(ctx: &Ctx, record: &Poll) -> Doc {
    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("expires_at", opt_raw_time(&record.expires_at))
        .attr("expired", record.expired)
        .attr("multiple", record.multiple)
        .attr("votes_count", record.votes_count)
        .attr(
            "voters_count",
            match record.voters_count {
                Some(count) => Value::from(count),
                None => Value::Null,
            },
        );

    if let Some(viewer) = &record.viewer {
        doc = doc
            .attr("voted", viewer.voted)
            .attr("own_votes", Value::from(viewer.own_votes.clone()));
    }

    doc.many(
        "options",
        record
            .options
            .iter()
            .map(|option| Assoc::One(Box::new(poll_option(option))))
            .collect(),
    )
    .many(
        "emojis",
        record
            .emojis
            .iter()
            .map(|emoji| Assoc::One(Box::new(custom_emoji(ctx, emoji))))
            .collect(),
    )
}

#[derive(Debug, Clone)]
pub struct FilterKeyword {
    pub id: i64,
    pub keyword: Option<String>,
    pub whole_word: bool,
}

pub fn filter_keyword(record: &FilterKeyword) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("keyword", opt(&record.keyword))
        .attr("whole_word", record.whole_word)
}

#[derive(Debug, Clone)]
pub struct FilterStatus {
    pub id: i64,
    pub status_id: i64,
}

pub fn filter_status(record: &FilterStatus) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("status_id", record.status_id.to_string())
}

#[derive(Debug, Clone)]
pub struct Filter {
    pub id: i64,
    pub title: Option<String>,
    pub context: Vec<String>,
    pub expires_at: Option<RestTime>,
    pub filter_action: Option<String>,
    pub rules: Option<FilterRules>,
}

#[derive(Debug, Clone, Default)]
pub struct FilterRules {
    pub keywords: Vec<FilterKeyword>,
    pub statuses: Vec<FilterStatus>,
}

pub fn filter(record: &Filter) -> Doc {
    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("title", opt(&record.title))
        .attr("context", Value::from(record.context.clone()))
        .attr("expires_at", opt_raw_time(&record.expires_at))
        .attr("filter_action", opt(&record.filter_action));

    if let Some(rules) = &record.rules {
        doc = doc
            .many(
                "keywords",
                rules
                    .keywords
                    .iter()
                    .map(|keyword| Assoc::One(Box::new(filter_keyword(keyword))))
                    .collect(),
            )
            .many(
                "statuses",
                rules
                    .statuses
                    .iter()
                    .map(|status| Assoc::One(Box::new(filter_status(status))))
                    .collect(),
            );
    }

    doc
}

fn string_list(list: &Option<Vec<String>>) -> Value {
    match list {
        Some(items) => Value::from(items.clone()),
        None => Value::Null,
    }
}

pub fn filter_result(record: &FilterResult) -> Doc {
    Doc::new()
        .one("filter", record.filter.clone())
        .raw("keyword_matches", string_list(&record.keyword_matches))
        .raw("status_matches", string_list(&record.status_matches))
}

#[derive(Debug, Clone, Default)]
pub struct MediaAttachment {
    pub id: i64,
    pub kind: Option<String>,
    pub not_processed: bool,
    pub needs_redownload: bool,
    /// `MediaAttachment#on_hold?`: discarded, or the uploader is suspended.
    pub on_hold: bool,
    pub file_url_original: String,
    pub thumbnail_present: bool,
    pub thumbnail_url_original: String,
    pub file_has_small_style: bool,
    pub file_url_small: String,
    pub remote_url: Option<String>,
    pub thumbnail_remote_url: Option<String>,
    pub local: bool,
    pub shortcode: Option<String>,
    pub meta: Value,
    pub description: Option<String>,
    pub blurhash: Option<String>,
}

fn presence(value: &Option<String>) -> Value {
    crate::vendor::ruby_string::presence(value.as_deref()).map_or(Value::Null, Value::from)
}

pub fn media_attachment(ctx: &Ctx, record: &MediaAttachment) -> Doc {
    let url = if record.not_processed {
        Value::Null
    } else if record.needs_redownload || record.on_hold {
        Value::String(ctx.routes.media_proxy_variant_url(record.id, "original"))
    } else {
        Value::String(ctx.full_asset_url(&record.file_url_original))
    };

    let preview_url = if record.needs_redownload || record.on_hold {
        Value::String(ctx.routes.media_proxy_variant_url(record.id, "small"))
    } else if record.thumbnail_present {
        Value::String(ctx.full_asset_url(&record.thumbnail_url_original))
    } else if record.file_has_small_style {
        Value::String(ctx.full_asset_url(&record.file_url_small))
    } else {
        Value::Null
    };

    let text_url = if record.local && presence(&record.shortcode) != Value::Null {
        Value::String(
            ctx.routes
                .medium_url(record.shortcode.as_deref().unwrap_or_default()),
        )
    } else {
        Value::Null
    };

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("type", opt(&record.kind))
        .attr("url", url)
        .attr("preview_url", preview_url)
        .attr("remote_url", presence(&record.remote_url))
        .attr("preview_remote_url", presence(&record.thumbnail_remote_url))
        .attr("text_url", text_url)
        .attr("meta", record.meta.clone())
        .attr("description", opt(&record.description))
        .attr("blurhash", opt(&record.blurhash))
}

#[derive(Debug, Clone)]
pub struct Role {
    pub id: i64,
    pub name: Option<String>,
    pub permissions: String,
    pub color: Option<String>,
    pub highlighted: bool,
    pub collection_limit: i64,
}

pub fn role(record: &Role) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("name", opt(&record.name))
        .attr("permissions", record.permissions.clone())
        .attr("color", opt(&record.color))
        .attr("highlighted", record.highlighted)
        .attr("collection_limit", record.collection_limit)
}

#[derive(Debug, Clone)]
pub struct RuleTranslation {
    pub language: String,
    pub text: Option<String>,
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: i64,
    pub text: Option<String>,
    pub hint: Option<String>,
    pub translations: Vec<RuleTranslation>,
}

pub fn rule(record: &Rule) -> Doc {
    let mut translations = Map::new();
    for translation in &record.translations {
        translations.insert(
            translation.language.clone(),
            json!({
                "text": opt(&translation.text),
                "hint": opt(&translation.hint),
            }),
        );
    }

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("text", opt(&record.text))
        .attr("hint", opt(&record.hint))
        .attr("translations", Value::Object(translations))
}

#[derive(Debug, Clone)]
pub struct Instance {
    pub domain: Value,
    pub title: Value,
    pub version: Value,
    pub source_url: Value,
    pub description: Value,
    pub usage: Value,
    pub thumbnail: Value,
    pub icon: Value,
    pub languages: Value,
    pub configuration: Value,
    pub registrations: Value,
    pub api_versions: Value,
    pub wrapstodon: Value,
    pub contact_email: Value,
    pub contact_account: Option<Doc>,
    pub rules: Vec<Doc>,
}

pub fn instance(record: &Instance) -> Doc {
    let contact = Doc::new()
        .attr("email", record.contact_email.clone())
        .one_or_null("account", record.contact_account.clone());

    Doc::new()
        .attr("domain", record.domain.clone())
        .attr("title", record.title.clone())
        .attr("version", record.version.clone())
        .attr("source_url", record.source_url.clone())
        .attr("description", record.description.clone())
        .attr("usage", record.usage.clone())
        .attr("thumbnail", record.thumbnail.clone())
        .attr("icon", record.icon.clone())
        .attr("languages", record.languages.clone())
        .attr("configuration", record.configuration.clone())
        .attr("registrations", record.registrations.clone())
        .attr("api_versions", record.api_versions.clone())
        .attr("wrapstodon", record.wrapstodon.clone())
        .one("contact", contact)
        .many(
            "rules",
            record
                .rules
                .iter()
                .cloned()
                .map(|doc| Assoc::One(Box::new(doc)))
                .collect(),
        )
}

#[derive(Debug, Clone)]
pub struct V1Instance {
    pub domain: Value,
    pub title: Value,
    pub description: Value,
    pub site_description: Value,
    pub contact_email: Value,
    pub version: Value,
    pub urls: Value,
    pub stats: Value,
    pub thumbnail: Value,
    pub languages: Value,
    pub registrations: Value,
    pub approval_required: Value,
    pub invites_enabled: Value,
    pub configuration: Value,
    pub contact_account: Option<Doc>,
    pub rules: Vec<Doc>,
}

pub fn v1_instance(record: &V1Instance) -> Doc {
    Doc::new()
        .attr("uri", record.domain.clone())
        .attr("title", record.title.clone())
        .attr("short_description", record.description.clone())
        .attr("description", record.site_description.clone())
        .attr("email", record.contact_email.clone())
        .attr("version", record.version.clone())
        .attr("urls", record.urls.clone())
        .attr("stats", record.stats.clone())
        .attr("thumbnail", record.thumbnail.clone())
        .attr("languages", record.languages.clone())
        .attr("registrations", record.registrations.clone())
        .attr("approval_required", record.approval_required.clone())
        .attr("invites_enabled", record.invites_enabled.clone())
        .attr("configuration", record.configuration.clone())
        .one_or_null("contact_account", record.contact_account.clone())
        .many(
            "rules",
            record
                .rules
                .iter()
                .cloned()
                .map(|doc| Assoc::One(Box::new(doc)))
                .collect(),
        )
}

#[derive(Debug, Clone)]
pub struct StatusSource {
    pub id: i64,
    pub text: Option<String>,
    pub spoiler_text: Option<String>,
}

pub fn status_source(record: &StatusSource) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("text", opt(&record.text))
        .attr("spoiler_text", opt(&record.spoiler_text))
}

#[derive(Debug, Clone, Default)]
pub struct TagViewer {
    pub following: bool,
    pub featuring: bool,
}

impl TagViewer {
    /// `current_user`'s `following` and `featuring` of tag `tag_id`, when signed in.
    pub async fn load(
        pool: &sqlx::PgPool,
        tag_id: i64,
        account_id: Option<i64>,
    ) -> crate::error::AppResult<Option<Self>> {
        let Some(account_id) = account_id else {
            return Ok(None);
        };
        let exists = |table: &'static str| {
            sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE tag_id=$1 AND account_id=$2)"
            )))
            .bind(tag_id)
            .bind(account_id)
            .fetch_one(pool)
        };
        Ok(Some(Self {
            following: exists("tag_follows").await?,
            featuring: exists("featured_tags").await?,
        }))
    }
}

#[derive(Debug, Clone)]
pub struct FullTag {
    /// `None` for a `Tag.new` never saved, whose `id.to_s` is empty.
    pub id: Option<i64>,
    pub display_name: Option<String>,
    pub name: String,
    pub history: Value,
    pub viewer: Option<TagViewer>,
}

pub fn full_tag(ctx: &Ctx, record: &FullTag) -> Doc {
    let mut doc = Doc::new()
        .attr("id", record.id.map(|id| id.to_string()).unwrap_or_default())
        .attr("name", opt(&record.display_name))
        .attr("url", ctx.routes.tag_url(&record.name))
        .attr("history", record.history.clone());

    if let Some(viewer) = &record.viewer {
        doc = doc
            .attr("following", viewer.following)
            .attr("featuring", viewer.featuring);
    }

    doc
}

#[derive(Debug, Clone)]
pub struct FeaturedTag {
    pub id: i64,
    pub name: Option<String>,
    pub account_username: String,
    pub tag_name: String,
    pub statuses_count: i64,
    pub last_status_at: Option<NaiveDate>,
}

pub fn featured_tag(ctx: &Ctx, record: &FeaturedTag) -> Doc {
    let url = ctx
        .routes
        .account_with_domain_path_url(
            &record.account_username,
            &format!("tagged/{}", record.tag_name),
        )
        .unwrap_or_default();

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("name", opt(&record.name))
        .attr("url", url)
        .attr("statuses_count", record.statuses_count.to_string())
        .attr("last_status_at", opt_date(&record.last_status_at))
}

#[derive(Debug, Clone)]
pub struct ReactionEmoji {
    pub url: String,
    pub static_url: String,
}

#[derive(Debug, Clone)]
pub struct Reaction {
    pub name: Option<String>,
    pub count: i64,
    pub me: Option<bool>,
    pub custom_emoji: Option<ReactionEmoji>,
}

pub fn reaction(ctx: &Ctx, record: &Reaction) -> Doc {
    let mut doc = Doc::new()
        .attr("name", opt(&record.name))
        .attr("count", record.count);

    if let Some(me) = record.me {
        doc = doc.attr("me", me);
    }
    if let Some(emoji) = &record.custom_emoji {
        doc = doc
            .attr("url", ctx.full_asset_url(&emoji.url))
            .attr("static_url", ctx.full_asset_url(&emoji.static_url));
    }

    doc
}

#[derive(Debug, Clone)]
pub struct DomainBlock {
    pub domain: String,
    pub digest: String,
    pub severity: String,
    pub comment: Option<String>,
}

pub fn domain_block(record: &DomainBlock) -> Doc {
    Doc::new()
        .attr("domain", record.domain.clone())
        .attr("digest", record.digest.clone())
        .attr("severity", record.severity.clone())
        .attr("comment", opt(&record.comment))
}

#[derive(Debug, Clone)]
pub struct Appeal {
    pub text: Option<String>,
    pub state: String,
}

pub fn appeal(record: &Appeal) -> Doc {
    Doc::new()
        .attr("text", opt(&record.text))
        .attr("state", record.state.clone())
}

#[derive(Debug, Clone)]
pub struct AccountWarning {
    pub id: i64,
    pub action: Option<String>,
    pub text: Option<String>,
    pub status_ids: Option<Vec<String>>,
    pub created_at: RestTime,
    pub target_account: Option<Doc>,
    pub appeal: Option<Doc>,
}

pub fn account_warning(record: &AccountWarning) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("action", opt(&record.action))
        .attr("text", opt(&record.text))
        .attr("status_ids", string_list(&record.status_ids))
        .attr("created_at", raw_time(&record.created_at))
        .one_or_null("target_account", record.target_account.clone())
        .one_or_null("appeal", record.appeal.clone())
}

pub fn language(record: &Language) -> Doc {
    Doc::new()
        .attr("code", opt(&record.code))
        .attr("name", opt(&record.name))
}

pub fn domain_block_preview(record: &DomainBlockPreview) -> Doc {
    Doc::new()
        .attr("following_count", record.following_count)
        .attr("followers_count", record.followers_count)
}

#[derive(Debug, Clone)]
pub struct SeveranceEvent {
    pub id: i64,
    pub kind: Option<String>,
    pub purged: bool,
    pub target_name: Option<String>,
    pub followers_count: i64,
    pub following_count: i64,
    pub created_at: RestTime,
}

pub fn severance_event(record: &SeveranceEvent) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("type", opt(&record.kind))
        .attr("purged", record.purged)
        .attr("target_name", opt(&record.target_name))
        .attr("followers_count", record.followers_count)
        .attr("following_count", record.following_count)
        .attr("created_at", raw_time(&record.created_at))
}

#[derive(Debug, Clone)]
pub struct FamiliarFollowers {
    pub id: i64,
    pub accounts: Vec<Doc>,
}

pub fn familiar_followers(record: &FamiliarFollowers) -> Doc {
    Doc::new().attr("id", record.id.to_string()).many(
        "accounts",
        record
            .accounts
            .iter()
            .map(|account| Assoc::One(Box::new(account.clone())))
            .collect(),
    )
}

pub fn partial_account(ctx: &Ctx, record: &Account) -> Doc {
    let hidden = record.unavailable;
    let target = Target::Account(record.reference.clone());
    let account_url = ctx.uris.url_for(&target).or_else(|| ctx.uri_for(&target));
    let asset = |own: &str| {
        ctx.full_asset_url(if hidden {
            &record.avatar_default_url
        } else {
            own
        })
    };

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("acct", record.acct.clone())
        .attr("locked", !hidden && record.locked)
        .attr("bot", !hidden && record.bot)
        .attr("url", opt(&account_url))
        .attr("avatar", asset(&record.avatar_original_url))
        .attr("avatar_static", asset(&record.avatar_static_url))
        .attr(
            "avatar_description",
            redacted(hidden, &record.avatar_description),
        )
}

pub fn muted_account(ctx: &Ctx, record: &Account, mute_expires_at: Option<String>) -> Doc {
    account(ctx, record).attr("mute_expires_at", opt(&mute_expires_at))
}

#[derive(Debug, Clone)]
pub struct NotificationPolicy {
    pub for_not_following: Option<String>,
    pub for_not_followers: Option<String>,
    pub for_new_accounts: Option<String>,
    pub for_private_mentions: Option<String>,
    pub for_limited_accounts: Option<String>,
    pub for_bots: Option<String>,
    pub pending_requests_count: i64,
    pub pending_notifications_count: i64,
}

pub fn notification_policy(record: &NotificationPolicy) -> Doc {
    Doc::new()
        .attr("for_not_following", opt(&record.for_not_following))
        .attr("for_not_followers", opt(&record.for_not_followers))
        .attr("for_new_accounts", opt(&record.for_new_accounts))
        .attr("for_private_mentions", opt(&record.for_private_mentions))
        .attr("for_limited_accounts", opt(&record.for_limited_accounts))
        .attr("for_bots", opt(&record.for_bots))
        .attr(
            "summary",
            json!({
                "pending_requests_count": record.pending_requests_count,
                "pending_notifications_count": record.pending_notifications_count,
            }),
        )
}

fn cast_alert(value: &Value) -> Value {
    const FALSE_VALUES: [&str; 7] = ["0", "f", "F", "false", "FALSE", "off", "OFF"];
    match value {
        Value::Null => Value::Null,
        Value::Bool(flag) => Value::Bool(*flag),
        Value::String(text) if text.is_empty() => Value::Null,
        Value::String(text) => Value::Bool(!FALSE_VALUES.contains(&text.as_str())),
        Value::Number(number) => Value::Bool(number.as_i64() != Some(0)),
        _ => Value::Bool(true),
    }
}

#[derive(Debug, Clone)]
pub struct WebPushSubscription {
    pub id: i64,
    pub endpoint: Option<String>,
    pub standard: bool,
    pub alerts: Value,
    pub server_key: String,
    pub policy: Option<String>,
}

pub fn web_push_subscription(record: &WebPushSubscription) -> Doc {
    let alerts = match &record.alerts {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, value) in map {
                out.insert(key.clone(), cast_alert(value));
            }
            Value::Object(out)
        }
        _ => Value::Object(Map::new()),
    };

    Doc::new()
        .attr("id", record.id)
        .attr("endpoint", opt(&record.endpoint))
        .attr("standard", record.standard)
        .attr("alerts", alerts)
        .attr("server_key", record.server_key.clone())
        .attr(
            "policy",
            Value::String(record.policy.clone().unwrap_or_else(|| "all".to_owned())),
        )
}

#[derive(Debug, Clone)]
pub struct OauthApplication {
    pub id: i64,
    pub name: Option<String>,
    pub website: Option<String>,
    pub scopes: Vec<String>,
    pub redirect_uris: Vec<String>,
    pub redirect_uri: Option<String>,
}

pub fn oauth_application(record: &OauthApplication) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("name", opt(&record.name))
        .attr("website", presence(&record.website))
        .attr("scopes", Value::from(record.scopes.clone()))
        .attr("redirect_uris", Value::from(record.redirect_uris.clone()))
        .attr("redirect_uri", opt(&record.redirect_uri))
}

fn legacy_source(source: &str) -> Option<&'static str> {
    match source {
        "featured" => Some("staff"),
        "most_followed" | "most_interactions" => Some("global"),
        "similar_to_recently_followed" | "friends_of_friends" => Some("past_interactions"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Suggestion {
    pub sources: Vec<String>,
    pub account: Doc,
}

pub fn suggestion(record: &Suggestion) -> Doc {
    let source = record
        .sources
        .first()
        .and_then(|first| legacy_source(first))
        .map(|mapped| Value::String(mapped.to_owned()))
        .unwrap_or(Value::Null);

    Doc::new()
        .attr("source", source)
        .attr("sources", Value::from(record.sources.clone()))
        .one("account", record.account.clone())
}

#[derive(Debug, Clone)]
pub struct ExtendedDescription {
    pub updated_at: Option<RestTime>,
    pub text: Option<String>,
    pub content: String,
}

pub fn extended_description(record: &ExtendedDescription) -> Doc {
    let present = record.text.as_ref().is_some_and(|text| !is_blank(text));
    let content = if present {
        record.content.clone()
    } else {
        String::new()
    };

    Doc::new()
        .attr("updated_at", opt_iso_time(&record.updated_at))
        .attr("content", content)
}

#[derive(Debug, Clone)]
pub struct PrivacyPolicy {
    pub updated_at: RestTime,
    pub content: String,
}

pub fn privacy_policy(record: &PrivacyPolicy) -> Doc {
    Doc::new()
        .attr("updated_at", iso_time(&record.updated_at))
        .attr("content", record.content.clone())
}

#[derive(Debug, Clone)]
pub struct TermsOfService {
    pub effective_date: TermsEffectiveDate,
    pub effective: bool,
    pub content: String,
    pub succeeded_by: Option<NaiveDate>,
}

pub fn terms_of_service(record: &TermsOfService) -> Doc {
    Doc::new()
        .attr("effective_date", record.effective_date.iso8601())
        .attr("effective", record.effective)
        .attr("content", record.content.clone())
        .attr("succeeded_by", opt_date(&record.succeeded_by))
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub id: i64,
    pub unread: bool,
    pub accounts: Vec<Doc>,
    pub last_status: Option<Doc>,
}

pub fn conversation(record: &Conversation) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("unread", record.unread)
        .many(
            "accounts",
            record
                .accounts
                .iter()
                .map(|account| Assoc::One(Box::new(account.clone())))
                .collect(),
        )
        .one_or_null("last_status", record.last_status.clone())
}

#[derive(Debug, Clone)]
pub struct NotificationRequest {
    pub id: i64,
    pub created_at: RestTime,
    pub updated_at: RestTime,
    pub notifications_count: i64,
    pub account: Option<Doc>,
    pub last_status: Option<Doc>,
}

pub fn notification_request(record: &NotificationRequest) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("created_at", raw_time(&record.created_at))
        .attr("updated_at", raw_time(&record.updated_at))
        .attr(
            "notifications_count",
            record.notifications_count.to_string(),
        )
        .one_or_null("account", record.account.clone())
        .one_or_null("last_status", record.last_status.clone())
}

pub fn context(record: &Context<Doc>) -> Doc {
    Doc::new()
        .many(
            "ancestors",
            record
                .ancestors
                .iter()
                .map(|status| Assoc::One(Box::new(status.clone())))
                .collect(),
        )
        .many(
            "descendants",
            record
                .descendants
                .iter()
                .map(|status| Assoc::One(Box::new(status.clone())))
                .collect(),
        )
}

#[derive(Debug, Clone)]
pub struct CollectionItem {
    pub id: i64,
    pub state: Option<String>,
    pub created_at: RestTime,
    pub account_id: Option<i64>,
    pub accepted_or_pending: bool,
}

pub fn collection_item(record: &CollectionItem) -> Doc {
    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("state", opt(&record.state))
        .attr("created_at", raw_time(&record.created_at));

    if record.accepted_or_pending {
        doc = doc.attr(
            "account_id",
            record
                .account_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
        );
    }

    doc
}

#[derive(Debug, Clone)]
pub struct Report {
    pub id: i64,
    pub action_taken: bool,
    pub action_taken_at: Option<RestTime>,
    pub category: Option<String>,
    pub comment: Option<String>,
    pub forwarded: Option<bool>,
    pub created_at: RestTime,
    pub status_ids: Option<Vec<String>>,
    pub rule_ids: Option<Vec<String>>,
    pub collection_ids: Vec<String>,
    pub target_account: Option<Doc>,
}

pub fn report(record: &Report) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("action_taken", record.action_taken)
        .attr("action_taken_at", opt_raw_time(&record.action_taken_at))
        .attr("category", opt(&record.category))
        .attr("comment", opt(&record.comment))
        .attr("forwarded", opt_bool(record.forwarded))
        .attr("created_at", raw_time(&record.created_at))
        .attr("status_ids", string_list(&record.status_ids))
        .attr("rule_ids", string_list(&record.rule_ids))
        .attr("collection_ids", Value::from(record.collection_ids.clone()))
        .one_or_null("target_account", record.target_account.clone())
}

pub fn credential_application(app: &OauthApplication, uid: &str, secret: &str) -> Doc {
    oauth_application(app)
        .attr("client_id", uid.to_owned())
        .attr("client_secret", secret.to_owned())
        .attr("client_secret_expires_at", 0)
}

#[derive(Debug, Clone)]
pub struct Preferences {
    pub posting_default_privacy: Option<String>,
    pub posting_default_sensitive: bool,
    pub posting_default_language: Option<String>,
    pub posting_default_quote_policy: Option<String>,
    pub reading_default_sensitive_media: Option<String>,
    pub reading_default_sensitive_text: bool,
    pub reading_autoplay_gifs: bool,
    pub displaying_own_boosts: bool,
    pub displaying_own_posts: bool,
}

pub fn preferences(record: &Preferences) -> Doc {
    Doc::new()
        .attr(
            "posting:default:visibility",
            opt(&record.posting_default_privacy),
        )
        .attr(
            "posting:default:sensitive",
            record.posting_default_sensitive,
        )
        .attr(
            "posting:default:language",
            opt(&record.posting_default_language),
        )
        .attr(
            "posting:default:quote_policy",
            opt(&record.posting_default_quote_policy),
        )
        .attr(
            "reading:expand:media",
            opt(&record.reading_default_sensitive_media),
        )
        .attr(
            "reading:expand:spoilers",
            record.reading_default_sensitive_text,
        )
        .attr("reading:autoplay:gifs", record.reading_autoplay_gifs)
        .attr("displaying:own:boosts", record.displaying_own_boosts)
        .attr("displaying:own:posts", record.displaying_own_posts)
}

#[derive(Debug, Clone)]
pub struct ScheduledStatus {
    /// `None` for a scheduled status dropped before it was saved.
    pub id: Option<i64>,
    pub scheduled_at: Option<RestTime>,
    pub params: Value,
    pub media_attachments: Vec<Doc>,
}

fn ruby_to_s(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::String(text) => Value::String(text.clone()),
        Value::Number(number) => Value::String(number.to_string()),
        Value::Bool(flag) => Value::String(flag.to_string()),
        other => Value::String(other.to_string()),
    }
}

fn quote_approval_policy(value: Option<&Value>) -> String {
    if let Some(bitmap) = value.and_then(Value::as_i64) {
        for (key, flag) in POLICY_FLAGS {
            if bitmap & ((i64::from(flag)) << 16) != 0 {
                return (*key).to_owned();
            }
        }
    }
    "nobody".to_owned()
}

fn merged_params(params: &Value) -> Value {
    let mut map = match params {
        Value::Object(object) => object.clone(),
        _ => Map::new(),
    };
    let quoted = params
        .get("quoted_status_id")
        .map_or(Value::Null, ruby_to_s);
    map.insert("quoted_status_id".to_owned(), quoted);
    map.insert(
        "quote_approval_policy".to_owned(),
        Value::String(quote_approval_policy(params.get("quote_approval_policy"))),
    );
    Value::Object(map)
}

pub fn scheduled_status(record: &ScheduledStatus) -> Doc {
    Doc::new()
        .attr("id", record.id.map(|id| id.to_string()).unwrap_or_default())
        .attr("scheduled_at", opt_raw_time(&record.scheduled_at))
        .attr("params", merged_params(&record.params))
        .many(
            "media_attachments",
            record
                .media_attachments
                .iter()
                .map(|media| Assoc::One(Box::new(media.clone())))
                .collect(),
        )
}

#[derive(Debug, Clone)]
pub struct Translation {
    pub detected_source_language: Option<String>,
    pub language: Option<String>,
    pub provider: Option<String>,
    pub spoiler_text: String,
    pub content: String,
    pub poll: Option<TranslationPoll>,
    pub media_attachments: Vec<TranslationMedia>,
}

#[derive(Debug, Clone)]
pub struct TranslationPoll {
    pub id: String,
    pub option_titles: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TranslationMedia {
    pub id: i64,
    pub description: Option<String>,
}

pub fn translation(record: &Translation) -> Doc {
    let poll = record.poll.as_ref().map(|poll| {
        Doc::new().attr("id", poll.id.clone()).many(
            "options",
            poll.option_titles
                .iter()
                .map(|title| Assoc::One(Box::new(Doc::new().attr("title", title.clone()))))
                .collect(),
        )
    });

    Doc::new()
        .attr(
            "detected_source_language",
            opt(&record.detected_source_language),
        )
        .attr("language", opt(&record.language))
        .attr("provider", opt(&record.provider))
        .attr("spoiler_text", record.spoiler_text.clone())
        .attr("content", record.content.clone())
        .one_or_null("poll", poll)
        .many(
            "media_attachments",
            record
                .media_attachments
                .iter()
                .map(|media| {
                    Assoc::One(Box::new(
                        Doc::new()
                            .attr("id", media.id.to_string())
                            .attr("description", opt(&media.description)),
                    ))
                })
                .collect(),
        )
}

pub const NOTIFICATION_PROPERTIES: [(&str, bool, bool); 17] = [
    ("mention", true, true),
    ("status", false, true),
    ("reblog", true, true),
    ("follow", true, true),
    ("follow_request", true, true),
    ("favourite", true, true),
    ("poll", false, true),
    ("update", false, true),
    ("severed_relationships", false, false),
    ("moderation_warning", false, false),
    ("annual_report", false, true),
    ("admin.sign_up", false, false),
    ("admin.report", false, false),
    ("quote", true, true),
    ("quoted_update", false, true),
    ("added_to_collection", true, false),
    ("collection_update", false, false),
];

pub fn notification_baseline(kind: &str) -> Option<bool> {
    NOTIFICATION_PROPERTIES
        .iter()
        .find(|(name, _, _)| *name == kind)
        .map(|(_, _, baseline)| *baseline)
}

pub fn notification_status_type(kind: &str) -> bool {
    matches!(
        kind,
        "favourite"
            | "reblog"
            | "status"
            | "mention"
            | "poll"
            | "update"
            | "quoted_update"
            | "quote"
    )
}

pub fn notification_collection_type(kind: &str) -> bool {
    matches!(kind, "added_to_collection" | "collection_update")
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub id: i64,
    pub kind: String,
    pub created_at: RestTime,
    pub group_key: Option<String>,
    pub filtered: bool,
    pub supported_notification_types: Option<Vec<String>>,
    pub fallback: Value,
    pub event_present: bool,
    pub report_present: bool,
    pub collection_present: bool,
    pub account: Option<Doc>,
    pub status: Option<Doc>,
    pub report: Option<Doc>,
    pub event: Option<Doc>,
    pub moderation_warning: Option<Doc>,
    pub collection: Option<Doc>,
}

impl Notification {
    fn needs_fallback(&self) -> bool {
        crate::app::serializers::notification_fallback::needs_fallback(
            &self.kind,
            self.supported_notification_types.as_deref(),
            self.event_present,
            self.report_present,
            self.collection_present,
        )
    }
}

pub fn notification(record: &Notification) -> Doc {
    let group_key = record
        .group_key
        .clone()
        .unwrap_or_else(|| format!("ungrouped-{}", record.id));

    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("type", record.kind.clone())
        .attr("created_at", raw_time(&record.created_at))
        .attr("group_key", group_key)
        .attr_if(record.filtered, "filtered", record.filtered)
        .attr_if(record.needs_fallback(), "fallback", record.fallback.clone());

    doc = doc.one_or_null("account", record.account.clone());
    if notification_status_type(&record.kind) {
        doc = doc.one_or_null("status", record.status.clone());
    }
    if record.kind == "admin.report" {
        doc = doc.one_or_null("report", record.report.clone());
    }
    if record.kind == "severed_relationships" {
        doc = doc.one_or_null("event", record.event.clone());
    }
    if record.kind == "moderation_warning" {
        doc = doc.one_or_null("moderation_warning", record.moderation_warning.clone());
    }
    if notification_collection_type(&record.kind) {
        doc = doc.one_or_null("collection", record.collection.clone());
    }
    doc
}

#[derive(Debug, Clone)]
pub struct NotificationGroup {
    pub group_key: String,
    pub notifications_count: i64,
    pub kind: String,
    pub most_recent_notification_id: i64,
    pub pagination: Option<Pagination>,
    pub supported_notification_types: Option<Vec<String>>,
    pub fallback: Value,
    pub event_present: bool,
    pub report_present: bool,
    pub collection_present: bool,
    pub sample_account_ids: Vec<String>,
    pub status_id: Option<String>,
    pub report: Option<Doc>,
    pub event: Option<Doc>,
    pub moderation_warning: Option<Doc>,
    pub annual_report: Option<Doc>,
    pub collection: Option<Doc>,
}

#[derive(Debug, Clone)]
pub struct Pagination {
    pub min_id: String,
    pub latest_notification_at: Value,
}

pub fn notification_group(record: &NotificationGroup) -> Doc {
    let needs_fallback = crate::app::serializers::notification_fallback::needs_fallback(
        &record.kind,
        record.supported_notification_types.as_deref(),
        record.event_present,
        record.report_present,
        record.collection_present,
    );

    let mut doc = Doc::new()
        .attr("group_key", record.group_key.clone())
        .attr("notifications_count", record.notifications_count)
        .attr("type", record.kind.clone())
        .attr(
            "most_recent_notification_id",
            record.most_recent_notification_id,
        );

    if let Some(pagination) = &record.pagination {
        doc = doc
            .attr("page_min_id", pagination.min_id.clone())
            .attr(
                "page_max_id",
                record.most_recent_notification_id.to_string(),
            )
            .attr(
                "latest_page_notification_at",
                pagination.latest_notification_at.clone(),
            );
    }

    doc = doc.attr_if(needs_fallback, "fallback", record.fallback.clone());

    doc = doc.attr(
        "sample_account_ids",
        Value::from(record.sample_account_ids.clone()),
    );

    if notification_status_type(&record.kind) {
        doc = doc.attr("status_id", opt(&record.status_id));
    }

    if record.kind == "admin.report" {
        doc = doc.one_or_null("report", record.report.clone());
    }
    if record.kind == "severed_relationships" {
        doc = doc.one_or_null("event", record.event.clone());
    }
    if record.kind == "moderation_warning" {
        doc = doc.one_or_null("moderation_warning", record.moderation_warning.clone());
    }
    if record.kind == "annual_report" {
        doc = doc.one_or_null("annual_report", record.annual_report.clone());
    }
    if notification_collection_type(&record.kind) {
        doc = doc.one_or_null("collection", record.collection.clone());
    }
    doc
}

#[derive(Debug, Clone)]
pub struct ProfileField {
    pub name: Option<String>,
    pub value: String,
    pub formatted_value: String,
    pub verified_at: Option<RestTime>,
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub id: i64,
    pub display_name: String,
    pub note: String,
    pub fields: Vec<ProfileField>,
    pub formatted_note: String,
    pub avatar: Option<String>,
    pub avatar_static: Option<String>,
    pub avatar_description: Option<String>,
    pub header: Option<String>,
    pub header_static: Option<String>,
    pub header_description: Option<String>,
    pub locked: bool,
    pub bot: bool,
    pub hide_collections: Option<bool>,
    pub discoverable: Option<bool>,
    pub indexable: Option<bool>,
    pub show_media: Option<bool>,
    pub show_media_replies: Option<bool>,
    pub show_featured: Option<bool>,
    pub attribution_domains: Vec<String>,
    pub featured_tags: Vec<Doc>,
}

fn profile_field(name: &Option<String>, value: &str, verified_at: &Option<RestTime>) -> Value {
    let mut map = Map::new();
    map.insert("name".to_owned(), opt(name));
    map.insert("value".to_owned(), Value::String(value.to_owned()));
    map.insert("verified_at".to_owned(), opt_raw_time(verified_at));
    Value::Object(map)
}

fn profile_fields(fields: &[ProfileField], formatted: bool) -> Value {
    Value::Array(
        fields
            .iter()
            .map(|field| {
                let value = if formatted {
                    &field.formatted_value
                } else {
                    &field.value
                };
                profile_field(&field.name, value, &field.verified_at)
            })
            .collect(),
    )
}

pub fn profile(ctx: &Ctx, record: &Profile) -> Doc {
    let asset =
        |source: &Option<String>| opt(&source.as_deref().map(|path| ctx.full_asset_url(path)));
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("display_name", record.display_name.clone())
        .attr("note", record.note.clone())
        .attr("fields", profile_fields(&record.fields, false))
        .attr("formatted_note", record.formatted_note.clone())
        .attr("formatted_fields", profile_fields(&record.fields, true))
        .attr("avatar", asset(&record.avatar))
        .attr("avatar_static", asset(&record.avatar_static))
        .attr("avatar_description", opt(&record.avatar_description))
        .attr("header", asset(&record.header))
        .attr("header_static", asset(&record.header_static))
        .attr("header_description", opt(&record.header_description))
        .attr("locked", record.locked)
        .attr("bot", record.bot)
        .attr("hide_collections", opt_bool(record.hide_collections))
        .attr("discoverable", opt_bool(record.discoverable))
        .attr("indexable", opt_bool(record.indexable))
        .attr("show_media", opt_bool(record.show_media))
        .attr("show_media_replies", opt_bool(record.show_media_replies))
        .attr("show_featured", opt_bool(record.show_featured))
        .attr(
            "attribution_domains",
            Value::from(record.attribution_domains.clone()),
        )
        .many(
            "featured_tags",
            record
                .featured_tags
                .iter()
                .map(|tag| Assoc::One(Box::new(tag.clone())))
                .collect(),
        )
}

pub fn annual_report_event(year: i64) -> Doc {
    Doc::new().attr("year", year.to_string())
}

#[derive(Debug, Clone)]
pub struct AnnualReport {
    pub year: i64,
    pub data: Value,
    pub schema_version: i64,
    pub share_url: Option<String>,
    pub account_id: i64,
}

pub fn annual_report(record: &AnnualReport) -> Doc {
    Doc::new()
        .attr("year", record.year)
        .attr("data", record.data.clone())
        .attr("schema_version", record.schema_version)
        .attr("share_url", opt(&record.share_url))
        .attr("account_id", record.account_id.to_string())
}

#[derive(Debug, Clone)]
pub struct AnnualReports {
    pub annual_reports: Vec<Doc>,
    pub accounts: Vec<Doc>,
    pub statuses: Vec<Doc>,
}

pub fn annual_reports(record: &AnnualReports) -> Doc {
    let many = |docs: &[Doc]| -> Vec<Assoc> {
        docs.iter()
            .map(|doc| Assoc::One(Box::new(doc.clone())))
            .collect()
    };
    Doc::new()
        .many("annual_reports", many(&record.annual_reports))
        .many("accounts", many(&record.accounts))
        .many("statuses", many(&record.statuses))
}

#[derive(Debug, Clone)]
pub struct PreviewCardAuthor {
    pub name: String,
    pub url: String,
    pub account: Option<Doc>,
}

fn preview_card_author(author: &PreviewCardAuthor) -> Doc {
    Doc::new()
        .attr("name", author.name.clone())
        .attr("url", author.url.clone())
        .one_or_null("account", author.account.clone())
}

#[derive(Debug, Clone)]
pub struct PreviewCard {
    pub original_url: String,
    pub fallback_url: String,
    pub title: String,
    pub description: String,
    pub language: Option<String>,
    pub kind: String,
    pub author_name: String,
    pub author_url: String,
    pub provider_name: String,
    pub provider_url: String,
    pub html: String,
    pub width: i64,
    pub height: i64,
    pub image: Option<String>,
    pub image_description: String,
    pub embed_url: String,
    pub blurhash: Option<String>,
    pub published_at: Option<RestTime>,
    pub authors: Vec<PreviewCardAuthor>,
    pub missing_attribution: Option<bool>,
}

fn presence_or(value: &str, fallback: &str) -> String {
    if is_blank(value) {
        fallback.to_owned()
    } else {
        value.to_owned()
    }
}

fn preview_card_doc(ctx: &Ctx, record: &PreviewCard) -> Doc {
    Doc::new()
        .attr(
            "url",
            presence_or(&record.original_url, &record.fallback_url),
        )
        .attr("title", record.title.clone())
        .attr("description", record.description.clone())
        .attr("language", opt(&record.language))
        .attr("type", record.kind.clone())
        .attr("author_name", record.author_name.clone())
        .attr("author_url", record.author_url.clone())
        .attr("provider_name", record.provider_name.clone())
        .attr("provider_url", record.provider_url.clone())
        .attr("html", sanitize_oembed_fragment(&record.html))
        .attr("width", record.width)
        .attr("height", record.height)
        .attr(
            "image",
            opt(&record.image.as_deref().map(|path| ctx.full_asset_url(path))),
        )
        .attr("image_description", record.image_description.clone())
        .attr("embed_url", record.embed_url.clone())
        .attr("blurhash", opt(&record.blurhash))
        .attr("published_at", opt_raw_time(&record.published_at))
        .attr_if(
            record.missing_attribution.is_some(),
            "missing_attribution",
            record.missing_attribution.unwrap_or(false),
        )
}

fn preview_card_authors(record: &PreviewCard) -> Vec<Assoc> {
    record
        .authors
        .iter()
        .map(|author| Assoc::One(Box::new(preview_card_author(author))))
        .collect()
}

pub fn preview_card(ctx: &Ctx, record: &PreviewCard) -> Doc {
    preview_card_doc(ctx, record).many("authors", preview_card_authors(record))
}

pub fn trends_link(ctx: &Ctx, record: &PreviewCard, history: Value) -> Doc {
    preview_card_doc(ctx, record)
        .attr("history", history)
        .many("authors", preview_card_authors(record))
}

#[derive(Debug, Clone)]
pub struct AnnouncementMention {
    pub id: i64,
    pub username: String,
    pub account: AccountRef,
    pub acct: String,
}

fn announcement_mention(ctx: &Ctx, mention: &AnnouncementMention) -> Doc {
    Doc::new()
        .attr("id", mention.id.to_string())
        .attr("username", mention.username.clone())
        .attr(
            "url",
            opt(&ctx.uris.url_for(&Target::Account(mention.account.clone()))),
        )
        .attr("acct", mention.acct.clone())
}

#[derive(Debug, Clone)]
pub struct Announcement {
    pub id: i64,
    pub content: String,
    pub starts_at: Option<RestTime>,
    pub ends_at: Option<RestTime>,
    pub all_day: bool,
    pub published_at: Option<RestTime>,
    pub updated_at: Option<RestTime>,
    pub reactions_allowed: bool,
    pub read: Option<bool>,
    pub mentions: Vec<AnnouncementMention>,
    pub statuses: Vec<Doc>,
    pub tags: Vec<Doc>,
    pub emojis: Vec<Doc>,
    pub reactions: Vec<Doc>,
}

pub fn announcement(ctx: &Ctx, record: &Announcement) -> Doc {
    let assoc = |docs: &[Doc]| -> Vec<Assoc> {
        docs.iter()
            .map(|doc| Assoc::One(Box::new(doc.clone())))
            .collect()
    };

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("content", record.content.clone())
        .attr("starts_at", opt_raw_time(&record.starts_at))
        .attr("ends_at", opt_raw_time(&record.ends_at))
        .attr("all_day", record.all_day)
        .attr("published_at", opt_raw_time(&record.published_at))
        .attr("updated_at", opt_raw_time(&record.updated_at))
        .attr("reactions_allowed", record.reactions_allowed)
        .attr_if(record.read.is_some(), "read", record.read.unwrap_or(false))
        .many(
            "mentions",
            record
                .mentions
                .iter()
                .map(|mention| Assoc::One(Box::new(announcement_mention(ctx, mention))))
                .collect(),
        )
        .many("statuses", assoc(&record.statuses))
        .many("tags", assoc(&record.tags))
        .many("emojis", assoc(&record.emojis))
        .many("reactions", assoc(&record.reactions))
}

#[derive(Debug, Clone)]
pub struct AdminDomainAllow {
    pub id: i64,
    pub domain: String,
    pub created_at: RestTime,
}

pub fn admin_domain_allow(record: &AdminDomainAllow) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("domain", record.domain.clone())
        .attr("created_at", raw_time(&record.created_at))
}

pub fn admin_canonical_email_block(id: i64, canonical_email_hash: &str) -> Doc {
    Doc::new()
        .attr("id", id.to_string())
        .attr("canonical_email_hash", canonical_email_hash.to_owned())
}

#[derive(Debug, Clone)]
pub struct AdminIp {
    pub ip: Option<String>,
    pub used_at: Option<RestTime>,
}

pub fn admin_ip(record: &AdminIp) -> Doc {
    Doc::new()
        .attr("ip", opt(&record.ip))
        .attr("used_at", opt_raw_time(&record.used_at))
}

#[derive(Debug, Clone)]
pub struct AdminIpBlock {
    pub id: i64,
    pub ip: String,
    pub severity: String,
    pub comment: Option<String>,
    pub created_at: RestTime,
    pub expires_at: Option<RestTime>,
}

pub fn admin_ip_block(record: &AdminIpBlock) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("ip", record.ip.clone())
        .attr("severity", record.severity.clone())
        .attr("comment", opt(&record.comment))
        .attr("created_at", raw_time(&record.created_at))
        .attr("expires_at", opt_raw_time(&record.expires_at))
}

/// `REST::Admin::ServerCheckSerializer`; the texts come from `Admin::ServerChecksHelper`
/// through `I18n.t`.
pub fn admin_server_check(
    check: &crate::models::admin_server_check::ServerCheck,
    locale: &str,
    routes: &crate::config::Routes,
) -> Doc {
    use crate::app::helpers::admin_helpers::server_checks_helper as helper;

    Doc::new()
        .attr("key", check.key.clone())
        .attr("status", check.status.name())
        .attr("ignored", check.ignored)
        .attr("severity", check.severity.name())
        .attr("category", check.category())
        .attr(
            "checked_at",
            check
                .checked_at
                .map(|checked_at| raw_time(&checked_at.and_utc())),
        )
        .attr("title", helper::serialized_title(locale, check))
        .attr("explanation", helper::serialized_lead(locale, check))
        .attr("setup_url", helper::setup_url(check, routes))
}

#[derive(Debug, Clone)]
pub struct AdminDomainBlock {
    pub id: i64,
    pub domain: String,
    pub digest: String,
    pub created_at: RestTime,
    pub severity: String,
    pub reject_media: bool,
    pub reject_reports: bool,
    pub private_comment: Option<String>,
    pub public_comment: Option<String>,
    pub obfuscate: bool,
}

pub fn admin_domain_block(record: &AdminDomainBlock) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("domain", record.domain.clone())
        .attr("digest", record.digest.clone())
        .attr("created_at", raw_time(&record.created_at))
        .attr("severity", record.severity.clone())
        .attr("reject_media", record.reject_media)
        .attr("reject_reports", record.reject_reports)
        .attr("private_comment", opt(&record.private_comment))
        .attr("public_comment", opt(&record.public_comment))
        .attr("obfuscate", record.obfuscate)
}

pub fn admin_existing_domain_block_error(error: &str, block: &AdminDomainBlock) -> Doc {
    Doc::new()
        .attr("error", error.to_owned())
        .one("existing_domain_block", admin_domain_block(block))
}

#[derive(Debug, Clone)]
pub struct AdminEmailDomainBlock {
    pub id: i64,
    pub domain: String,
    pub created_at: RestTime,
    pub history: Value,
    pub allow_with_approval: bool,
}

pub fn admin_email_domain_block(record: &AdminEmailDomainBlock) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("domain", record.domain.clone())
        .attr("created_at", raw_time(&record.created_at))
        .attr("history", record.history.clone())
        .attr("allow_with_approval", record.allow_with_approval)
}

#[derive(Debug, Clone)]
pub struct AdminMeasure {
    pub key: String,
    pub unit: Option<String>,
    pub total: String,
    pub human_value: Option<String>,
    pub previous_total: Option<String>,
    pub data: Value,
}

pub fn admin_measure(record: &AdminMeasure) -> Doc {
    let mut doc = Doc::new()
        .attr("key", record.key.clone())
        .attr("unit", opt(&record.unit))
        .attr("total", record.total.clone());

    if let Some(human_value) = &record.human_value {
        doc = doc.attr("human_value", human_value.clone());
    }
    if let Some(previous_total) = &record.previous_total {
        doc = doc.attr("previous_total", previous_total.clone());
    }

    doc.attr("data", record.data.clone())
}

pub fn admin_dimension(key: &str, data: Value) -> Doc {
    Doc::new().attr("key", key.to_owned()).attr("data", data)
}

#[derive(Debug, Clone)]
pub struct AdminCohortDatum {
    pub date: RestTime,
    pub rate: Value,
    pub value: Value,
}

#[derive(Debug, Clone)]
pub struct AdminCohort {
    pub period: RestTime,
    pub frequency: String,
    pub data: Vec<AdminCohortDatum>,
}

/// `Time#iso8601` on the cohort times: `generate_series` over dates yields `timestamptz`, which
/// Rails decodes (`PG::TextDecoder::TimestampWithTimeZone`, session zone UTC) as a `+00:00` time,
/// not a UTC one, so the offset is written out.
fn offset_iso_time(value: &RestTime) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub fn admin_cohort(record: &AdminCohort) -> Doc {
    Doc::new()
        .attr("period", offset_iso_time(&record.period))
        .attr("frequency", record.frequency.clone())
        .many(
            "data",
            record
                .data
                .iter()
                .map(|datum| {
                    Assoc::One(Box::new(
                        Doc::new()
                            .attr("date", offset_iso_time(&datum.date))
                            .attr("rate", datum.rate.clone())
                            .attr("value", datum.value.clone()),
                    ))
                })
                .collect(),
        )
}

#[derive(Debug, Clone)]
pub struct AdminTag {
    pub tag: FullTag,
    pub trendable: bool,
    pub usable: bool,
    pub requires_review: bool,
    pub listable: bool,
}

pub fn admin_tag(ctx: &Ctx, record: &AdminTag) -> Doc {
    full_tag(ctx, &record.tag)
        .attr("trendable", record.trendable)
        .attr("usable", record.usable)
        .attr("requires_review", record.requires_review)
        .attr("listable", record.listable)
}

#[derive(Debug, Clone)]
pub struct AdminPreviewCardProvider {
    pub id: i64,
    pub domain: String,
    pub trendable: Option<bool>,
    pub reviewed_at: Option<RestTime>,
    pub requested_review_at: Option<RestTime>,
    pub requires_review: bool,
}

pub fn admin_preview_card_provider(record: &AdminPreviewCardProvider) -> Doc {
    Doc::new()
        .attr("id", record.id)
        .attr("domain", record.domain.clone())
        .attr("trendable", opt_bool(record.trendable))
        .attr("reviewed_at", opt_raw_time(&record.reviewed_at))
        .attr(
            "requested_review_at",
            opt_raw_time(&record.requested_review_at),
        )
        .attr("requires_review", record.requires_review)
}

pub fn admin_trends_link(
    ctx: &Ctx,
    record: &PreviewCard,
    history: Value,
    id: i64,
    requires_review: bool,
) -> Doc {
    preview_card_doc(ctx, record)
        .attr("history", history)
        .attr("id", id)
        .attr("requires_review", requires_review)
        .many("authors", preview_card_authors(record))
}

pub fn admin_trends_status(ctx: &Ctx, record: &Status, requires_review: bool) -> Doc {
    status(ctx, record).attr("requires_review", requires_review)
}

#[derive(Debug, Clone)]
pub struct AdminAccount {
    pub id: i64,
    pub username: String,
    pub domain: Option<String>,
    pub created_at: RestTime,
    pub email: Option<String>,
    pub ip: Option<String>,
    pub confirmed: Option<bool>,
    pub suspended: bool,
    pub silenced: bool,
    pub sensitized: bool,
    pub disabled: Option<bool>,
    pub approved: Option<bool>,
    pub locale: Option<String>,
    pub invite_request: Option<String>,
    pub created_by_application_id: Option<String>,
    pub invited: bool,
    pub invited_by_account_id: Option<String>,
    pub ips: Option<Vec<Doc>>,
    pub account: Doc,
    pub role: Option<Doc>,
}

pub fn admin_account(record: &AdminAccount) -> Doc {
    let mut doc = Doc::new()
        .attr("id", record.id.to_string())
        .attr("username", record.username.clone())
        .attr("domain", opt(&record.domain))
        .attr("created_at", raw_time(&record.created_at))
        .attr("email", opt(&record.email))
        .attr("ip", opt(&record.ip))
        .attr("confirmed", opt_bool(record.confirmed))
        .attr("suspended", record.suspended)
        .attr("silenced", record.silenced)
        .attr("sensitized", record.sensitized)
        .attr("disabled", opt_bool(record.disabled))
        .attr("approved", opt_bool(record.approved))
        .attr("locale", opt(&record.locale))
        .attr("invite_request", opt(&record.invite_request));

    if let Some(app_id) = &record.created_by_application_id {
        doc = doc.attr("created_by_application_id", app_id.clone());
    }
    if record.invited {
        doc = doc.attr("invited_by_account_id", opt(&record.invited_by_account_id));
    }

    doc = match &record.ips {
        Some(ips) => doc.many(
            "ips",
            ips.iter()
                .map(|ip| Assoc::One(Box::new(ip.clone())))
                .collect(),
        ),
        None => doc.raw("ips", Value::Null),
    };

    doc.one("account", record.account.clone())
        .one_or_null("role", record.role.clone())
}

#[derive(Debug, Clone)]
pub struct AdminReport {
    pub id: i64,
    pub action_taken: bool,
    pub action_taken_at: Option<RestTime>,
    pub category: Option<String>,
    pub comment: Option<String>,
    pub forwarded: Option<bool>,
    pub created_at: RestTime,
    pub updated_at: RestTime,
    pub account: Option<Doc>,
    pub target_account: Option<Doc>,
    pub assigned_account: Option<Doc>,
    pub action_taken_by_account: Option<Doc>,
    pub statuses: Vec<Doc>,
    pub rules: Vec<Doc>,
}

pub fn admin_report(record: &AdminReport) -> Doc {
    let assoc = |docs: &[Doc]| -> Vec<Assoc> {
        docs.iter()
            .map(|doc| Assoc::One(Box::new(doc.clone())))
            .collect()
    };
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("action_taken", record.action_taken)
        .attr("action_taken_at", opt_raw_time(&record.action_taken_at))
        .attr("category", opt(&record.category))
        .attr("comment", opt(&record.comment))
        .attr("forwarded", opt_bool(record.forwarded))
        .attr("created_at", raw_time(&record.created_at))
        .attr("updated_at", raw_time(&record.updated_at))
        .one_or_null("account", record.account.clone())
        .one_or_null("target_account", record.target_account.clone())
        .one_or_null("assigned_account", record.assigned_account.clone())
        .one_or_null(
            "action_taken_by_account",
            record.action_taken_by_account.clone(),
        )
        .many("statuses", assoc(&record.statuses))
        .many("rules", assoc(&record.rules))
}

pub fn admin_webhook_event(event: &str, created_at: &str, object: Option<Doc>) -> Doc {
    Doc::new()
        .attr("event", event.to_owned())
        .attr("created_at", created_at.to_owned())
        .one_or_null("object", object)
}

#[derive(Debug, Clone)]
pub struct V1Filter {
    pub id: i64,
    pub phrase: String,
    pub context: Vec<String>,
    pub whole_word: bool,
    pub expires_at: Option<RestTime>,
    pub irreversible: bool,
}

pub fn v1_filter(record: &V1Filter) -> Doc {
    Doc::new()
        .attr("id", record.id.to_string())
        .attr("phrase", record.phrase.clone())
        .attr("context", Value::from(record.context.clone()))
        .attr("whole_word", record.whole_word)
        .attr("expires_at", opt_raw_time(&record.expires_at))
        .attr("irreversible", record.irreversible)
}

#[derive(Debug, Clone)]
pub struct V1NotificationPolicy {
    pub accept_not_following: bool,
    pub accept_not_followers: bool,
    pub accept_new_accounts: bool,
    pub accept_private_mentions: bool,
    pub accept_bots: bool,
    pub pending_requests_count: i64,
    pub pending_notifications_count: i64,
}

pub fn v1_notification_policy(record: &V1NotificationPolicy) -> Doc {
    Doc::new()
        .attr("filter_not_following", !record.accept_not_following)
        .attr("filter_not_followers", !record.accept_not_followers)
        .attr("filter_new_accounts", !record.accept_new_accounts)
        .attr("filter_private_mentions", !record.accept_private_mentions)
        .attr("filter_bots", !record.accept_bots)
        .attr(
            "summary",
            json!({
                "pending_requests_count": record.pending_requests_count,
                "pending_notifications_count": record.pending_notifications_count,
            }),
        )
}

fn ones(docs: &[Doc]) -> Vec<Assoc> {
    docs.iter()
        .map(|doc| Assoc::One(Box::new(doc.clone())))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Collection {
    pub id: i64,
    pub reference: crate::app::serializers::ap_serializer::CollectionRef,
    pub name: Option<String>,
    pub local: bool,
    pub description: Option<String>,
    pub description_html: Option<String>,
    pub language: Option<String>,
    pub account_id: i64,
    pub sensitive: bool,
    pub discoverable: bool,
    pub created_at: RestTime,
    pub updated_at: RestTime,
    pub tag: Option<Doc>,
    pub items: Vec<Doc>,
}

pub fn collection(ctx: &Ctx, record: &Collection) -> Doc {
    let target = record.reference.target();
    let description = if record.local {
        opt(&record.description)
    } else {
        match &record.description_html {
            None => Value::Null,
            Some(html) => Value::String(sanitize_fragment(html)),
        }
    };

    Doc::new()
        .attr("id", record.id.to_string())
        .attr("uri", opt(&ctx.uri_for(&target)))
        .attr("name", opt(&record.name))
        .attr("description", description)
        .attr("language", opt(&record.language))
        .attr("account_id", record.account_id.to_string())
        .attr("local", record.local)
        .attr("sensitive", record.sensitive)
        .attr("discoverable", record.discoverable)
        .attr("url", opt(&ctx.uris.url_for(&target)))
        .attr("item_count", record.items.len() as i64)
        .attr("created_at", raw_time(&record.created_at))
        .attr("updated_at", raw_time(&record.updated_at))
        .one_or_null("tag", record.tag.clone())
        .many("items", ones(&record.items))
}

pub fn search(record: &Search<Doc>) -> Doc {
    Doc::new()
        .many("accounts", ones(&record.accounts))
        .many("statuses", ones(&record.statuses))
        .many("hashtags", ones(&record.hashtags))
        .many("collections", ones(&record.collections))
}

#[derive(Debug, Clone, Default)]
pub struct DedupNotificationGroup {
    pub accounts: Vec<Doc>,
    pub partial_accounts: Vec<Doc>,
    pub expand_partial: bool,
    pub statuses: Vec<Doc>,
    pub notification_groups: Vec<Doc>,
}

pub fn dedup_notification_group(record: &DedupNotificationGroup) -> Doc {
    let mut doc = Doc::new().many("accounts", ones(&record.accounts));
    if record.expand_partial {
        doc = doc.many("partial_accounts", ones(&record.partial_accounts));
    }
    doc.many("statuses", ones(&record.statuses))
        .many("notification_groups", ones(&record.notification_groups))
}

#[derive(Debug, Clone)]
pub struct StatusEdit {
    pub content: String,
    pub spoiler_text: Option<String>,
    pub sensitive: bool,
    pub created_at: RestTime,
    pub poll_options: Option<Vec<String>>,
    pub account: Option<Doc>,
    pub media_attachments: Vec<Doc>,
    pub emojis: Vec<Doc>,
    pub quote: Option<Doc>,
}

pub fn status_edit(record: &StatusEdit) -> Doc {
    let mut doc = Doc::new()
        .attr("content", record.content.clone())
        .attr("spoiler_text", opt(&record.spoiler_text))
        .attr("sensitive", record.sensitive)
        .attr("created_at", raw_time(&record.created_at));

    if let Some(options) = &record.poll_options {
        if !options.is_empty() {
            let titles: Vec<Value> = options.iter().map(|t| json!({ "title": t })).collect();
            doc = doc.attr("poll", json!({ "options": titles }));
        }
    }

    doc = doc
        .one_or_null("account", record.account.clone())
        .many("media_attachments", ones(&record.media_attachments))
        .many("emojis", ones(&record.emojis));

    if let Some(quote) = &record.quote {
        doc = doc.one("quote", quote.clone());
    }

    doc
}

#[derive(Debug, Clone)]
pub struct CollectionWithAccounts {
    pub collection: Doc,
    pub accounts: Vec<Doc>,
}

pub fn collection_with_accounts(record: &CollectionWithAccounts) -> Doc {
    Doc::new()
        .one("collection", record.collection.clone())
        .many("accounts", ones(&record.accounts))
}

#[derive(Debug, Clone)]
pub struct CredentialSource {
    pub privacy: Value,
    pub sensitive: Value,
    pub language: Value,
    pub note: Option<String>,
    pub fields: Vec<Value>,
    pub follow_requests_count: i64,
    pub hide_collections: Value,
    pub discoverable: Value,
    pub indexable: Value,
    pub attribution_domains: Value,
    pub quote_policy: Value,
}

pub fn credential_source(source: &CredentialSource) -> Value {
    json!({
        "privacy": source.privacy,
        "sensitive": source.sensitive,
        "language": source.language,
        "note": source.note,
        "fields": source.fields,
        "follow_requests_count": source.follow_requests_count,
        "hide_collections": source.hide_collections,
        "discoverable": source.discoverable,
        "indexable": source.indexable,
        "attribution_domains": source.attribution_domains,
        "quote_policy": source.quote_policy,
    })
}

/// `REST::CredentialAccountSerializer#state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialState {
    pub functional: bool,
    pub confirmed: bool,
    pub approved: bool,
    pub error_code: Option<String>,
    pub error: Option<String>,
}

pub fn credential_state(state: &CredentialState) -> Value {
    serde_json::json!({
        "functional": state.functional,
        "confirmed": state.confirmed,
        "approved": state.approved,
        "error_code": state.error_code,
        "error": state.error,
    })
}

pub fn credential_account(account: &Doc, source: Value, state: Value, role: Option<Doc>) -> Doc {
    account
        .clone()
        .attr("source", source)
        .attr("state", state)
        .one_or_null("role", role)
}

#[derive(Debug, Clone)]
pub struct QuoteState {
    pub state: String,
    pub accepted: bool,
    pub quoted_status_present: bool,
    pub quoted_status_reblog: bool,
    pub source_requested: bool,
    pub filter_state: Option<String>,
}

impl QuoteState {
    pub fn state(&self) -> String {
        if !self.accepted {
            return self.state.clone();
        }
        if !self.quoted_status_present {
            return "deleted".to_owned();
        }
        self.filter_state
            .clone()
            .unwrap_or_else(|| self.state.clone())
    }

    fn quoted_status_shown(&self) -> bool {
        (self.accepted || self.source_requested)
            && self.quoted_status_present
            && !self.quoted_status_reblog
            && self.filter_state.as_deref() != Some("unauthorized")
    }
}

pub fn quote(base: &QuoteState, quoted_status: Option<Doc>) -> Doc {
    let shown = base
        .quoted_status_shown()
        .then_some(quoted_status)
        .flatten();
    Doc::new()
        .attr("state", base.state())
        .one_or_null("quoted_status", shown)
}

pub fn shallow_quote(base: &QuoteState, quoted_status_id: Option<String>) -> Doc {
    let id = base
        .quoted_status_shown()
        .then_some(quoted_status_id)
        .flatten();
    Doc::new()
        .attr("state", base.state())
        .attr("quoted_status_id", opt(&id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(
        kind: &str,
        supported: Option<Vec<String>>,
        collection_present: bool,
    ) -> Notification {
        Notification {
            id: 1,
            kind: kind.to_owned(),
            created_at: DateTime::UNIX_EPOCH,
            group_key: None,
            filtered: false,
            supported_notification_types: supported,
            fallback: Value::Null,
            event_present: false,
            report_present: false,
            collection_present,
            account: None,
            status: None,
            report: None,
            event: None,
            moderation_warning: None,
            collection: None,
        }
    }

    #[test]
    fn needs_fallback_over_the_collection_types() {
        for kind in ["added_to_collection", "collection_update"] {
            assert!(notification(kind, Some(vec![]), true).needs_fallback());
            assert!(!notification(kind, Some(vec![]), false).needs_fallback());
            assert!(!notification(kind, Some(vec![kind.to_owned()]), true).needs_fallback());
        }
    }

    #[test]
    fn needs_fallback_guards() {
        assert!(!notification("admin.report", None, false).needs_fallback());
        assert!(!notification("favourite", Some(vec![]), false).needs_fallback());
        assert!(notification("nonsense", Some(vec![]), false).needs_fallback());
    }
}
