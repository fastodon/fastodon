use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use redis::AsyncCommands;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow, MediaKind};
use crate::models::concerns::attachmentable::Storage;
use crate::models::concerns::remotable;
use crate::models::keypair::{self, PublicKeyRecord};

pub const MAX_PUBLIC_KEYS: usize = 10;

pub const MAX_PROFILE_FIELDS: usize = 50;

pub const SUBDOMAINS_RATELIMIT: i64 = 10;

pub const DISCOVERIES_PER_REQUEST: i64 = 400;

pub const PROCESSING_DELAY_MIN: i64 = 30;

pub const PROCESSING_DELAY_MAX: i64 = 600;

pub const VERIFY_DELAY: i64 = 600;

pub const VALID_URI_SCHEMES: [&str; 2] = ["http", "https"];

const AVATAR_LIMIT: usize = crate::models::account::AVATAR_LIMIT as usize;

const HEADER_LIMIT: usize = crate::models::account::HEADER_LIMIT as usize;

const LOCK_AUTORELEASE: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub only_key: bool,
    pub verified_webfinger: bool,
    pub signed_with_known_key: bool,
    pub request_id: Option<String>,
}

pub use crate::app::services::activitypub_context::Context;

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    username: &str,
    domain: &str,
    json: &Value,
    options: &Options,
) -> AppResult<Option<AccountRow>> {
    let mut resolved_username = username.to_owned();
    let mut resolved_domain = domain.to_owned();
    let mut resolved_options = options.clone();
    let uri = json
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    if !options.only_key && !options.verified_webfinger {
        let mut extracted = json
            .get("webfinger")
            .and_then(Value::as_str)
            .map(crate::app::services::activitypub_fetch_remote_actor_service::split_acct);
        if extracted.as_ref().is_none_or(|(username, domain)| {
            username.as_deref().is_none_or(str::is_empty)
                || domain.as_deref().is_none_or(str::is_empty)
        }) {
            extracted = Some((
                json.get("preferredUsername")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                crate::vendor::addressable_uri::Uri::parse_str(&uri)
                    .ok()
                    .and_then(|parsed| parsed.normalized_host()),
            ));
        }
        if let Some((Some(extracted_username), Some(extracted_domain))) = extracted {
            resolved_username = extracted_username;
            resolved_domain = extracted_domain;
        } else {
            return Ok(None);
        }
        if crate::app::services::activitypub_fetch_remote_actor_service::check_webfinger(
            context,
            &uri,
            &mut resolved_username,
            &mut resolved_domain,
        )
        .await?
        .is_err()
        {
            return Ok(None);
        }
        resolved_options.verified_webfinger = true;
    }

    if json.get("inbox").is_none_or(blank)
        || crate::app::helpers::json_ld_helper::unsupported_uri_scheme(
            json.get("id").and_then(Value::as_str),
        )
        || crate::app::helpers::domain_control_helper::domain_not_allowed_db(
            context.pool,
            context.config,
            &resolved_domain,
        )
        .await?
    {
        return Ok(None);
    }

    let normalized_domain =
        crate::vendor::addressable_host::normalize_domain(Some(&resolved_domain))
            .ok()
            .flatten();
    let request_id = resolved_options.request_id.clone().unwrap_or_else(|| {
        format!(
            "{}-{}@{}",
            context.now.timestamp(),
            resolved_username,
            resolved_domain
        )
    });

    let mut state = State {
        uri,
        username: resolved_username,
        domain: normalized_domain,
        request_id,
        old_public_keys: Vec::new(),
        old_protocol: None,
        suspension_changed: false,
        uri_changed: false,
        domain_block: None,
        signer: None,
        staged: Vec::new(),
        replaced: Vec::new(),
    };

    let mut locked_redis = context.redis.clone();
    let lock_name = format!("process_account:{}", state.uri);
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &lock_name,
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || locked(context, storage, json, &resolved_options, &mut state),
    )
    .await?;

    let Some(mut account) = outcome.transpose()?.flatten() else {
        return Ok(None);
    };

    if state
        .old_protocol
        .is_some_and(|old| old != account.protocol)
    {
        workers::perform_async(
            context.redis,
            workers::activitypub_post_upgrade(),
            vec![Value::from(account.domain.clone())],
        )
        .await?;
    }

    let all_keys_changed = all_public_keys_changed(context.pool, &state, &account).await?;
    if state.uri_changed || (all_keys_changed && !resolved_options.signed_with_known_key) {
        workers::perform_async(
            context.redis,
            workers::refollow(),
            vec![Value::from(account.id)],
        )
        .await?;
    }
    if all_keys_changed {
        sqlx::query("DELETE FROM tombstones WHERE account_id = $1")
            .bind(account.id)
            .execute(context.pool)
            .await?;
    }

    if state.suspension_changed {
        let worker = if account.decision(false).is_suspended() {
            workers::admin_suspension()
        } else {
            workers::admin_unsuspension()
        };
        workers::perform_async(context.redis, worker, vec![Value::from(account.id)]).await?;
    }

    if !resolved_options.only_key && !account.decision(false).is_suspended() {
        if !json.get("featured").is_none_or(blank) {
            workers::perform_async(
                context.redis,
                workers::activitypub_synchronize_featured_collection(),
                vec![
                    Value::from(account.id),
                    serde_json::json!({
                        "hashtag": json.get("featuredTags").is_none_or(blank),
                        "collection": json.get("featured").cloned().unwrap_or(Value::Null),
                        "request_id": state.request_id,
                    }),
                ],
            )
            .await?;
        }
        if !json.get("featuredTags").is_none_or(blank) {
            workers::perform_async(
                context.redis,
                workers::activitypub_synchronize_featured_tags_collection(),
                vec![
                    Value::from(account.id),
                    json.get("featuredTags").cloned().unwrap_or(Value::Null),
                ],
            )
            .await?;
        }
        if !json.get("featuredCollections").is_none_or(blank) {
            workers::perform_async(
                context.redis,
                workers::activitypub_synchronize_featured_collections_collection(),
                vec![
                    Value::from(account.id),
                    Value::from(state.request_id.clone()),
                ],
            )
            .await?;
        }
        if account
            .fields()
            .iter()
            .any(crate::models::account_field::Field::requires_verification)
        {
            workers::perform_in(
                context.redis,
                workers::verify_account_links(),
                crate::vendor::secure_random::random_below(VERIFY_DELAY) as f64,
                vec![Value::from(account.id)],
            )
            .await?;
        }
    }

    for attachment in &state.replaced {
        let _ =
            crate::support::paperclip::write::destroy(attachment, storage.options, storage.store)
                .await;
    }
    for staged in &state.staged {
        let _ = account::write_staged_media(&account, staged, storage).await;
    }
    account.private_key = None;

    Ok(Some(account))
}

struct State {
    uri: String,
    username: String,
    domain: Option<String>,
    request_id: String,
    old_public_keys: Vec<String>,
    old_protocol: Option<i32>,
    suspension_changed: bool,
    uri_changed: bool,
    /// `@domain_block ||= DomainBlock.rule_for(@domain)`.
    domain_block: Option<Option<crate::models::domain_block::DomainBlock>>,
    /// The instance actor's request signer, built once per run.
    signer: Option<Option<crate::app::lib::request::RequestSigner>>,
    staged: Vec<account::StagedMedia>,
    replaced: Vec<crate::support::paperclip::attachment::Attachment>,
}

async fn locked(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    json: &Value,
    options: &Options,
    state: &mut State,
) -> AppResult<Option<AccountRow>> {
    let mut existing = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM accounts WHERE domain IS NOT NULL AND uri = $1 ORDER BY id ASC LIMIT 1",
        account::COLUMNS
    )))
    .bind(&state.uri)
    .fetch_optional(context.pool)
    .await?;

    if existing.is_none() && !options.only_key && options.verified_webfinger {
        existing =
            account::find_remote(context.pool, &state.username, state.domain.as_deref()).await?;
    }

    if options.only_key && existing.is_none() {
        return Ok(None);
    }

    if let Some(account) = &existing {
        state.uri_changed = account.uri != state.uri;
        let mut keys: Vec<String> = keypair::for_account(context.pool, account.id)
            .await?
            .into_iter()
            .map(|keypair| keypair.public_key)
            .collect();
        if !is_blank(&account.public_key) {
            keys.push(account.public_key.clone());
        }
        state.old_public_keys = keys;
        state.old_protocol = Some(account.protocol);
    }

    let mut account = match existing {
        Some(mut account) => {
            if options.verified_webfinger {
                rename_account(context, state, &mut account).await?;
            }
            account
        }
        None => {
            if !options.verified_webfinger {
                return Ok(None);
            }
            let registrable = registrable_domain(state.domain.as_deref());
            let subdomains: i64 = context
                .redis
                .pfcount(format!("unique_subdomains_for:{registrable}"))
                .await?;
            if subdomains >= SUBDOMAINS_RATELIMIT {
                return Ok(None);
            }

            let key = format!("discovery_per_request:{}", state.request_id);
            let discoveries: i64 = context.redis.incr(&key, 1).await?;
            let _: () = context.redis.expire(&key, 5 * 60).await?;
            if discoveries > DISCOVERIES_PER_REQUEST {
                return Ok(None);
            }

            create_account(context, json, state).await?
        }
    };

    update_account(context, storage, json, options, state, &mut account).await?;
    process_tags(context, storage, json, state, &account).await?;

    if options.verified_webfinger {
        let duplicates: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE uri = $1 AND id <> $2)")
                .bind(&account.uri)
                .bind(account.id)
                .fetch_one(context.pool)
                .await?;
        if duplicates {
            workers::perform_async(
                context.redis,
                workers::account_merging(),
                vec![Value::from(account.id)],
            )
            .await?;
        }
    }

    Ok(Some(account))
}

async fn rename_account(
    context: &mut Context<'_>,
    state: &State,
    account: &mut AccountRow,
) -> AppResult<()> {
    if account.username == state.username && account.domain == state.domain {
        return Ok(());
    }

    if let Some(conflict) =
        account::find_remote(context.pool, &state.username, state.domain.as_deref()).await?
    {
        if conflict.id != account.id && conflict.domain.is_some() && conflict.uri != account.uri {
            sqlx::query("UPDATE accounts SET username = $2, updated_at = now() WHERE id = $1")
                .bind(conflict.id)
                .bind(format!("! {}", conflict.id))
                .execute(context.pool)
                .await?;
            workers::perform_async(
                context.redis,
                workers::account_refresh(),
                vec![
                    Value::from(conflict.id),
                    serde_json::json!({ "request_id": state.request_id }),
                ],
            )
            .await?;
        }
    }

    sqlx::query("UPDATE accounts SET username = $2, domain = $3, updated_at = now() WHERE id = $1")
        .bind(account.id)
        .bind(&state.username)
        .bind(&state.domain)
        .execute(context.pool)
        .await?;
    account.username = state.username.clone();
    account.domain = state.domain.clone();
    Ok(())
}

async fn create_account(
    context: &mut Context<'_>,
    json: &Value,
    state: &mut State,
) -> AppResult<AccountRow> {
    let mut row = AccountRow::blank();
    row.protocol = crate::models::account::PROTOCOL_ACTIVITYPUB;
    row.username = state.username.clone();
    row.domain = state.domain.clone();
    row.private_key = None;

    let block = domain_block(context, state).await?;
    if let Some(block) = &block {
        let created_at: Option<chrono::NaiveDateTime> =
            sqlx::query_scalar("SELECT created_at FROM domain_blocks WHERE domain = $1")
                .bind(&block.domain)
                .fetch_optional(context.pool)
                .await?;
        if block.is_suspend() {
            row.suspended_at = created_at;
            row.suspension_origin = Some(crate::models::account::SuspensionOrigin::Local.as_i32());
        }
        if block.is_silence() {
            row.silenced_at = created_at;
        }
    }

    set_immediate_protocol_attributes(json, state, &mut row);
    account::insert_full(context.pool, context.redis, &mut row).await?;
    Ok(row)
}

async fn update_account(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    json: &Value,
    options: &Options,
    state: &mut State,
    account: &mut AccountRow,
) -> AppResult<()> {
    let before_indexable = account.indexable;
    if !options.only_key {
        account.last_webfingered_at = Some(context.now.naive_utc());
    }
    account.protocol = crate::models::account::PROTOCOL_ACTIVITYPUB;

    set_suspension(context, json, state, account).await?;
    set_immediate_protocol_attributes(json, state, account);

    let suspended = account.decision(false).is_suspended();
    if !(suspended && account.decision(false).suspension_origin_local()) {
        set_fetchable_key(context, json, state, account).await?;
    }
    if !suspended {
        set_immediate_attributes(json, account);
    }
    if !options.only_key && !suspended {
        set_fetchable_attributes(context, storage, json, state, account).await?;
    }

    account::save_full_with_optional_media(context.pool, account).await?;
    account.enqueue_accounts_index(context.redis).await?;
    if account.indexable != before_indexable {
        account
            .enqueue_update_public_statuses_index(context.redis)
            .await?;
    }
    Ok(())
}

fn set_immediate_protocol_attributes(json: &Value, state: &State, account: &mut AccountRow) {
    account.inbox_url = valid_collection_uri(json.get("inbox"));
    account.outbox_url = valid_collection_uri(json.get("outbox"));
    account.shared_inbox_url = valid_collection_uri(match json.get("endpoints") {
        Some(Value::Object(endpoints)) => endpoints.get("sharedInbox"),
        _ => json.get("sharedInbox"),
    });
    account.followers_url = valid_collection_uri(json.get("followers"));
    account.following_url = valid_collection_uri(json.get("following"));
    account.url = Some(profile_url(json, &state.uri).unwrap_or_else(|| state.uri.clone()));
    account.uri = state.uri.clone();
    account.actor_type = actor_type(json);
    if let Some(published) = json
        .get("published")
        .and_then(Value::as_str)
        .filter(|value| !is_blank(value))
        .and_then(crate::vendor::ruby_datetime::parse_activitypub_datetime)
    {
        account.created_at = published;
    }
    account.feature_approval_policy = crate::app::lib::interaction_policy::parse_bitmap(
        json.get("interactionPolicy")
            .and_then(|policy| policy.get("canFeature")),
        &crate::app::lib::interaction_policy::AccountUris {
            followers_url: &account.followers_url,
            following_url: &account.following_url,
            actor_uri: &account.uri,
        },
    ) as i32;
}

fn set_immediate_attributes(json: &Value, account: &mut AccountRow) {
    account.featured_collection_url = non_empty(valid_collection_uri(json.get("featured")));
    account.collections_url = non_empty(valid_collection_uri(json.get("featuredCollections")));
    account.display_name = truncate(
        json.get("name").and_then(Value::as_str).unwrap_or_default(),
        account::DISPLAY_NAME_LENGTH_HARD_LIMIT,
    );
    account.note = truncate(
        json.get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        account::NOTE_LENGTH_HARD_LIMIT,
    );
    account.locked = truthy_json(json.get("manuallyApprovesFollowers"));
    account.fields = Some(property_values(json));
    account.also_known_as = Some(
        crate::app::helpers::json_ld_helper::as_array(
            json.get("alsoKnownAs").unwrap_or(&Value::Null),
        )
        .into_iter()
        .take(account::ALSO_KNOWN_AS_HARD_LIMIT)
        .filter_map(|item| crate::app::helpers::json_ld_helper::value_or_id_string(Some(&item)))
        .collect(),
    );
    account.discoverable = Some(truthy_json(json.get("discoverable")));
    account.indexable = truthy_json(json.get("indexable"));
    account.memorial = truthy_json(json.get("memorial"));
    if let Some(value) = json.get("showFeatured") {
        account.show_featured = truthy_json(Some(value));
    }
    if let Some(value) = json.get("showMedia") {
        account.show_media = truthy_json(Some(value));
    }
    if let Some(value) = json.get("showRepliesInMedia") {
        account.show_media_replies = truthy_json(Some(value));
    }
    account.attribution_domains = Some(
        crate::app::helpers::json_ld_helper::as_array(
            json.get("attributionDomains").unwrap_or(&Value::Null),
        )
        .into_iter()
        .take(account::ATTRIBUTION_DOMAINS_HARD_LIMIT)
        .filter_map(|item| match item {
            Value::String(domain) => Some(domain),
            _ => None,
        })
        .collect(),
    );
}

async fn set_fetchable_key(
    context: &mut Context<'_>,
    json: &Value,
    state: &mut State,
    account: &mut AccountRow,
) -> AppResult<()> {
    let signing = instance_signer(context, state).await?;
    let records = public_keys(context, json, account, signing.as_ref()).await?;
    keypair::replace_for_account(context.pool, account.id, &records).await?;
    account.public_key = String::new();
    Ok(())
}

async fn set_fetchable_attributes(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    json: &Value,
    state: &mut State,
    account: &mut AccountRow,
) -> AppResult<()> {
    let skip_download = skip_download(context, state, account).await?;
    let signing = instance_signer(context, state).await?;
    let signer = signing.as_ref();

    for (kind, key, limit, worker) in [
        (
            MediaKind::Avatar,
            "icon",
            AVATAR_LIMIT,
            workers::redownload_avatar(),
        ),
        (
            MediaKind::Header,
            "image",
            HEADER_LIMIT,
            workers::redownload_header(),
        ),
    ] {
        match image_url_and_description(context, json, key, signer).await {
            Err(_) => {
                workers::perform_in(
                    context.redis,
                    worker,
                    (PROCESSING_DELAY_MIN
                        + crate::vendor::secure_random::random_below(
                            PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                        )) as f64,
                    vec![Value::from(account.id)],
                )
                .await?;
            }
            Ok((url, description)) => {
                let previous = match kind {
                    MediaKind::Avatar => account.avatar_attachment(),
                    MediaKind::Header => account.header_attachment(),
                };
                if !skip_download {
                    let assignment = account::assign_remote_media(
                        account,
                        kind,
                        Some(url.as_deref().unwrap_or_default()),
                        limit,
                        remotable::Fetch {
                            date: context.date,
                            environment: context.environment,
                        },
                    )
                    .await;
                    if let Some(staged) = assignment.staged {
                        state.staged.push(staged);
                    }
                    if assignment.raised.is_some() {
                        queue_replaced_media(state, account, kind, previous);
                        workers::perform_in(
                            context.redis,
                            worker,
                            (PROCESSING_DELAY_MIN
                                + crate::vendor::secure_random::random_below(
                                    PROCESSING_DELAY_MAX - PROCESSING_DELAY_MIN,
                                )) as f64,
                            vec![Value::from(account.id)],
                        )
                        .await?;
                        continue;
                    }
                }
                let remote_blank = match kind {
                    MediaKind::Avatar => account.avatar_remote_url.as_deref().is_none_or(is_blank),
                    MediaKind::Header => is_blank(&account.header_remote_url),
                };
                if remote_blank {
                    account::clear_media(account, kind);
                }
                let description = truncate(
                    description.as_deref().unwrap_or_default(),
                    crate::app::lib::activitypub_media_attachment_parser::MAX_DESCRIPTION_HARD_LENGTH_LIMIT,
                );
                match kind {
                    MediaKind::Avatar => account.avatar_description = description,
                    MediaKind::Header => account.header_description = description,
                }
                queue_replaced_media(state, account, kind, previous);
            }
        }
    }

    // The `*_total_items` and `*_private?` lookups: each collection is fetched once, all three
    // at the same time.
    let (outbox, following, followers) = tokio::join!(
        collection_info(context, json, "outbox", signer),
        collection_info(context, json, "following", signer),
        collection_info(context, json, "followers", signer),
    );
    set_counts(
        context.pool,
        account.id,
        [outbox.0, following.0, followers.0],
    )
    .await?;
    account.hide_collections = Some(!following.1 || !followers.1);

    account.moved_to_account_id = if json.get("movedTo").is_none_or(blank) {
        None
    } else {
        moved_account(context, storage, json, state).await?
    };

    Ok(())
}

fn queue_replaced_media(
    state: &mut State,
    account: &AccountRow,
    kind: MediaKind,
    previous: crate::support::paperclip::attachment::Attachment,
) {
    if previous.original_filename.is_none() {
        return;
    }
    let current = match kind {
        MediaKind::Avatar => account.avatar_attachment(),
        MediaKind::Header => account.header_attachment(),
    };
    if previous.original_filename != current.original_filename
        || previous.updated_at != current.updated_at
        || previous.storage_schema_version != current.storage_schema_version
    {
        state.replaced.push(previous);
    }
}

/// `@account.statuses_count = outbox_total_items if outbox_total_items.present?` and the same for
/// following and followers: `save_account_stat` saves the stat only when a count changed.
async fn set_counts(pool: &PgPool, account_id: i64, totals: [Option<f64>; 3]) -> AppResult<()> {
    if totals.iter().all(Option::is_none) {
        return Ok(());
    }
    let [statuses, following, followers] =
        totals.map(|total| total.map(|total| total.trunc() as i64));
    sqlx::query(
        "INSERT INTO account_stats (account_id, statuses_count, following_count, followers_count, \
         created_at, updated_at) \
         VALUES ($1, COALESCE($2, 0), COALESCE($3, 0), COALESCE($4, 0), \
         (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (account_id) DO UPDATE SET \
         statuses_count = COALESCE($2, account_stats.statuses_count), \
         following_count = COALESCE($3, account_stats.following_count), \
         followers_count = COALESCE($4, account_stats.followers_count), \
         updated_at = EXCLUDED.updated_at \
         WHERE (account_stats.statuses_count, account_stats.following_count, \
         account_stats.followers_count) IS DISTINCT FROM \
         (COALESCE($2, account_stats.statuses_count), COALESCE($3, account_stats.following_count), \
         COALESCE($4, account_stats.followers_count))",
    )
    .bind(account_id)
    .bind(statuses)
    .bind(following)
    .bind(followers)
    .execute(pool)
    .await?;
    Ok(())
}

async fn set_suspension(
    context: &mut Context<'_>,
    json: &Value,
    state: &mut State,
    account: &mut AccountRow,
) -> AppResult<()> {
    let decision = account.decision(false);
    if decision.is_suspended() && decision.suspension_origin_local() {
        return Ok(());
    }

    let claims_suspended = truthy_json(json.get("suspended"));
    if decision.is_suspended() && !claims_suspended {
        account.unsuspend(context.pool, context.redis).await?;
        state.suspension_changed = true;
    } else if !decision.is_suspended() && claims_suspended {
        account
            .suspend(
                context.pool,
                context.redis,
                context.now.naive_utc(),
                crate::models::account::SuspensionOrigin::Remote,
                false,
            )
            .await?;
        state.suspension_changed = true;
    }
    Ok(())
}

async fn all_public_keys_changed(
    pool: &PgPool,
    state: &State,
    account: &AccountRow,
) -> AppResult<bool> {
    if state.old_public_keys.is_empty() {
        return Ok(false);
    }
    let now = chrono::Utc::now().naive_utc();
    let current = keypair::for_account(pool, account.id).await?;
    Ok(!current
        .iter()
        .any(|keypair| keypair.usable(now) && state.old_public_keys.contains(&keypair.public_key)))
}

async fn instance_signer(
    context: &Context<'_>,
    state: &mut State,
) -> AppResult<Option<crate::app::lib::request::RequestSigner>> {
    if state.signer.is_none() {
        state.signer = Some(context.signer_for(None).await?);
    }
    Ok(state.signer.clone().flatten())
}

async fn domain_block(
    context: &Context<'_>,
    state: &mut State,
) -> AppResult<Option<crate::models::domain_block::DomainBlock>> {
    if state.domain_block.is_none() {
        state.domain_block = Some(
            crate::models::domain_block::rule_for_db(context.pool, state.domain.as_deref()).await?,
        );
    }
    Ok(state.domain_block.clone().flatten())
}

async fn skip_download(
    context: &Context<'_>,
    state: &mut State,
    account: &AccountRow,
) -> AppResult<bool> {
    if account.decision(false).is_suspended() {
        return Ok(true);
    }
    Ok(domain_block(context, state)
        .await?
        .is_some_and(|block| block.reject_media))
}

fn valid_collection_uri(value: Option<&Value>) -> String {
    let value = match value {
        Some(Value::Array(items)) => items.first().cloned().unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    let value = match value {
        Value::Object(map) => map.get("id").cloned().unwrap_or(Value::Null),
        other => other,
    };
    let Value::String(uri) = value else {
        return String::new();
    };
    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse_str(&uri) else {
        return String::new();
    };
    let scheme_ok = parsed
        .scheme()
        .is_some_and(|scheme| VALID_URI_SCHEMES.contains(&scheme));
    let host_ok = parsed.host().is_some_and(|host| !is_blank(host));
    if scheme_ok && host_ok {
        uri
    } else {
        String::new()
    }
}

fn non_empty(value: String) -> Option<String> {
    Some(value).filter(|value| !value.is_empty())
}

fn actor_type(json: &Value) -> Option<String> {
    match json.get("type") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .find(|value| {
                crate::app::services::activitypub_fetch_remote_actor_service::SUPPORTED_TYPES
                    .contains(value)
            })
            .map(str::to_owned),
        Some(Value::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn profile_url(json: &Value, uri: &str) -> Option<String> {
    if json.get("url").is_none_or(blank) {
        return None;
    }
    let candidate = match crate::app::helpers::json_ld_helper::url_to_href(
        json.get("url").unwrap_or(&Value::Null),
        Some("text/html"),
    ) {
        Value::String(url) => url,
        _ => return None,
    };
    if crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(&candidate)) {
        return None;
    }
    if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(uri, Some(&candidate))
        .unwrap_or(true)
    {
        return None;
    }
    Some(candidate)
}

fn property_values(json: &Value) -> Value {
    let items = crate::app::helpers::json_ld_helper::as_array(
        json.get("attachment").unwrap_or(&Value::Null),
    );
    Value::Array(
        items
            .iter()
            .filter(|item| {
                item.is_object()
                    && item.get("type").and_then(Value::as_str) == Some("PropertyValue")
            })
            .take(MAX_PROFILE_FIELDS)
            .map(|item| {
                let mut field = serde_json::Map::new();
                if let Some(name) = item.get("name") {
                    field.insert("name".to_owned(), name.clone());
                }
                if let Some(value) = item.get("value") {
                    field.insert("value".to_owned(), value.clone());
                }
                Value::Object(field)
            })
            .collect(),
    )
}

async fn image_url_and_description(
    context: &Context<'_>,
    json: &Value,
    key: &str,
    signer: Option<crate::app::lib::request::Signer<'_>>,
) -> Result<(Option<String>, Option<String>), crate::app::helpers::json_ld_helper::FetchError> {
    let value =
        crate::app::helpers::json_ld_helper::first_of_value(json.get(key).unwrap_or(&Value::Null));
    if value.is_null() {
        return Ok((None, None));
    }

    let value = match value {
        Value::String(url) => {
            match crate::app::helpers::json_ld_helper::fetch_resource_without_id_validation(
                &url,
                crate::app::helpers::json_ld_helper::RaiseOnError::None,
                context.date,
                context.environment,
                signer,
            )
            .await?
            {
                Some(json) => json,
                None => return Ok((None, None)),
            }
        }
        other => other,
    };

    let mut description = None;
    let url = if value.is_object() && value.get("type").and_then(Value::as_str) == Some("Image") {
        description = crate::app::helpers::json_ld_helper::first_lang_string(&value, "summary")
            .filter(|text| !text.trim().is_empty())
            .or_else(|| {
                crate::app::helpers::json_ld_helper::first_lang_string(&value, "name")
                    .filter(|text| !text.trim().is_empty())
            })
            .map(|text| {
                truncate(
                    text.trim(),
                    crate::app::lib::activitypub_media_attachment_parser::MAX_DESCRIPTION_HARD_LENGTH_LIMIT,
                )
            });
        crate::app::helpers::json_ld_helper::first_of_value(
            value.get("url").unwrap_or(&Value::Null),
        )
    } else {
        value
    };

    let url = match url {
        Value::Object(map) => map.get("href").cloned().unwrap_or(Value::Null),
        other => other,
    };

    Ok((
        match url {
            Value::String(url) => Some(url),
            _ => None,
        },
        description,
    ))
}

/// `value['expires'].presence` and `value['revoked'].present?`
fn multikey_validity(value: &Value) -> (Option<chrono::NaiveDateTime>, bool) {
    (
        value
            .get("expires")
            .and_then(Value::as_str)
            .and_then(crate::vendor::ruby_datetime::parse_activitypub_datetime),
        value.get("revoked").is_some_and(|revoked| !blank(revoked)),
    )
}

async fn public_keys(
    context: &Context<'_>,
    json: &Value,
    account: &AccountRow,
    signer: Option<crate::app::lib::request::Signer<'_>>,
) -> AppResult<Vec<PublicKeyRecord>> {
    let mut records = Vec::new();

    for value in crate::app::helpers::json_ld_helper::as_array(
        json.get("assertionMethod").unwrap_or(&Value::Null),
    )
    .into_iter()
    .take(MAX_PUBLIC_KEYS)
    {
        if value.is_null() {
            continue;
        }
        let key_id = match &value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) != Some("Multikey")
                    || map.get("controller").and_then(Value::as_str) != Some(account.uri.as_str())
                {
                    continue;
                }
                let Some((key_type, public_key)) = map
                    .get("publicKeyMultibase")
                    .and_then(Value::as_str)
                    .and_then(keypair::decode_multikey)
                else {
                    continue;
                };
                let (expires_at, revoked) = multikey_validity(&value);
                let id = map.get("id").and_then(Value::as_str).unwrap_or_default();
                if id.split('#').next().unwrap_or_default() == account.uri {
                    records.push(PublicKeyRecord {
                        uri: id.to_owned(),
                        public_key,
                        key_type,
                        expires_at,
                        revoked,
                    });
                    continue;
                }
                id.to_owned()
            }
            Value::String(id) => id.to_owned(),
            _ => continue,
        };
        if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, Some(&key_id))
            .unwrap_or(true)
        {
            continue;
        }
        let fetched = crate::app::helpers::json_ld_helper::fetch_resource(
            &key_id,
            false,
            crate::app::helpers::json_ld_helper::RaiseOnError::None,
            context.date,
            context.environment,
            signer,
        )
        .await?;
        let Some(fetched) = fetched else {
            continue;
        };
        if fetched.get("type").and_then(Value::as_str) != Some("Multikey")
            || fetched.get("controller").and_then(Value::as_str) != Some(account.uri.as_str())
        {
            continue;
        }
        let Some((key_type, public_key)) = fetched
            .get("publicKeyMultibase")
            .and_then(Value::as_str)
            .and_then(keypair::decode_multikey)
        else {
            continue;
        };
        let (expires_at, revoked) = multikey_validity(&fetched);
        records.push(PublicKeyRecord {
            uri: key_id,
            public_key,
            key_type,
            expires_at,
            revoked,
        });
    }

    for value in
        crate::app::helpers::json_ld_helper::as_array(json.get("publicKey").unwrap_or(&Value::Null))
            .into_iter()
            .take(MAX_PUBLIC_KEYS)
    {
        if value.is_null() {
            continue;
        }

        let key_id = if let Value::Object(map) = &value {
            if map.get("owner").and_then(Value::as_str) != Some(account.uri.as_str()) {
                continue;
            }
            let id = map.get("id").and_then(Value::as_str).unwrap_or_default();
            if id.split('#').next().unwrap_or_default() == account.uri {
                if let Some(key) = map.get("publicKeyPem").and_then(Value::as_str) {
                    records.push(PublicKeyRecord {
                        uri: id.to_owned(),
                        public_key: key.to_owned(),
                        key_type: keypair::TYPE_RSA,
                        expires_at: None,
                        revoked: false,
                    });
                }
                continue;
            }
            id.to_owned()
        } else {
            match value.as_str() {
                Some(id) => id.to_owned(),
                None => continue,
            }
        };
        if crate::app::helpers::json_ld_helper::non_matching_uri_hosts(&account.uri, Some(&key_id))
            .unwrap_or(true)
        {
            continue;
        }

        let fetched = crate::app::helpers::json_ld_helper::fetch_resource_without_id_validation(
            &key_id,
            crate::app::helpers::json_ld_helper::RaiseOnError::None,
            context.date,
            context.environment,
            signer,
        )
        .await?;
        let Some(fetched) = fetched.filter(|value| !blank(value)) else {
            continue;
        };

        let fetched = if fetched.get("publicKey").is_some() {
            crate::app::helpers::json_ld_helper::first_of_value(
                fetched.get("publicKey").unwrap_or(&Value::Null),
            )
        } else {
            fetched
        };

        if fetched.get("owner").and_then(Value::as_str) != Some(account.uri.as_str()) {
            continue;
        }
        let Some(key) = fetched.get("publicKeyPem").and_then(Value::as_str) else {
            continue;
        };
        records.push(PublicKeyRecord {
            uri: key_id,
            public_key: key.to_owned(),
            key_type: keypair::TYPE_RSA,
            expires_at: None,
            revoked: false,
        });
    }

    let mut seen = std::collections::HashSet::new();
    records.retain(|record| seen.insert(record.uri.clone()));
    Ok(records)
}

async fn collection_info(
    context: &Context<'_>,
    json: &Value,
    kind: &str,
    signer: Option<crate::app::lib::request::Signer<'_>>,
) -> (Option<f64>, bool) {
    let collection_uri = valid_collection_uri(json.get(kind));
    if collection_uri.is_empty() {
        return (None, false);
    }
    let collection = crate::app::helpers::json_ld_helper::fetch_resource_without_id_validation(
        &collection_uri,
        crate::app::helpers::json_ld_helper::RaiseOnError::None,
        context.date,
        context.environment,
        signer,
    )
    .await;

    match collection {
        Ok(Some(collection)) if collection.is_object() => (
            collection.get("totalItems").and_then(Value::as_f64),
            !collection.get("first").is_none_or(blank),
        ),
        Ok(_) | Err(_) => (None, false),
    }
}

async fn moved_account(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    json: &Value,
    state: &State,
) -> AppResult<Option<i64>> {
    let uri = match crate::app::helpers::json_ld_helper::value_or_id_string(json.get("movedTo")) {
        Some(uri) => uri,
        _ => return Ok(None),
    };

    if let Some(resolved) = crate::app::lib::activitypub_tag_manager::uri_to_resource(
        context.pool,
        Some(&uri),
        crate::app::lib::activitypub_tag_manager::ResourceKind::Account,
        context.tag_manager,
        context.ostatus,
    )
    .await?
    {
        return Ok(Some(resolved.id));
    }

    let fetched = Box::pin(
        crate::app::services::activitypub_fetch_remote_actor_service::call(
            context,
            storage,
            &uri,
            &crate::app::services::activitypub_fetch_remote_actor_service::Options {
                break_on_redirect: true,
                suppress_errors: true,
                request_id: Some(state.request_id.clone()),
                ..Default::default()
            },
        ),
    )
    .await?;

    Ok(fetched.ok().flatten().map(|account| account.id))
}

async fn process_tags(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    json: &Value,
    state: &mut State,
    account: &AccountRow,
) -> AppResult<()> {
    if json.get("tag").is_none_or(blank) {
        return Ok(());
    }
    if skip_download(context, state, account).await? {
        return Ok(());
    }

    for tag in
        crate::app::helpers::json_ld_helper::as_array(json.get("tag").unwrap_or(&Value::Null))
    {
        let is_emoji = tag.get("type").is_some_and(|value| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                value,
                &Value::String("Emoji".to_owned()),
            )
        });
        if !is_emoji {
            continue;
        }
        crate::models::custom_emoji::CustomEmojiRow::process_remote_tag(
            context.pool,
            context.redis,
            storage,
            remotable::Fetch {
                date: context.date,
                environment: context.environment,
            },
            account.domain.as_deref(),
            &tag,
        )
        .await?;
    }

    Ok(())
}

fn registrable_domain(domain: Option<&str>) -> String {
    let domain = domain.unwrap_or_default();
    crate::vendor::public_suffix::domain(domain, true).unwrap_or_default()
}

fn truthy_json(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Null) | None => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

/// The first `limit` characters of `value`.
pub fn truncate(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            uri: String::new(),
            username: String::new(),
            domain: None,
            request_id: String::new(),
            old_public_keys: Vec::new(),
            old_protocol: None,
            suspension_changed: false,
            uri_changed: false,
            domain_block: None,
            signer: None,
            staged: Vec::new(),
            replaced: Vec::new(),
        }
    }

    #[test]
    fn only_changed_existing_media_is_queued_for_deletion() {
        let mut account = AccountRow::blank();
        account.id = 7;
        account.avatar_file_name = Some("old.png".to_owned());
        account.avatar_updated_at =
            chrono::DateTime::from_timestamp(1_700_000_000, 0).map(|time| time.naive_utc());
        let existing = account.avatar_attachment();
        let mut state = state();

        queue_replaced_media(&mut state, &account, MediaKind::Avatar, existing.clone());
        assert!(state.replaced.is_empty());

        account::clear_media(&mut account, MediaKind::Avatar);
        queue_replaced_media(&mut state, &account, MediaKind::Avatar, existing);
        assert_eq!(state.replaced.len(), 1);
        assert_eq!(
            state.replaced[0].original_filename.as_deref(),
            Some("old.png")
        );
    }
}
