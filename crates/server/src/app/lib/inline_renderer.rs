use std::cell::RefCell;

use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::helpers::formatting_helper;
use crate::app::helpers::routing_helper::AssetConfig;
use crate::app::lib::activitypub::tag_manager::{
    AccountRef, ConversationRef, ObjectType, StatusRef, Target, Uris,
};
use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::app::lib::text_formatter;
use crate::app::serializers::ap_serializer::{render_rest, Ctx, Doc};
use crate::app::serializers::rest_serializer as rest;
use crate::config::{Env, Hosts, RailsEnv, Routes};
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::announcement::{self, Announcement};
use crate::models::announcement_mute::AnnouncementMute;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::models::custom_filter::CachedFilter;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;
use crate::support::paperclip::attachment::Options as PaperclipOptions;

#[derive(Debug, Clone)]
pub struct Renderer {
    pub ctx: Ctx,
    pub paperclip: PaperclipOptions,
    pub rails_root: std::path::PathBuf,
    pub tag_manager: TagManager,
}

impl Renderer {
    pub fn shared() -> &'static Self {
        static RENDERER: std::sync::OnceLock<Renderer> = std::sync::OnceLock::new();
        RENDERER.get_or_init(|| {
            let env = crate::config::env::process();
            Self::resolve(env, RailsEnv::from_env(env))
        })
    }

    pub fn resolve(env: &Env, rails_env: RailsEnv) -> Self {
        let hosts = Hosts::resolve(env, rails_env);
        let routes = Routes::from_hosts(&hosts);
        let rails_root = crate::config::paths::rails_root(env);
        Self {
            ctx: Ctx {
                uris: Uris::new(routes.clone()),
                ostatus: OStatusTagManager::new(hosts.local_domain.clone()),
                assets: asset_config(env, rails_env, &hosts),
                routes: routes.clone(),
            },
            paperclip: crate::config::paperclip::resolve(
                env,
                rails_env,
                &rails_root.to_string_lossy(),
            ),
            rails_root,
            tag_manager: TagManager::new(hosts.local_domain, hosts.web_domain),
        }
    }

    pub fn routes(&self) -> &Routes {
        &self.ctx.routes
    }
}

pub fn asset_config(env: &Env, rails_env: RailsEnv, hosts: &Hosts) -> AssetConfig {
    AssetConfig {
        asset_host: crate::config::paperclip::asset_host_config(env, rails_env),
        relative_url_root: crate::config::env::get(env, "RAILS_RELATIVE_URL_ROOT")
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        use_s3: hosts.use_s3,
        use_swift: hosts.use_swift,
    }
}

struct Resolved<'a> {
    routes: &'a Routes,
    tag_manager: &'a TagManager,
    answers: Vec<MentionAnswer>,
}

type MentionAnswer = ((String, Option<String>), Option<text_formatter::Account>);

impl text_formatter::Context for Resolved<'_> {
    fn tag_url(&self, hashtag: &str) -> String {
        self.routes.tag_url(hashtag)
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        self.tag_manager.local_domain(domain)
    }

    fn find_mention(
        &self,
        username: &str,
        domain: Option<&str>,
    ) -> Option<text_formatter::Account> {
        self.answers
            .iter()
            .find(|((asked_username, asked_domain), _)| {
                asked_username == username && asked_domain.as_deref() == domain
            })
            .and_then(|(_, account)| account.clone())
    }
}

struct Probe<'a> {
    routes: &'a Routes,
    tag_manager: &'a TagManager,
    asked: RefCell<Vec<(String, Option<String>)>>,
}

impl text_formatter::Context for Probe<'_> {
    fn tag_url(&self, hashtag: &str) -> String {
        self.routes.tag_url(hashtag)
    }

    fn is_local_domain(&self, domain: Option<&str>) -> bool {
        self.tag_manager.local_domain(domain)
    }

    fn find_mention(
        &self,
        username: &str,
        domain: Option<&str>,
    ) -> Option<text_formatter::Account> {
        let query = (username.to_owned(), domain.map(str::to_owned));
        let mut asked = self.asked.borrow_mut();
        if !asked.contains(&query) {
            asked.push(query);
        }
        None
    }
}

pub async fn with_resolved_mentions<F>(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    format: F,
) -> AppResult<String>
where
    F: Fn(&dyn text_formatter::Context) -> String,
{
    let probe = Probe {
        routes: renderer.routes(),
        tag_manager: &renderer.tag_manager,
        asked: RefCell::new(Vec::new()),
    };
    let first = format(&probe);
    let asked = probe.asked.into_inner();
    if asked.is_empty() {
        return Ok(first);
    }

    let mut answers = Vec::with_capacity(asked.len());
    for (username, domain) in asked {
        let found =
            crate::app::lib::entity_cache::mention(pool, redis, &username, domain.as_deref())
                .await?;
        let account = found.map(|found| found.to_formatter_account(renderer.routes()));
        answers.push(((username, domain), account));
    }

    Ok(format(&Resolved {
        routes: renderer.routes(),
        tag_manager: &renderer.tag_manager,
        answers,
    }))
}

pub async fn linkify_text(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    text: &str,
) -> AppResult<String> {
    let text = text.to_owned();
    with_resolved_mentions(pool, redis, renderer, move |context| {
        formatting_helper::linkify(&text, text_formatter::Options::new(), context).into_string()
    })
    .await
}

#[derive(Debug, Clone, Default)]
pub struct AccountAssociations {
    pub has_deletion_request: bool,
    pub roles: Vec<rest::AccountRole>,
    pub noindex: Option<bool>,
    pub email_subscriptions: Option<bool>,
}

pub async fn load_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
    associations: &AccountAssociations,
    viewer_account_id: Option<i64>,
) -> AppResult<rest::Account> {
    let decision = row.decision(associations.has_deletion_request);
    let unavailable = decision.is_unavailable();
    let stat = account::account_stat(pool, row.id).await?;

    let note = if unavailable {
        String::new()
    } else {
        let text = row.note.clone();
        let local = row.is_local();
        with_resolved_mentions(pool, redis, renderer, move |context| {
            formatting_helper::account_bio_format(&text, local, context).into_string()
        })
        .await?
    };

    let emojis = if unavailable {
        Vec::new()
    } else {
        load_emojis(
            pool,
            redis,
            renderer,
            &account_emojifiable_text(row),
            row.domain.as_deref(),
        )
        .await?
    };

    let fields = if unavailable {
        Vec::new()
    } else {
        load_account_fields(pool, redis, renderer, row).await?
    };

    let moved_to = match row.moved_to_account_id.filter(|_| !unavailable) {
        Some(target_id) => match account::find_by_id(pool, target_id).await? {
            Some(target) => {
                let target_associations = AccountAssociations {
                    has_deletion_request: has_deletion_request(pool, target.id).await?,
                    roles: load_highlighted_roles(pool, target.id).await?,
                    noindex: user_prefers_noindex(pool, target.id).await?,
                    email_subscriptions: associations.email_subscriptions,
                };
                Some(Box::new(
                    Box::pin(load_account(
                        pool,
                        redis,
                        renderer,
                        &target,
                        &target_associations,
                        viewer_account_id,
                    ))
                    .await?,
                ))
            }
            None => None,
        },
        None => None,
    };

    let feature_approval = serde_json::json!({
        "automatic": row.feature_policy_as_keys(account::PolicyKind::Automatic),
        "manual": row.feature_policy_as_keys(account::PolicyKind::Manual),
        "current_user": match viewer_account_id {
            Some(viewer) => Value::String(
                row.feature_policy_for_account_db(pool, Some(viewer))
                    .await?
                    .name()
                    .to_owned(),
            ),
            None => Value::String(
                row.feature_policy_for_account_db(pool, None).await?.name().to_owned(),
            ),
        },
    });

    let reference = account_ref(row);
    Ok(rest::Account {
        id: row.id,
        username: decision.pretty_username(),
        acct: decision.pretty_acct(),
        display_name: Some(row.display_name.clone()),
        locked: row.locked,
        bot: decision.is_bot(),
        discoverable: row.discoverable,
        indexable: Some(row.indexable),
        group: decision.is_group(),
        created_at: row.created_at.and_utc(),
        note,
        reference,
        avatar_original_url: row.avatar_original_url(&renderer.paperclip),
        avatar_static_url: row.avatar_static_url(&renderer.paperclip),
        avatar_default_url: row.avatar_default_url(&renderer.paperclip),
        avatar_description: Some(row.avatar_description.clone()),
        header_original_url: row.header_original_url(&renderer.paperclip),
        header_static_url: row.header_static_url(&renderer.paperclip),
        header_default_url: row.header_default_url(&renderer.paperclip),
        header_description: Some(row.header_description.clone()),
        followers_count: stat.followers_count,
        following_count: stat.following_count,
        statuses_count: stat.statuses_count,
        last_status_at: stat.last_status_at.map(|time| time.date()),
        hide_collections: row.hide_collections,
        show_media: Some(row.show_media),
        show_media_replies: Some(row.show_media_replies),
        show_featured: Some(row.show_featured),
        unavailable,
        suspended: decision.is_unavailable(),
        invalid_handle: decision.invalidated_username(),
        silenced: decision.is_silenced(),
        local: row.is_local(),
        memorial: row.memorial,
        moved: row.moved_to_account_id.is_some(),
        moved_to,
        noindex: associations.noindex,
        feature_approval,
        email_subscriptions: associations.email_subscriptions,
        emojis,
        roles: associations.roles.clone(),
        fields,
    })
}

fn account_emojifiable_text(row: &AccountRow) -> String {
    let fields = row.fields();
    let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
    let values: Vec<&str> = fields.iter().map(|field| field.value.as_str()).collect();
    [
        row.note.as_str(),
        row.display_name.as_str(),
        &names.join(" "),
        &values.join(" "),
    ]
    .join(" ")
}

async fn load_account_fields(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
) -> AppResult<Vec<rest::AccountField>> {
    let local = row.is_local();
    let mut out = Vec::new();
    for field in row.fields() {
        let facts = formatting_helper::Field {
            value: field.value.clone(),
            verified: field.verified_at.is_some(),
            account_local: local,
            value_for_verification: field.value_for_verification().unwrap_or_default(),
        };
        let formatted = with_resolved_mentions(pool, redis, renderer, move |context| {
            formatting_helper::account_field_value_format(&facts, true, context).into_string()
        })
        .await?;
        out.push(rest::AccountField {
            name: Some(field.name.clone()),
            value: formatted,
            verified_at: field.verified_at.map(|time| time.and_utc()),
        });
    }
    Ok(out)
}

pub async fn load_emojis(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    text: &str,
    domain: Option<&str>,
) -> AppResult<Vec<rest::CustomEmoji>> {
    let rows = CustomEmojiRow::from_text(pool, redis, text, domain).await?;
    Ok(rows.iter().map(|row| emoji_facts(renderer, row)).collect())
}

fn emoji_facts(renderer: &Renderer, row: &CustomEmojiRow) -> rest::CustomEmoji {
    let attachment = row.image_attachment();
    let url = attachment
        .url(&renderer.paperclip, None, Default::default())
        .unwrap_or_default();
    let static_url = attachment
        .url(&renderer.paperclip, Some("static"), Default::default())
        .unwrap_or_default();
    rest::CustomEmoji {
        shortcode: Some(row.shortcode.clone()),
        url,
        static_url,
        visible_in_picker: Some(row.visible_in_picker),
        category: None,
    }
}

pub async fn has_deletion_request(pool: &PgPool, account_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM account_deletion_requests WHERE account_id = $1)",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await?)
}

pub async fn load_highlighted_roles(
    pool: &PgPool,
    account_id: i64,
) -> AppResult<Vec<rest::AccountRole>> {
    let rows = sqlx::query_as::<_, (i64, String, String)>(
        "SELECT user_roles.id, user_roles.name, user_roles.color \
         FROM users JOIN user_roles ON user_roles.id = users.role_id \
         WHERE users.account_id = $1 AND user_roles.highlighted = TRUE",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, color)| rest::AccountRole {
            id,
            name: Some(name),
            color: Some(color),
        })
        .collect())
}

pub async fn user_prefers_noindex(pool: &PgPool, account_id: i64) -> AppResult<Option<bool>> {
    Ok(
        crate::models::user_settings::UserSettings::load_for_account(pool, account_id)
            .await?
            .map(|settings| {
                settings
                    .get("noindex")
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }),
    )
}

pub fn account_ref(row: &AccountRow) -> AccountRef {
    AccountRef {
        id: row.id,
        username: row.username.clone(),
        local: row.is_local(),
        instance_actor: row.is_instance_actor(),
        numeric_ap_id: row.is_numeric_ap_id(),
        uri: Some(row.uri.clone()).filter(|uri| !uri.is_empty()),
        url: row.url.clone(),
        followers_url: Some(row.followers_url.clone()).filter(|url| !url.is_empty()),
    }
}

pub async fn render_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Value> {
    let row = account::find(pool, account_id).await?;
    let doc = account_doc(pool, redis, renderer, &row, viewer_account_id).await?;
    Ok(render_rest(&doc))
}

pub async fn account_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
    viewer_account_id: Option<i64>,
) -> AppResult<Doc> {
    let associations = AccountAssociations {
        has_deletion_request: has_deletion_request(pool, row.id).await?,
        roles: if row.is_local() {
            load_highlighted_roles(pool, row.id).await?
        } else {
            Vec::new()
        },
        noindex: user_prefers_noindex(pool, row.id).await?,
        email_subscriptions: None,
    };
    let facts = load_account(pool, redis, renderer, row, &associations, viewer_account_id).await?;
    Ok(rest::account(&renderer.ctx, &facts))
}

pub async fn render_status(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
) -> AppResult<Value> {
    render_status_at(pool, redis, renderer, status_id, chrono::Utc::now()).await
}

pub async fn render_status_at(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let row = StatusRow::find(pool, status_id).await?;
    let doc = status_doc(pool, redis, renderer, &row, false, now).await?;
    Ok(render_rest(&doc))
}

pub fn status_doc<'a>(
    pool: &'a PgPool,
    redis: &'a mut ConnectionManager,
    renderer: &'a Renderer,
    row: &'a StatusRow,
    shallow: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Doc>> + Send + 'a>> {
    status_doc_for(pool, redis, renderer, row, shallow, None, now)
}

pub fn status_doc_for<'a>(
    pool: &'a PgPool,
    redis: &'a mut ConnectionManager,
    renderer: &'a Renderer,
    row: &'a StatusRow,
    shallow: bool,
    viewer: Option<&'a Viewer>,
    now: chrono::DateTime<chrono::Utc>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Doc>> + Send + 'a>> {
    status_doc_for_mode(
        pool,
        redis,
        renderer,
        row,
        StatusView {
            shallow,
            viewer,
            source_requested: false,
            now,
        },
    )
}

pub fn status_doc_for_source<'a>(
    pool: &'a PgPool,
    redis: &'a mut ConnectionManager,
    renderer: &'a Renderer,
    row: &'a StatusRow,
    shallow: bool,
    viewer: Option<&'a Viewer>,
    now: chrono::DateTime<chrono::Utc>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Doc>> + Send + 'a>> {
    status_doc_for_mode(
        pool,
        redis,
        renderer,
        row,
        StatusView {
            shallow,
            viewer,
            source_requested: true,
            now,
        },
    )
}

#[derive(Debug)]
pub struct Viewer {
    pub account_id: i64,
    now: chrono::DateTime<chrono::Utc>,
    filters: tokio::sync::OnceCell<Vec<CachedFilter>>,
}

impl Viewer {
    pub fn new(account_id: i64, now: chrono::DateTime<chrono::Utc>) -> Self {
        Self {
            account_id,
            now,
            filters: tokio::sync::OnceCell::new(),
        }
    }

    pub async fn filters(&self, pool: &PgPool) -> AppResult<&[CachedFilter]> {
        let filters = self
            .filters
            .get_or_try_init(|| {
                crate::models::custom_filter::cached_filters_for(
                    pool,
                    self.account_id,
                    self.now.timestamp(),
                )
            })
            .await?;
        Ok(filters)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct StatusView<'a> {
    pub shallow: bool,
    pub viewer: Option<&'a Viewer>,
    pub source_requested: bool,
    pub now: chrono::DateTime<chrono::Utc>,
}

fn status_doc_for_mode<'a>(
    pool: &'a PgPool,
    redis: &'a mut ConnectionManager,
    renderer: &'a Renderer,
    row: &'a StatusRow,
    view: StatusView<'a>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Doc>> + Send + 'a>> {
    Box::pin(async move {
        let facts = load_status(pool, redis, renderer, row, view).await?;
        Ok(rest::status(&renderer.ctx, &facts))
    })
}

async fn viewer_flags(
    pool: &PgPool,
    row: &StatusRow,
    viewer: &Viewer,
) -> AppResult<rest::ViewerFlags> {
    let interactions = account::status_interactions(
        pool,
        viewer.account_id,
        row.proper_id(),
        row.id,
        row.conversation_id,
    )
    .await?;
    let filtered = mapped_applied_custom_filter(pool, row, viewer.filters(pool).await?).await?;

    Ok(rest::ViewerFlags {
        favourited: interactions.favourited,
        reblogged: interactions.reblogged,
        muted: interactions.muted,
        bookmarked: interactions.bookmarked,
        pinned: interactions.pinned,
        filtered,
    })
}

async fn load_status(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    view: StatusView<'_>,
) -> AppResult<rest::Status> {
    let StatusView {
        viewer,
        source_requested,
        now,
        ..
    } = view;
    let viewer_account_id = viewer.map(|viewer| viewer.account_id);
    let decision = row.decision();
    let author = account::find(pool, row.account_id).await?;
    let stat = status_stat(pool, row.id).await?;

    let account_sensitized = author.sensitized_at.is_some();

    let viewer_is_author = viewer_account_id == Some(row.account_id);
    let show_application = user_shows_application(pool, row.account_id).await? || viewer_is_author;

    let viewer = match viewer {
        Some(viewer) => Some(viewer_flags(pool, row, viewer).await?),
        None => None,
    };

    let poll = load_poll(pool, redis, renderer, row, now).await?;
    let poll_options = poll.as_ref().map(|poll| poll.0.clone()).unwrap_or_default();

    let mentions = load_mentions(pool, renderer, row.id).await?;
    let emojis = load_emojis(
        pool,
        redis,
        renderer,
        &row.emojifiable_text(&poll_options),
        author.domain.as_deref(),
    )
    .await?;

    let quote_row = find_quote(pool, row.id).await?;
    let content =
        format_status_content_with(pool, redis, renderer, row, &author, &mentions, &quote_row)
            .await?;

    let original = match row.reblog_of_id {
        Some(reblog_of_id) => StatusRow::find_by_id(pool, reblog_of_id).await?,
        None => None,
    };
    let reblog = match &original {
        Some(original) => Some(status_doc_for_mode(pool, redis, renderer, original, view).await?),
        None => None,
    };

    let application = match row.application_id.filter(|_| show_application) {
        Some(application_id) => load_application(pool, application_id).await?,
        None => None,
    };

    let quote = match quote_row.as_ref().filter(|quote| quote.is_acceptable()) {
        Some(quote) => Some(build_quote(pool, redis, renderer, quote, view).await?),
        None => None,
    };

    let proper_decision = original.as_ref().unwrap_or(row).decision();
    let quote_policy = crate::app::lib::interaction_policy::InteractionPolicy::from_i64(
        proper_decision.quote_approval_policy,
    );
    let quote_approval = serde_json::json!({
        "automatic": quote_policy.automatic().as_keys(),
        "manual": quote_policy.manual().as_keys(),
        "current_user": proper_decision
            .quote_policy_for_account_db(pool, viewer_account_id)
            .await?
            .name(),
    });

    Ok(rest::Status {
        id: row.id,
        created_at: row.created_at.and_utc(),
        in_reply_to_id: row.in_reply_to_id,
        in_reply_to_account_id: row.in_reply_to_account_id,
        sensitive: row.sensitive,
        account_sensitized,
        spoiler_text: Some(row.spoiler_text.clone()),
        visibility: crate::models::status::Visibility::from_i32(row.visibility)
            .map(|visibility| visibility.name().to_owned())
            .unwrap_or_default(),
        limited_visibility: row.visibility == crate::models::status::Visibility::Limited.as_i32(),
        language: row.language.clone(),
        reference: status_ref(
            row,
            &author,
            load_conversation(pool, row.conversation_id).await?,
        ),
        replies_count: stat.replies_count,
        untrusted_reblogs_count: untrusted(stat.untrusted_reblogs_count, decision.is_local()),
        presenter_reblogs_count: None,
        reblogs_count: stat.reblogs_count,
        untrusted_favourites_count: untrusted(stat.untrusted_favourites_count, decision.is_local()),
        presenter_favourites_count: None,
        favourites_count: stat.favourites_count,
        presenter_quotes_count: None,
        quotes_count: stat.quotes_count,
        edited_at: row.edited_at.map(|time| time.and_utc()),
        viewer,
        viewer_is_author,
        is_reblog: row.reblog_of_id.is_some(),
        source_requested,
        content,
        text: source_requested.then(|| row.text.clone()),
        reblog,
        show_application,
        application,
        account: account_doc(pool, redis, renderer, &author, viewer_account_id).await?,
        media_attachments: load_media_attachments(pool, renderer, row).await?,
        mentions: mentions
            .iter()
            .map(|mention| rest::mention(&renderer.ctx, &mention.facts))
            .collect(),
        tags: load_tags(pool, renderer, row.id).await?,
        emojis,
        tagged_collections: load_tagged_collections(pool, renderer, row.id, viewer_account_id)
            .await?,
        quote,
        card: load_preview_card(pool, redis, renderer, row.id, viewer_account_id).await?,
        poll: poll.map(|poll| poll.1),
        quote_approval,
    })
}

pub async fn format_status_content(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
) -> AppResult<String> {
    let author = account::find(pool, row.account_id).await?;
    let mentions = load_mentions(pool, renderer, row.id).await?;
    let quote = find_quote(pool, row.id).await?;
    format_status_content_with(pool, redis, renderer, row, &author, &mentions, &quote).await
}

pub async fn rss_status_content(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
) -> AppResult<String> {
    let author = account::find(pool, row.account_id).await?;
    let mentions = load_mentions(pool, renderer, row.id).await?;
    let quote = find_quote(pool, row.id).await?;
    let poll = match row.poll_id {
        Some(id) => crate::models::poll::PollRow::find_optional(pool, id)
            .await?
            .map(|poll| formatting_helper::Poll {
                multiple: poll.multiple,
                options: poll.options,
            }),
        None => None,
    };
    let emojis = load_emojis(pool, redis, renderer, &row.text, author.domain.as_deref()).await?;
    let custom_emojis = emojis
        .iter()
        .filter_map(|emoji| {
            let shortcode = emoji.shortcode.clone()?;
            Some(crate::app::lib::emoji_formatter::CustomEmoji {
                shortcode,
                original_url: emoji.url.clone(),
                static_url: emoji.static_url.clone(),
            })
        })
        .collect::<Vec<_>>();
    let mut facts = formatting_helper::StatusContent {
        text: row.text.clone(),
        local: row.is_local(),
        quoted_status_url: None,
        preloaded_accounts: mentions
            .iter()
            .map(|mention| mention.formatter_account.clone())
            .collect(),
        spoiler_text: row.spoiler_text.clone(),
        poll,
    };
    if let Some(quote) = quote {
        if let Some(id) = quote.quoted_status_id {
            if let Some(quoted) = StatusRow::find_by_id(pool, id).await? {
                let quoted_author = account::find(pool, quoted.account_id).await?;
                let target = status_target(&quoted, &quoted_author);
                facts.quoted_status_url = renderer
                    .ctx
                    .uris
                    .url_for(&target)
                    .or_else(|| renderer.ctx.uri_for(&target));
            }
        }
    }
    with_resolved_mentions(pool, redis, renderer, move |context| {
        formatting_helper::rss_status_content_format(
            &facts,
            &custom_emojis,
            "Content warning:",
            context,
        )
    })
    .await
}

async fn format_status_content_with(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    author: &AccountRow,
    mentions: &[LoadedMention],
    quote: &Option<QuoteRow>,
) -> AppResult<String> {
    let mut preloaded = vec![formatter_account(renderer, author)];
    for mention in mentions {
        preloaded.push(mention.formatter_account.clone());
    }
    let quoted_status_url = match quote {
        Some(quote) => match quote.quoted_status_id {
            Some(quoted_id) => match StatusRow::find_by_id(pool, quoted_id).await? {
                Some(quoted) => {
                    let quoted_author = account::find(pool, quoted.account_id).await?;
                    let target = status_target(&quoted, &quoted_author);
                    renderer
                        .ctx
                        .uris
                        .url_for(&target)
                        .or_else(|| renderer.ctx.uri_for(&target))
                }
                None => None,
            },
            None => None,
        },
        None => None,
    };
    let facts = formatting_helper::StatusContent {
        text: row.text.clone(),
        local: row.is_local(),
        quoted_status_url,
        preloaded_accounts: preloaded,
        spoiler_text: row.spoiler_text.clone(),
        poll: None,
    };
    with_resolved_mentions(pool, redis, renderer, move |context| {
        formatting_helper::status_content_format(&facts, context).into_string()
    })
    .await
}

fn untrusted(value: Option<i64>, local: bool) -> Option<i64> {
    if local {
        None
    } else {
        value
    }
}

async fn status_stat(
    pool: &PgPool,
    status_id: i64,
) -> AppResult<crate::models::status::StatusStat> {
    Ok(sqlx::query_as::<_, crate::models::status::StatusStat>(
        "SELECT replies_count, reblogs_count, favourites_count, quotes_count, \
                untrusted_reblogs_count, untrusted_favourites_count \
         FROM status_stats WHERE status_id = $1",
    )
    .bind(status_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

fn formatter_account(renderer: &Renderer, row: &AccountRow) -> text_formatter::Account {
    let reference = account_ref(row);
    text_formatter::Account {
        username: row.username.clone(),
        domain: row.domain.clone(),
        pretty_acct: row.decision(false).pretty_acct(),
        url: renderer
            .ctx
            .uris
            .url_for(&Target::Account(reference))
            .unwrap_or_default(),
    }
}

fn status_target(row: &StatusRow, author: &AccountRow) -> Target {
    Target::Status(status_ref(row, author, None))
}

pub fn status_ref(
    row: &StatusRow,
    author: &AccountRow,
    conversation: Option<ConversationRef>,
) -> StatusRef {
    let decision = row.decision();
    StatusRef {
        id: row.id,
        account: account_ref(author),
        local: decision.is_local(),
        reblog: row.reblog_of_id.is_some(),
        object_type: if decision.is_reply() {
            ObjectType::Comment
        } else {
            ObjectType::Note
        },
        uri: row.uri.clone(),
        url: row.url.clone(),
        conversation,
    }
}

pub async fn load_conversation(
    pool: &PgPool,
    conversation_id: Option<i64>,
) -> AppResult<Option<ConversationRef>> {
    let Some(conversation_id) = conversation_id else {
        return Ok(None);
    };
    let row = sqlx::query_as::<_, (Option<i64>, Option<i64>, Option<String>)>(
        "SELECT parent_account_id, parent_status_id, uri FROM conversations WHERE id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(parent_account_id, parent_status_id, uri)| ConversationRef {
            parent_account_id,
            parent_status_id,
            uri,
        },
    ))
}

async fn user_shows_application(pool: &PgPool, account_id: i64) -> AppResult<bool> {
    Ok(
        crate::models::user_settings::UserSettings::load_for_account(pool, account_id)
            .await?
            .and_then(|settings| settings.get("show_application").ok())
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
    )
}

struct LoadedMention {
    facts: rest::Mention,
    formatter_account: text_formatter::Account,
}

async fn load_mentions(
    pool: &PgPool,
    renderer: &Renderer,
    status_id: i64,
) -> AppResult<Vec<LoadedMention>> {
    let account_ids = sqlx::query_scalar::<_, i64>(
        "SELECT account_id FROM mentions \
         WHERE status_id = $1 AND silent = FALSE ORDER BY id ASC",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(account_ids.len());
    for account in account::find_by_ids(pool, &account_ids).await? {
        let reference = account_ref(&account);
        out.push(LoadedMention {
            facts: rest::Mention {
                account_id: account.id,
                username: Some(account.decision(false).pretty_username()),
                account: reference.clone(),
                acct: account.decision(false).pretty_acct(),
            },
            formatter_account: formatter_account(renderer, &account),
        });
    }
    Ok(out)
}

async fn load_tags(pool: &PgPool, renderer: &Renderer, status_id: i64) -> AppResult<Vec<Doc>> {
    let names = sqlx::query_scalar::<_, String>(
        "SELECT tags.name FROM statuses_tags \
         JOIN tags ON tags.id = statuses_tags.tag_id \
         WHERE statuses_tags.status_id = $1 ORDER BY tags.id ASC",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;
    Ok(names
        .into_iter()
        .map(|name| rest::tag(&renderer.ctx, &rest::Tag { name: Some(name) }))
        .collect())
}

pub async fn load_media_attachments(
    pool: &PgPool,
    renderer: &Renderer,
    row: &StatusRow,
) -> AppResult<Vec<Doc>> {
    let mut ordered = MediaAttachmentRow::for_status(pool, row.id).await?;
    let discarded = row.deleted_at.is_some();
    if let Some(order) = &row.ordered_media_attachment_ids {
        ordered = order
            .iter()
            .filter_map(|wanted| {
                ordered
                    .iter()
                    .find(|attachment| attachment.id == *wanted)
                    .cloned()
            })
            .collect();
    }
    ordered.truncate(crate::models::status::MEDIA_ATTACHMENTS_LIMIT);

    let mut docs = Vec::with_capacity(ordered.len());
    for attachment in &ordered {
        let on_hold = attachment.is_on_hold_given(pool, discarded).await?;
        docs.push(rest::media_attachment(
            &renderer.ctx,
            &attachment.facts(&renderer.paperclip, on_hold),
        ));
    }
    Ok(docs)
}

pub async fn render_poll(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    poll_id: i64,
    viewer_account_id: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let poll = crate::models::poll::PollRow::find(pool, poll_id).await?;
    let author = account::find(pool, poll.account_id).await?;
    let facts = poll.decision(!author.is_local());
    let epoch = now.timestamp() as f64;

    let emojis = load_emojis(
        pool,
        redis,
        renderer,
        &poll.options.join(" "),
        author.domain.as_deref(),
    )
    .await?;

    let viewer = match viewer_account_id {
        Some(account_id) => Some(rest::PollViewer {
            voted: poll.voted(pool, account_id).await?,
            own_votes: poll
                .own_votes(pool, account_id)
                .await?
                .into_iter()
                .map(i64::from)
                .collect(),
        }),
        None => None,
    };

    Ok(render_rest(&rest::poll(
        &renderer.ctx,
        &rest::Poll {
            id: poll.id,
            expires_at: poll.expires_at.map(|time| time.and_utc()),
            expired: facts.expired(epoch),
            multiple: poll.multiple,
            votes_count: poll.votes_count,
            voters_count: poll.voters_count,
            options: facts
                .loaded_options(epoch)
                .into_iter()
                .map(|option| rest::PollOption {
                    title: Some(option.title),
                    votes_count: option.votes_count,
                })
                .collect(),
            emojis,
            viewer,
        },
    )))
}

async fn load_poll(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &StatusRow,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<(Vec<String>, Doc)>> {
    let Some(poll_id) = row.poll_id else {
        return Ok(None);
    };
    let Some(poll) = crate::models::poll::PollRow::find_optional(pool, poll_id).await? else {
        return Ok(None);
    };

    let author = account::find(pool, poll.account_id).await?;
    let facts = poll.decision(!author.is_local());
    let now = now.timestamp() as f64;
    let options = poll.options.clone();

    let emojis = load_emojis(
        pool,
        redis,
        renderer,
        &options.join(" "),
        author.domain.as_deref(),
    )
    .await?;

    let doc = rest::poll(
        &renderer.ctx,
        &rest::Poll {
            id: poll.id,
            expires_at: poll.expires_at.map(|time| time.and_utc()),
            expired: facts.expired(now),
            multiple: poll.multiple,
            votes_count: poll.votes_count,
            voters_count: poll.voters_count,
            options: facts
                .loaded_options(now)
                .into_iter()
                .map(|option| rest::PollOption {
                    title: Some(option.title),
                    votes_count: option.votes_count,
                })
                .collect(),
            emojis,
            viewer: None,
        },
    );
    Ok(Some((options, doc)))
}

async fn load_application(pool: &PgPool, application_id: i64) -> AppResult<Option<Doc>> {
    let row = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT name, website FROM oauth_applications WHERE id = $1",
    )
    .bind(application_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(name, website)| rest::application(&rest::Application { name, website })))
}

pub async fn mapped_applied_custom_filter(
    pool: &PgPool,
    row: &StatusRow,
    filters: &[CachedFilter],
) -> AppResult<Vec<Doc>> {
    if filters.is_empty() {
        return Ok(Vec::new());
    }

    let proper = if let Some(reblog_of_id) = row.reblog_of_id {
        StatusRow::find_by_id(pool, reblog_of_id)
            .await?
            .unwrap_or_else(|| row.clone())
    } else {
        row.clone()
    };
    let searchable_text = searchable_text_for(pool, &proper).await?;

    let results = crate::models::custom_filter::apply_cached_filters(
        filters,
        &crate::models::custom_filter::Status {
            id: row.id,
            reblog_of_id: row.reblog_of_id,
            searchable_text,
        },
    );

    let mut out = Vec::with_capacity(results.len());
    for result in results {
        let Some(filter) = filters.iter().find(|filter| filter.id == result.filter_id) else {
            continue;
        };
        out.push(serialized_filter(filter, &result));
    }
    Ok(out)
}

pub async fn mapped_applied_custom_filter_json(
    pool: &PgPool,
    row: &StatusRow,
    filters: &[CachedFilter],
) -> AppResult<Value> {
    Ok(Value::Array(
        mapped_applied_custom_filter(pool, row, filters)
            .await?
            .iter()
            .map(render_rest)
            .collect(),
    ))
}

pub async fn searchable_text_for(pool: &PgPool, row: &StatusRow) -> AppResult<String> {
    let poll_options: Option<Vec<String>> = match row.poll_id {
        Some(poll_id) => {
            sqlx::query_scalar("SELECT options FROM polls WHERE id = $1")
                .bind(poll_id)
                .fetch_optional(pool)
                .await?
        }
        None => None,
    };
    let media_descriptions: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT description FROM media_attachments WHERE status_id = $1 ORDER BY id ASC",
    )
    .bind(row.id)
    .fetch_all(pool)
    .await?;

    Ok(
        crate::models::concerns::status::search_concern::searchable_text(
            &row.spoiler_text,
            &row.text,
            row.decision().is_local(),
            poll_options.as_deref(),
            &media_descriptions,
        ),
    )
}

fn serialized_filter(
    filter: &crate::models::custom_filter::CachedFilter,
    result: &crate::models::custom_filter::FilterResult,
) -> Doc {
    let nested = crate::app::serializers::rest_serializer::filter(
        &crate::app::serializers::rest_serializer::Filter {
            id: filter.id,
            title: Some(filter.title.clone()),
            context: filter.context.clone(),
            expires_at: filter
                .expires_at
                .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0)),
            filter_action: Some(filter.action.name().to_owned()),
            rules: None,
        },
    );
    let presenter = crate::app::presenters::filter_result_presenter::FilterResult::from_match(
        nested,
        &result.keyword_matches,
        &result.status_matches,
    );
    crate::app::serializers::rest_serializer::filter_result(&presenter)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct QuoteRow {
    pub id: i64,
    pub state: i32,
    pub legacy: bool,
    pub quoted_status_id: Option<i64>,
}

pub const QUOTE_STATES: [&str; 5] = ["pending", "accepted", "rejected", "revoked", "deleted"];
const QUOTE_ACCEPTED: i32 = 1;

impl QuoteRow {
    pub fn is_accepted(&self) -> bool {
        self.state == QUOTE_ACCEPTED
    }

    pub fn is_acceptable(&self) -> bool {
        self.is_accepted() || !self.legacy
    }

    pub fn state_name(&self) -> String {
        QUOTE_STATES
            .get(self.state as usize)
            .copied()
            .unwrap_or_default()
            .to_owned()
    }
}

pub async fn find_quote(pool: &PgPool, status_id: i64) -> AppResult<Option<QuoteRow>> {
    Ok(sqlx::query_as::<_, QuoteRow>(
        "SELECT id, state, legacy, quoted_status_id FROM quotes WHERE status_id = $1 LIMIT 1",
    )
    .bind(status_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn build_quote(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    quote: &QuoteRow,
    view: StatusView<'_>,
) -> AppResult<Doc> {
    let StatusView {
        shallow,
        viewer,
        source_requested,
        ..
    } = view;
    let quoted = match quote.quoted_status_id {
        Some(id) => StatusRow::find_by_id(pool, id).await?,
        None => None,
    };

    let base = rest::QuoteState {
        state: quote.state_name(),
        accepted: quote.is_accepted(),
        quoted_status_present: quoted.is_some(),
        quoted_status_reblog: quoted
            .as_ref()
            .is_some_and(|quoted| quoted.reblog_of_id.is_some()),
        source_requested,
        filter_state: match &quoted {
            Some(quoted) => match viewer {
                Some(viewer) => {
                    crate::app::lib::status_cache_hydrator::filter_state_for_quote(
                        pool,
                        quoted,
                        viewer.account_id,
                    )
                    .await?
                }
                None => anonymous_filter_state_for_quote(pool, quoted).await?,
            },
            None => None,
        },
    };

    if shallow {
        Ok(rest::shallow_quote(
            &base,
            quoted.as_ref().map(|quoted| quoted.id.to_string()),
        ))
    } else {
        let nested = match &quoted {
            Some(quoted) => Some(
                status_doc_for_mode(
                    pool,
                    redis,
                    renderer,
                    quoted,
                    StatusView {
                        shallow: true,
                        ..view
                    },
                )
                .await?,
            ),
            None => None,
        };
        Ok(rest::quote(&base, nested))
    }
}

async fn anonymous_filter_state_for_quote(
    pool: &PgPool,
    quoted: &StatusRow,
) -> AppResult<Option<String>> {
    let author = account::find(pool, quoted.account_id).await?;
    let policy =
        crate::policies::status_policy::StatusPolicyFacts::load(pool, quoted.id, None).await?;
    let facts = crate::policies::status_policy::StatusFilterFacts {
        policy: &policy,
        author_silenced: author.decision(false).is_silenced(),
        viewer_domain_blocks_author: false,
        viewer_mutes_author: false,
    };
    Ok(facts.filter_state_for_quote().map(str::to_owned))
}

async fn load_preview_card(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Option<Doc>> {
    let join: Option<(i64, Option<String>)> = sqlx::query_as(
        "SELECT preview_card_id, url FROM preview_cards_statuses WHERE status_id = $1 LIMIT 1",
    )
    .bind(status_id)
    .fetch_optional(pool)
    .await?;
    let Some((card_id, join_url)) = join else {
        return Ok(None);
    };
    let card = crate::models::preview_card::PreviewCard::find(pool, card_id).await?;
    let facts = preview_card_facts(
        pool,
        redis,
        renderer,
        &card,
        join_url.unwrap_or_default(),
        viewer_account_id.map(|account_id| {
            card.unverified_author_account_id.is_some()
                && card.unverified_author_account_id == Some(account_id)
        }),
    )
    .await?;

    Ok(Some(rest::preview_card(&renderer.ctx, &facts)))
}

pub async fn preview_card_facts(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    card: &crate::models::preview_card::PreviewCard,
    original_url: String,
    missing_attribution: Option<bool>,
) -> AppResult<rest::PreviewCard> {
    let mut authors = Vec::new();
    for author in card.authors() {
        let account = match author.account_id {
            Some(account_id) => match account::find_by_id(pool, account_id).await? {
                Some(row) => Some(account_doc(pool, redis, renderer, &row, None).await?),
                None => None,
            },
            None => None,
        };
        authors.push(rest::PreviewCardAuthor {
            name: author.name,
            url: author.url,
            account,
        });
    }

    Ok(rest::PreviewCard {
        original_url,
        fallback_url: card.url.clone(),
        title: card.title.clone(),
        description: card.description.clone(),
        language: card.language.clone(),
        kind: card
            .card_type()
            .map(|kind| kind.name().to_owned())
            .unwrap_or_default(),
        author_name: card.author_name.clone(),
        author_url: card.author_url.clone(),
        provider_name: card.provider_name.clone(),
        provider_url: card.provider_url.clone(),
        html: card.html.clone(),
        width: i64::from(card.width),
        height: i64::from(card.height),
        image: card.image_file_name.as_ref().map(|_| {
            let attachment = card.image_attachment();
            attachment
                .url(&renderer.paperclip, Some("original"), Default::default())
                .unwrap_or_default()
        }),
        image_description: card.image_description.clone(),
        embed_url: card.embed_url.clone(),
        blurhash: card.blurhash.clone(),
        published_at: card.published_at.map(|time| time.and_utc()),
        authors,
        missing_attribution,
    })
}

pub async fn tag_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    tag_id: i64,
    viewer_account_id: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<Doc>> {
    let row = crate::models::tag::TagRow::find(pool, tag_id).await?;
    let history = crate::models::trends_history::History::new("tags", row.id)
        .as_json(redis, now)
        .await?;

    let viewer = match viewer_account_id {
        None => None,
        Some(account_id) => Some(rest::TagViewer {
            following: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM tag_follows WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(row.id)
            .bind(account_id)
            .fetch_one(pool)
            .await?,
            featuring: sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM featured_tags WHERE tag_id=$1 AND account_id=$2)",
            )
            .bind(row.id)
            .bind(account_id)
            .fetch_one(pool)
            .await?,
        }),
    };

    Ok(Some(rest::full_tag(
        &renderer.ctx,
        &rest::FullTag {
            id: row.id,
            display_name: Some(row.display_name().to_owned()),
            name: row.name.clone(),
            history,
            viewer,
        },
    )))
}

pub async fn collection_doc(
    pool: &PgPool,
    renderer: &Renderer,
    collection_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Option<Doc>> {
    load_collection(pool, renderer, collection_id, viewer_account_id).await
}

async fn load_collection(
    pool: &PgPool,
    renderer: &Renderer,
    collection_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Option<Doc>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        account_id: i64,
        name: String,
        description: Option<String>,
        description_html: Option<String>,
        discoverable: bool,
        language: Option<String>,
        local: bool,
        sensitive: bool,
        tag_id: Option<i64>,
        uri: Option<String>,
        url: Option<String>,
        created_at: chrono::NaiveDateTime,
        updated_at: chrono::NaiveDateTime,
    }

    let Some(row) = sqlx::query_as::<_, Row>(
        "SELECT id, account_id, name, description, description_html, discoverable, language, \
                local, sensitive, tag_id, uri, url, created_at, updated_at \
         FROM collections WHERE id = $1",
    )
    .bind(collection_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };

    let collection_account = match account::find_by_id(pool, row.account_id).await? {
        Some(curator) => account_ref(&curator),
        None => AccountRef::default(),
    };

    let tag = match row.tag_id {
        Some(tag_id) => sqlx::query_scalar::<_, String>("SELECT name FROM tags WHERE id = $1")
            .bind(tag_id)
            .fetch_optional(pool)
            .await?
            .map(|name| rest::tag(&renderer.ctx, &rest::Tag { name: Some(name) })),
        None => None,
    };

    Ok(Some(rest::collection(
        &renderer.ctx,
        &rest::Collection {
            id: row.id,
            reference: crate::app::serializers::ap_serializer::CollectionRef {
                id: row.id,
                account_id: row.account_id,
                account: collection_account,
                local: row.local,
                uri: row.uri.clone(),
                url: row.url.clone(),
            },
            name: Some(row.name),
            local: row.local,
            description: row.description,
            description_html: row.description_html,
            language: row.language,
            account_id: row.account_id,
            sensitive: row.sensitive,
            discoverable: row.discoverable,
            created_at: row.created_at.and_utc(),
            updated_at: row.updated_at.and_utc(),
            tag,
            items: load_collection_items(pool, row.id, row.account_id, viewer_account_id).await?,
        },
    )))
}

pub async fn load_collection_items(
    pool: &PgPool,
    collection_id: i64,
    owner_account_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Vec<Doc>> {
    let rows = crate::models::collection_item::CollectionItem::for_viewer(
        pool,
        collection_id,
        owner_account_id,
        viewer_account_id,
    )
    .await?;
    Ok(rows.iter().map(collection_item_doc).collect())
}

pub fn collection_item_doc(row: &crate::models::collection_item::CollectionItem) -> Doc {
    rest::collection_item(&rest::CollectionItem {
        id: row.id,
        state: crate::models::collection_item::State::from_i32(row.state)
            .map(|state| state.name().to_owned()),
        created_at: row.created_at.and_utc(),
        account_id: row.account_id,
        accepted_or_pending: matches!(row.state, 0 | 1),
    })
}

async fn load_tagged_collections(
    pool: &PgPool,
    renderer: &Renderer,
    status_id: i64,
    viewer_account_id: Option<i64>,
) -> AppResult<Vec<Doc>> {
    let ids = sqlx::query_scalar::<_, i64>(
        "SELECT object_id FROM tagged_objects \
         WHERE status_id = $1 AND ap_type = 'FeaturedCollection' AND object_id IS NOT NULL \
           AND object_type = 'Collection' \
         ORDER BY id ASC",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::new();
    for id in ids {
        if let Some(doc) = load_collection(pool, renderer, id, viewer_account_id).await? {
            out.push(doc);
        }
    }
    Ok(out)
}

pub async fn render_notification(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    notification_id: i64,
    recipient_account_id: i64,
    supported_notification_types: Option<Vec<String>>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let row = crate::models::notification::NotificationRow::find(pool, notification_id).await?;
    let recipient = Viewer::new(recipient_account_id, now);
    let doc = notification_doc(
        pool,
        redis,
        renderer,
        &row,
        &recipient,
        supported_notification_types,
        now,
    )
    .await?;
    Ok(render_rest(&doc))
}

pub async fn notification_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &crate::models::notification::NotificationRow,
    recipient: &Viewer,
    supported_notification_types: Option<Vec<String>>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Doc> {
    use crate::models::notification::NotificationType;

    let resolved = row.resolved_type();
    let kind = match &resolved {
        Some(NotificationType::Known(known)) => known.name().to_owned(),
        Some(NotificationType::Other(name)) => name.clone(),
        None => {
            return Err(crate::error::AppError::Validation(
                "Notification type is missing".to_owned(),
            ));
        }
    };

    let account = match account::find_by_id(pool, row.from_account_id).await? {
        Some(from_account) => Some(
            account_doc(
                pool,
                redis,
                renderer,
                &from_account,
                Some(recipient.account_id),
            )
            .await?,
        ),
        None => None,
    };

    let extras = crate::app::serializers::notification_extras::load(
        pool,
        redis,
        renderer,
        row,
        &kind,
        supported_notification_types.clone(),
        1,
    )
    .await?;

    let status_type = crate::app::serializers::rest_serializer::notification_status_type(&kind);
    let status = if status_type {
        match row.target_status_id(pool).await? {
            Some(status_id) => match StatusRow::find_by_id(pool, status_id).await? {
                Some(target) => Some(
                    status_doc_for(pool, redis, renderer, &target, false, Some(recipient), now)
                        .await?,
                ),
                None => None,
            },
            None => None,
        }
    } else {
        None
    };

    Ok(rest::notification(&rest::Notification {
        id: row.id,
        kind,
        created_at: row.created_at.and_utc(),
        group_key: row.group_key.clone(),
        filtered: row.filtered,
        supported_notification_types,
        fallback: extras.fallback,
        event_present: extras.event_present,
        report_present: extras.report_present,
        collection_present: extras.collection_present,
        account,
        status,
        report: extras.report,
        event: extras.event,
        moderation_warning: extras.moderation_warning,
        collection: extras.collection,
    }))
}

pub fn reaction_doc(
    renderer: &Renderer,
    reaction: &announcement::Reaction,
    viewer_account_id: Option<i64>,
) -> Doc {
    rest::reaction(
        &renderer.ctx,
        &rest::Reaction {
            name: Some(reaction.name.clone()),
            count: reaction.count,
            me: viewer_account_id.map(|_| reaction.me),
            custom_emoji: reaction.custom_emoji.as_ref().map(|row| {
                let facts = emoji_facts(renderer, row);
                rest::ReactionEmoji {
                    url: facts.url,
                    static_url: facts.static_url,
                }
            }),
        },
    )
}

pub fn render_reaction(
    renderer: &Renderer,
    reaction: &announcement::Reaction,
    viewer_account_id: Option<i64>,
) -> Value {
    render_rest(&reaction_doc(renderer, reaction, viewer_account_id))
}

pub async fn render_conversation(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_conversation_id: i64,
    viewer_account_id: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let record = crate::models::account_conversation::AccountConversation::find(
        pool,
        account_conversation_id,
    )
    .await?;
    let viewer = viewer_account_id.map(|account_id| Viewer::new(account_id, now));
    let doc = conversation_doc(pool, redis, renderer, &record, viewer.as_ref(), now).await?;
    Ok(render_rest(&doc))
}

pub async fn conversation_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    record: &crate::models::account_conversation::AccountConversation,
    viewer: Option<&Viewer>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Doc> {
    let viewer_account_id = viewer.map(|viewer| viewer.account_id);
    let mut accounts = Vec::new();
    for row in account::find_many(pool, &record.participant_accounts(pool).await?).await? {
        accounts.push(account_doc(pool, redis, renderer, &row, viewer_account_id).await?);
    }

    let last_status = match record.last_status_id {
        Some(status_id) => {
            match StatusRow::find_by_id(pool, status_id)
                .await?
                .filter(|row| row.deleted_at.is_none())
            {
                Some(row) => {
                    Some(status_doc_for(pool, redis, renderer, &row, false, viewer, now).await?)
                }
                None => None,
            }
        }
        None => None,
    };

    Ok(rest::conversation(&rest::Conversation {
        id: record.id,
        unread: record.unread,
        accounts,
        last_status,
    }))
}

pub async fn render_announcement(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    announcement_id: i64,
    viewer_account_id: Option<i64>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Value> {
    let record = Announcement::find(pool, announcement_id).await?;
    let viewer = viewer_account_id.map(|account_id| Viewer::new(account_id, now));
    let doc = announcement_doc(pool, redis, renderer, &record, viewer.as_ref(), now).await?;
    Ok(render_rest(&doc))
}

pub async fn announcement_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    record: &Announcement,
    viewer: Option<&Viewer>,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Doc> {
    let viewer_account_id = viewer.map(|viewer| viewer.account_id);
    let text = record.text.clone();
    let content = with_resolved_mentions(pool, redis, renderer, move |context| {
        formatting_helper::linkify(&text, text_formatter::Options::new(), context).into_string()
    })
    .await?;

    let read = match viewer_account_id {
        Some(account_id) => Some(AnnouncementMute::exists_for(pool, account_id, record.id).await?),
        None => None,
    };

    let mentions = record
        .mentions(pool, redis, &renderer.tag_manager)
        .await?
        .into_iter()
        .map(|mention| rest::AnnouncementMention {
            id: mention.id,
            username: mention.pretty_username(),
            acct: mention.pretty_acct(),
            account: mention.to_account_ref(),
        })
        .collect();

    let mut statuses = Vec::new();
    for row in record.statuses(pool).await? {
        statuses.push(status_doc_for(pool, redis, renderer, &row, false, viewer, now).await?);
    }

    let tags = record
        .tags_indexed(pool, redis)
        .await?
        .into_iter()
        .map(|tag| {
            rest::tag(
                &renderer.ctx,
                &rest::Tag {
                    name: Some(tag.name),
                },
            )
        })
        .collect();

    let emojis = load_emojis(pool, redis, renderer, &record.text, None)
        .await?
        .iter()
        .map(|facts| rest::custom_emoji(&renderer.ctx, facts))
        .collect();

    // `Announcement#reactions` is empty while reactions are not allowed.
    let reactions_allowed =
        crate::models::announcement::reactions_allowed(crate::config::env::process());
    let reactions = if reactions_allowed {
        record
            .reactions(pool, viewer_account_id)
            .await?
            .iter()
            .map(|reaction| reaction_doc(renderer, reaction, viewer_account_id))
            .collect()
    } else {
        Vec::new()
    };

    Ok(rest::announcement(
        &renderer.ctx,
        &rest::Announcement {
            id: record.id,
            content,
            starts_at: record.starts_at.map(|time| time.and_utc()),
            ends_at: record.ends_at.map(|time| time.and_utc()),
            all_day: record.all_day,
            published_at: record.published_at.map(|time| time.and_utc()),
            updated_at: Some(record.updated_at.and_utc()),
            reactions_allowed,
            read,
            mentions,
            statuses,
            tags,
            emojis,
            reactions,
        },
    ))
}
