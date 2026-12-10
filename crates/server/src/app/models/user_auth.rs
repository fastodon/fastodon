use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use chrono::{DateTime, Utc};
use ldap3::{LdapConnAsync, LdapConnSettings, Scope, SearchEntry};
use sqlx::PgPool;

use super::user::PersistedUser;
use crate::config::Env;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Default)]
pub struct ExternalEmailPolicy {
    pub allowlist: String,
    pub denylist: String,
    pub lists_apply_after_confirmation: bool,
    pub skip_mx_check: bool,
}

impl ExternalEmailPolicy {
    pub fn from_env(env: &Env) -> Self {
        Self {
            allowlist: crate::config::email_domains_lists::allowlist(env),
            denylist: crate::config::email_domains_lists::denylist(env),
            lists_apply_after_confirmation: crate::config::env::is_true(
                env,
                "EMAIL_DOMAIN_LISTS_APPLY_AFTER_CONFIRMATION",
            ),
            skip_mx_check: crate::config::RailsEnv::from_env(env).is_local(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OmniauthConfig {
    pub allow_unsafe_reattach: bool,
    pub email_policy: ExternalEmailPolicy,
}

impl OmniauthConfig {
    pub fn from_env(env: &Env) -> Self {
        Self {
            allow_unsafe_reattach: crate::config::env::is_true(
                env,
                "ALLOW_UNSAFE_AUTH_PROVIDER_REATTACH",
            ),
            email_policy: ExternalEmailPolicy::from_env(env),
        }
    }
}

pub struct AvatarImport<'a> {
    pub storage: crate::models::concerns::attachmentable::Storage<'a>,
    pub fetch: crate::models::concerns::remotable::Fetch<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LdapMethod {
    Plain,
    SimpleTls,
    StartTls,
}

#[derive(Debug, Clone)]
pub struct LdapConfig {
    pub host: String,
    pub port: u16,
    pub method: LdapMethod,
    pub base: String,
    pub uid: String,
    pub mail: String,
    pub bind_dn: String,
    pub password: String,
    pub tls_no_verify: bool,
    pub search_filter: String,
    pub uid_conversion_enabled: bool,
    pub uid_conversion_search: String,
    pub uid_conversion_replace: String,
    pub email_policy: ExternalEmailPolicy,
}

impl LdapConfig {
    pub fn from_env(env: &Env) -> Option<Self> {
        if !crate::config::env::is_true(env, "LDAP_ENABLED") {
            return None;
        }
        Some(Self {
            host: env
                .get("LDAP_HOST")
                .cloned()
                .unwrap_or_else(|| "localhost".to_owned()),
            port: env
                .get("LDAP_PORT")
                .and_then(|value| value.parse().ok())
                .unwrap_or(389),
            method: match env.get("LDAP_METHOD").map(String::as_str) {
                Some("start_tls") => LdapMethod::StartTls,
                Some("simple_tls") | None => LdapMethod::SimpleTls,
                _ => LdapMethod::Plain,
            },
            base: env.get("LDAP_BASE")?.clone(),
            uid: env
                .get("LDAP_UID")
                .cloned()
                .unwrap_or_else(|| "cn".to_owned()),
            mail: env
                .get("LDAP_MAIL")
                .cloned()
                .unwrap_or_else(|| "mail".to_owned()),
            bind_dn: env.get("LDAP_BIND_DN")?.clone(),
            password: env.get("LDAP_PASSWORD")?.clone(),
            tls_no_verify: crate::config::env::is_true(env, "LDAP_TLS_NO_VERIFY"),
            search_filter: env
                .get("LDAP_SEARCH_FILTER")
                .cloned()
                .unwrap_or_else(|| "(|(%<uid>s=%<email>s)(%<mail>s=%<email>s))".to_owned()),
            uid_conversion_enabled: crate::config::env::is_true(env, "LDAP_UID_CONVERSION_ENABLED"),
            uid_conversion_search: env
                .get("LDAP_UID_CONVERSION_SEARCH")
                .cloned()
                .unwrap_or_else(|| ".,- ".to_owned()),
            uid_conversion_replace: env
                .get("LDAP_UID_CONVERSION_REPLACE")
                .cloned()
                .unwrap_or_else(|| "_".to_owned()),
            email_policy: ExternalEmailPolicy::from_env(env),
        })
    }
}

pub fn ldap_filter_escape(value: &str) -> String {
    let mut out = String::new();
    for character in value.chars() {
        match character {
            '\\' => out.push_str(r"\5C"),
            '*' => out.push_str(r"\2A"),
            '(' => out.push_str(r"\28"),
            ')' => out.push_str(r"\29"),
            '\0' => out.push_str(r"\00"),
            other => out.push(other),
        }
    }
    out
}

fn ldap_replacement(
    replacement: &str,
    matched: char,
    prefix: &str,
    suffix: &str,
) -> Result<String, ()> {
    let mut output = String::new();
    let mut characters = replacement.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        let Some(escaped) = characters.next() else {
            output.push('\\');
            break;
        };
        match escaped {
            '0' | '&' => output.push(matched),
            '1'..='9' | '+' => {}
            '\\' => output.push('\\'),
            '`' => output.push_str(prefix),
            '\'' => output.push_str(suffix),
            'k' if matches!(characters.peek(), Some('<' | '\'')) => return Err(()),
            other => {
                output.push('\\');
                output.push(other);
            }
        }
    }
    Ok(output)
}

fn converted_uid(value: &str, config: &LdapConfig) -> Result<String, ()> {
    if !config.uid_conversion_enabled {
        return Ok(value.to_owned());
    }
    let mut out = String::new();
    for (index, character) in value.char_indices() {
        if config.uid_conversion_search.contains(character) {
            let end = index + character.len_utf8();
            out.push_str(&ldap_replacement(
                &config.uid_conversion_replace,
                character,
                &value[..index],
                &value[end..],
            )?);
        } else {
            out.push(character);
        }
    }
    Ok(out)
}

fn ldap_entry_attributes(
    attributes: &std::collections::HashMap<String, Vec<String>>,
    config: &LdapConfig,
) -> Result<Option<(String, String)>, ()> {
    let Some(uid) = attributes
        .get(&config.uid)
        .and_then(|values| values.first())
    else {
        return Ok(None);
    };
    let Some(mail) = attributes
        .get(&config.mail)
        .and_then(|values| values.first())
    else {
        return Ok(None);
    };
    Ok(Some((converted_uid(uid, config)?, mail.clone())))
}

fn ldap_search_filter(config: &LdapConfig, escaped_email: &str) -> Result<String, ()> {
    let mut output = String::new();
    let mut input = config.search_filter.as_str();
    while let Some(index) = input.find('%') {
        output.push_str(&input[..index]);
        input = &input[index + 1..];
        if let Some(rest) = input.strip_prefix('%') {
            output.push('%');
            input = rest;
            continue;
        }
        let (name, rest) = if let Some(rest) = input.strip_prefix('<') {
            let Some(end) = rest.find('>') else {
                return Err(());
            };
            let name = &rest[..end];
            let rest = &rest[end + 1..];
            let Some(rest) = rest.strip_prefix('s') else {
                return Err(());
            };
            (name, rest)
        } else if let Some(rest) = input.strip_prefix('{') {
            let Some(end) = rest.find('}') else {
                return Err(());
            };
            (&rest[..end], &rest[end + 1..])
        } else {
            return Err(());
        };
        output.push_str(match name {
            "uid" => &config.uid,
            "mail" => &config.mail,
            "email" => escaped_email,
            _ => return Err(()),
        });
        input = rest;
    }
    output.push_str(input);
    Ok(output)
}

async fn ldap_attributes(
    config: &LdapConfig,
    email: &str,
    password: &str,
) -> Result<Option<(String, String)>, AppError> {
    let settings = LdapConnSettings::new()
        .set_conn_timeout(Duration::from_secs(10))
        .set_starttls(config.method == LdapMethod::StartTls)
        .set_no_tls_verify(config.tls_no_verify);
    let scheme = if config.method == LdapMethod::SimpleTls {
        "ldaps"
    } else {
        "ldap"
    };
    let url = format!("{scheme}://{}:{}", config.host, config.port);
    let Ok((connection, mut ldap)) = LdapConnAsync::with_settings(settings, &url).await else {
        return Ok(None);
    };
    ldap3::drive!(connection);
    let Ok(bind) = ldap.simple_bind(&config.bind_dn, &config.password).await else {
        return Ok(None);
    };
    if bind.success().is_err() {
        return Ok(None);
    }
    let escaped = ldap_filter_escape(email);
    let filter = ldap_search_filter(config, &escaped)
        .map_err(|_| AppError::Internal("invalid LDAP search filter format".to_owned()))?;
    let Ok(search) = ldap
        .search(
            &config.base,
            Scope::Subtree,
            &filter,
            vec![config.uid.as_str(), config.mail.as_str()],
        )
        .await
    else {
        return Ok(None);
    };
    let Ok((results, _)) = search.success() else {
        return Ok(None);
    };
    let Some(result) = results.into_iter().next() else {
        return Ok(None);
    };
    let entry = SearchEntry::construct(result);
    let Ok(bind) = ldap.simple_bind(&entry.dn, password).await else {
        return Ok(None);
    };
    if bind.success().is_err() {
        return Ok(None);
    }
    let attributes = ldap_entry_attributes(&entry.attrs, config)
        .map_err(|_| AppError::Internal("invalid LDAP UID replacement".to_owned()))?;
    let _ = ldap.unbind().await;
    Ok(attributes)
}

async fn find_by_username(pool: &PgPool, username: &str) -> AppResult<Option<PersistedUser>> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT u.id FROM users u JOIN accounts a ON a.id=u.account_id \
         WHERE lower(a.username)=lower($1) LIMIT 1",
    )
    .bind(username)
    .fetch_optional(pool)
    .await?;
    match id {
        Some(id) => Ok(Some(PersistedUser::find(pool, id).await?)),
        None => Ok(None),
    }
}

#[derive(Debug, Clone, Copy)]
struct ExternalUser<'a> {
    username: &'a str,
    email: &'a str,
    display_name: Option<&'a str>,
    confirmed: bool,
}

async fn validate_external_email(
    pool: &PgPool,
    email: &str,
    confirmed: bool,
    policy: &ExternalEmailPolicy,
) -> AppResult<String> {
    let email = crate::vendor::ruby_string::downcase(crate::vendor::ruby_string::strip(email));
    if email.is_empty()
        || email.chars().count() > 320
        || !crate::vendor::devise::email_matches_devise(&email)
        || !crate::validators::email_address::is_valid(&email)
    {
        return Err(crate::app::lib::validation_error_formatter::validation(&[
            user_email_entry("invalid"),
        ]));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email=$1)")
        .bind(&email)
        .fetch_one(pool)
        .await?;
    if exists {
        return Err(crate::app::lib::validation_error_formatter::validation(&[
            user_email_entry("taken"),
        ]));
    }
    if policy.lists_apply_after_confirmation || !confirmed {
        let domain_blocked =
            super::email_domain_block::EmailDomainBlockRow::block(pool, &[&email]).await?;
        let canonical_blocked = super::canonical_email_block::is_blocked(pool, &email).await?;
        let errors = crate::validators::user_email::validate(
            false,
            Some(&email),
            domain_blocked,
            &policy.allowlist,
            &policy.denylist,
            canonical_blocked,
        );
        if let Some(error) = errors.first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                match error {
                    crate::validators::user_email::Error::Blocked => user_email_entry("blocked"),
                    crate::validators::user_email::Error::Taken => user_email_entry("taken"),
                },
            ]));
        }
    }
    Ok(email)
}

async fn create_external_user(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    user: ExternalUser<'_>,
    email_policy: &ExternalEmailPolicy,
    now: DateTime<Utc>,
) -> AppResult<PersistedUser> {
    let ExternalUser {
        username,
        email,
        display_name,
        confirmed,
    } = user;
    let email = validate_external_email(pool, email, confirmed, email_policy).await?;
    let username_requires_approval = super::username_block::matches(pool, username, true).await?;
    let mut domains = if email_policy.skip_mx_check {
        Vec::new()
    } else {
        crate::app::lib::domain_resource::resolve_mx(
            email.rsplit_once('@').map_or("", |(_, domain)| domain),
        )
        .await
    };
    if let Some((_, domain)) = email.rsplit_once('@') {
        domains.push(domain.to_owned());
    }
    let email_requires_approval =
        super::email_domain_block::EmailDomainBlockRow::requires_approval(pool, &domains).await?;
    let approved = !(username_requires_approval || email_requires_approval);
    let age_verified_at = super::setting::stored_min_age(pool)
        .await?
        .map(|_| now.naive_utc());

    let account = super::account::AccountRow::create(
        pool,
        &super::account::AccountAttributes {
            username: Some(username.to_owned()),
            display_name: display_name.map(str::to_owned),
            ..super::account::AccountAttributes::default()
        },
    )
    .await?;
    let user_result = sqlx::query_scalar(
        "INSERT INTO users \
         (account_id,email,encrypted_password,confirmed_at,approved,age_verified_at,\
          created_at,updated_at) \
         VALUES ($1,$2,'',$3,$4,$5,$6,$6) RETURNING id",
    )
    .bind(account.id)
    .bind(&email)
    .bind(confirmed.then_some(now.naive_utc()))
    .bind(approved)
    .bind(age_verified_at)
    .bind(now.naive_utc())
    .fetch_one(pool)
    .await;
    let user_id: i64 = match user_result {
        Ok(id) => id,
        Err(error) => {
            let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
                .bind(account.id)
                .execute(pool)
                .await;
            return Err(error.into());
        }
    };
    let user = PersistedUser::find(pool, user_id).await?;
    account.enqueue_accounts_index(redis).await?;
    Ok(user)
}

fn user_email_entry(kind: &str) -> crate::app::lib::validation_error_formatter::Entry {
    crate::app::lib::validation_error_formatter::Entry::new(
        crate::models::user::MODEL_NAME,
        "email",
        kind,
    )
}

pub async fn authenticate_with_ldap(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    config: &LdapConfig,
    email: &str,
    password: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<PersistedUser>> {
    if !external_strategy_valid_params(password) {
        return Ok(None);
    }
    let Some((username, ldap_email)) = ldap_attributes(config, email, password).await? else {
        return Ok(None);
    };
    if let Some(user) = find_by_username(pool, &username).await? {
        return Ok(Some(user));
    }
    let user = create_external_user(
        pool,
        redis,
        ExternalUser {
            username: &username,
            email: &ldap_email,
            display_name: None,
            confirmed: true,
        },
        &config.email_policy,
        now,
    )
    .await?;
    user.trigger_created_webhook(redis).await?;
    Ok(Some(user))
}

pub fn external_strategy_valid_params(password: &str) -> bool {
    !is_blank(password)
}

pub const TEMP_EMAIL_PREFIX: &str = "change@me";

#[derive(Debug, Clone, Default)]
pub struct OmniauthInfo {
    pub email: Option<String>,
    pub verified_email: Option<String>,
    pub verified: bool,
    pub verified_email_flag: bool,
    pub email_verified: bool,
    pub image: Option<String>,
    pub full_name: Option<String>,
    pub name: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OmniauthAuth {
    pub provider: String,
    pub uid: String,
    pub eole_uid: Option<Vec<EoleUid>>,
    pub info: OmniauthInfo,
    pub assume_email_is_verified: bool,
}

#[derive(Debug, Clone, Default)]
pub struct EoleUid {
    pub uid: Option<String>,
    pub user: Option<String>,
}

impl OmniauthAuth {
    pub fn normalized_uid(&self) -> Option<&str> {
        match self.eole_uid.as_ref() {
            None => Some(&self.uid),
            Some(values) => values
                .first()
                .and_then(|value| value.uid.as_deref().or(value.user.as_deref())),
        }
    }
}

pub fn email_present(email: Option<&str>) -> Option<bool> {
    email.map(|value| !value.starts_with(TEMP_EMAIL_PREFIX))
}

pub fn omniauth_email(auth: &OmniauthAuth) -> (Option<String>, bool) {
    let verified = auth.info.verified
        || auth.info.verified_email.is_some()
        || auth.info.verified_email_flag
        || auth.info.email_verified
        || auth.assume_email_is_verified;
    (
        auth.info
            .verified_email
            .clone()
            .or_else(|| auth.info.email.clone()),
        verified,
    )
}

pub fn valid_omniauth_username(uid: &str) -> String {
    uid.split('@')
        .next()
        .unwrap_or(uid)
        .chars()
        .filter(|character| {
            if character.is_ascii_digit() || *character == '_' {
                return true;
            }
            let folded = crate::vendor::case_folding::fold_char(*character);
            folded.len() == 1 && folded.as_bytes()[0].is_ascii_lowercase()
        })
        .take(crate::models::account::USERNAME_LENGTH_LIMIT)
        .collect()
}

pub fn omniauth_display_name(info: &OmniauthInfo) -> String {
    info.full_name
        .as_deref()
        .or(info.name.as_deref())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{} {}",
                info.first_name.as_deref().unwrap_or(""),
                info.last_name.as_deref().unwrap_or("")
            )
        })
        .chars()
        .take(crate::models::account::DISPLAY_NAME_LENGTH_LIMIT)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AvatarAssignment {
    Done,
    UnexpectedResponse,
}

async fn assign_omniauth_avatar(
    pool: &PgPool,
    account: &mut super::account::AccountRow,
    url: &str,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    fetch: crate::models::concerns::remotable::Fetch<'_>,
) -> AppResult<AvatarAssignment> {
    use crate::models::concerns::{attachmentable, remotable};
    use crate::support::paperclip::write;

    account.avatar_remote_url = Some(url.to_owned());
    sqlx::query("UPDATE accounts SET avatar_remote_url=$2,updated_at=now() WHERE id=$1")
        .bind(account.id)
        .bind(url)
        .execute(pool)
        .await?;

    match remotable::download(
        Some(url),
        super::account::AVATAR_LIMIT as usize,
        false,
        fetch,
    )
    .await
    {
        remotable::Outcome::Skipped(_) => Ok(AvatarAssignment::Done),
        remotable::Outcome::Rescued(_) => Ok(AvatarAssignment::Done),
        remotable::Outcome::Raised(_) => Ok(AvatarAssignment::UnexpectedResponse),
        remotable::Outcome::Downloaded(staged) => {
            let staging =
                tempfile::tempdir().map_err(|error| AppError::Internal(error.to_string()))?;
            let path = staging.path().join(&staged.original_filename);
            tokio::fs::write(&path, &staged.bytes)
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?;
            let detected =
                crate::support::paperclip::content_type_detector::detect_detached(&path).await;
            if !super::account::AVATAR_IMAGE_MIME_TYPES.contains(&detected.as_str())
                || staged.size >= super::account::AVATAR_LIMIT as usize
            {
                return Ok(AvatarAssignment::Done);
            }
            let Ok(prepared) = attachmentable::prepare_attachment_detached(
                &path,
                &staged.original_filename,
                &detected,
                false,
            )
            .await
            else {
                return Ok(AvatarAssignment::Done);
            };

            let old = account.avatar_attachment();
            account.avatar_content_type = Some(prepared.content_type);
            account.avatar_file_name = Some(prepared.file_name);
            account.avatar_file_size = Some(prepared.file_size);
            account.avatar_updated_at = Some(Utc::now().naive_utc());
            let attachment = account.avatar_attachment();
            let processed = match write::process_detached(&attachment, &path).await {
                Ok(processed) => processed,
                Err(_) => {
                    account.avatar_content_type = None;
                    account.avatar_file_name = None;
                    account.avatar_file_size = None;
                    account.avatar_updated_at = None;
                    return Ok(AvatarAssignment::Done);
                }
            };
            sqlx::query(
                "UPDATE accounts SET avatar_content_type=$2,avatar_file_name=$3,\
                 avatar_file_size=$4,avatar_updated_at=$5,updated_at=now() WHERE id=$1",
            )
            .bind(account.id)
            .bind(&account.avatar_content_type)
            .bind(&account.avatar_file_name)
            .bind(account.avatar_file_size)
            .bind(account.avatar_updated_at)
            .execute(pool)
            .await?;
            if let Err(error) =
                write::save(&attachment, storage.options, &processed, storage.store).await
            {
                let _ = write::destroy(&attachment, storage.options, storage.store).await;
                return Err(AppError::Internal(error.to_string()));
            }
            let _ = write::destroy(&old, storage.options, storage.store).await;
            Ok(AvatarAssignment::Done)
        }
    }
}

async fn unique_omniauth_username(pool: &PgPool, uid: &str) -> AppResult<String> {
    let starting = valid_omniauth_username(uid);
    let mut username = starting.clone();
    let mut index = 0_u64;
    loop {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM accounts \
             WHERE domain IS NULL AND lower(username)=lower($1))",
        )
        .bind(&username)
        .fetch_one(pool)
        .await?;
        if !exists {
            return Ok(username);
        }
        index += 1;
        let suffix = format!("_{index}");
        let available = crate::models::account::USERNAME_LENGTH_LIMIT.saturating_sub(suffix.len());
        username = format!(
            "{}{suffix}",
            starting.chars().take(available).collect::<String>()
        );
    }
}

async fn create_omniauth_user(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    auth: &OmniauthAuth,
    uid: &str,
    email_policy: &ExternalEmailPolicy,
    avatar: AvatarImport<'_>,
    now: DateTime<Utc>,
) -> AppResult<PersistedUser> {
    let (email, verified) = omniauth_email(auth);
    let username = unique_omniauth_username(pool, uid).await?;
    if username.is_empty() {
        return Err(crate::app::lib::validation_error_formatter::validation(&[
            crate::app::lib::validation_error_formatter::Entry::new(
                crate::models::account::MODEL_NAME,
                "username",
                "invalid",
            )
            .nested(crate::models::user::MODEL_NAME, "account"),
        ]));
    }
    let email = email.unwrap_or_else(|| format!("{TEMP_EMAIL_PREFIX}-{uid}-{}.com", auth.provider));
    let display_name = omniauth_display_name(&auth.info);
    let mut user = create_external_user(
        pool,
        redis,
        ExternalUser {
            username: &username,
            email: &email,
            display_name: Some(&display_name),
            confirmed: verified,
        },
        email_policy,
        now,
    )
    .await?;

    if let Some(image) = auth
        .info
        .image
        .as_deref()
        .filter(|url| omniauth_image_url(url))
    {
        let mut account = super::account::find(pool, user.account_id).await?;
        let AvatarImport { storage, fetch } = avatar;
        let assignment = assign_omniauth_avatar(pool, &mut account, image, &storage, fetch).await;
        let assignment = match assignment {
            Ok(assignment) => assignment,
            Err(error) => {
                let _ = sqlx::query("DELETE FROM users WHERE id=$1")
                    .bind(user.id)
                    .execute(pool)
                    .await;
                let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
                    .bind(user.account_id)
                    .execute(pool)
                    .await;
                return Err(error);
            }
        };
        if assignment == AvatarAssignment::UnexpectedResponse {
            sqlx::query("UPDATE accounts SET avatar_remote_url=NULL,updated_at=now() WHERE id=$1")
                .bind(account.id)
                .execute(pool)
                .await?;
        }
    }
    user = PersistedUser::find(pool, user.id).await?;
    user.trigger_created_webhook(redis).await?;
    if verified {
        if user.approved {
            user.prepare_new_user(redis, now).await?;
        } else {
            user.notify_staff_about_pending_account(pool, redis).await?;
        }
    }
    Ok(user)
}

pub fn omniauth_image_url(value: &str) -> bool {
    crate::vendor::ruby_uri::parse(value)
        .ok()
        .is_some_and(|uri| matches!(uri.scheme.as_deref(), Some("http") | Some("https")))
}

pub async fn find_for_omniauth(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    config: &OmniauthConfig,
    auth: &OmniauthAuth,
    signed_in_user_id: Option<i64>,
    avatar: AvatarImport<'_>,
    now: DateTime<Utc>,
) -> AppResult<PersistedUser> {
    let uid = auth
        .normalized_uid()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    crate::models::identity::MODEL_NAME,
                    "uid",
                    "blank",
                ),
            ])
        })?;
    let identity: Option<(i64, Option<i64>)> =
        sqlx::query_as("SELECT id,user_id FROM identities WHERE uid=$1 AND provider=$2")
            .bind(uid)
            .bind(&auth.provider)
            .fetch_optional(pool)
            .await?;
    let (identity_id, identity_user_id) = identity
        .map(|(id, user_id)| (Some(id), user_id))
        .unwrap_or((None, None));

    let (email, verified) = omniauth_email(auth);
    let mut user_id = signed_in_user_id.or(identity_user_id);
    if user_id.is_none() && config.allow_unsafe_reattach && verified {
        if let Some(email) = email.as_deref() {
            let candidate: Option<i64> =
                sqlx::query_scalar("SELECT id FROM users WHERE email=$1 LIMIT 1")
                    .bind(email)
                    .fetch_optional(pool)
                    .await?;
            if let Some(candidate) = candidate {
                let already_attached: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM identities \
                     WHERE provider=$1 AND user_id=$2)",
                )
                .bind(&auth.provider)
                .bind(candidate)
                .fetch_one(pool)
                .await?;
                if !already_attached {
                    user_id = Some(candidate);
                }
            }
        }
    }
    let user = if let Some(user_id) = user_id {
        PersistedUser::find(pool, user_id).await?
    } else {
        create_omniauth_user(pool, redis, auth, uid, &config.email_policy, avatar, now).await?
    };
    if identity_user_id.is_none() {
        if let Some(identity_id) = identity_id {
            sqlx::query("UPDATE identities SET user_id=$2,updated_at=now() WHERE id=$1")
                .bind(identity_id)
                .bind(user.id)
                .execute(pool)
                .await?;
        } else {
            sqlx::query(
                "INSERT INTO identities (uid,provider,user_id,created_at,updated_at) \
                 VALUES ($1,$2,$3,$4,$4)",
            )
            .bind(uid)
            .bind(&auth.provider)
            .bind(user.id)
            .bind(now.naive_utc())
            .execute(pool)
            .await?;
        }
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ldap_filter_escaping_matches_rfc4515_bytes() {
        assert_eq!(ldap_filter_escape("a*(b)\\\0"), r"a\2A\28b\29\5C\00");
    }

    #[test]
    fn uid_conversion_replaces_each_configured_character() {
        let mut config = LdapConfig {
            host: String::new(),
            port: 389,
            method: LdapMethod::Plain,
            base: String::new(),
            uid: "cn".to_owned(),
            mail: "mail".to_owned(),
            bind_dn: String::new(),
            password: String::new(),
            tls_no_verify: false,
            search_filter: String::new(),
            uid_conversion_enabled: true,
            uid_conversion_search: ".,- ".to_owned(),
            uid_conversion_replace: "_".to_owned(),
            email_policy: ExternalEmailPolicy::default(),
        };
        assert_eq!(
            converted_uid("first.last-name", &config).unwrap(),
            "first_last_name"
        );
        config.search_filter = "(&(%<uid>s=%<email>s)(mail=%<mail>s)(n=100%%))".to_owned();
        assert_eq!(
            ldap_search_filter(&config, r"a\2Ab").unwrap(),
            r"(&(cn=a\2Ab)(mail=mail)(n=100%))"
        );
        config.search_filter = "%<unknown>s".to_owned();
        assert!(ldap_search_filter(&config, "a").is_err());
        config.uid_conversion_enabled = false;
        assert_eq!(converted_uid("first.last", &config).unwrap(), "first.last");

        let mut attributes = std::collections::HashMap::new();
        attributes.insert("cn".to_owned(), vec!["ada".to_owned()]);
        assert_eq!(ldap_entry_attributes(&attributes, &config), Ok(None));

        config.uid_conversion_enabled = true;
        for (replacement, expected) in [
            ("\\1", "firstlast"),
            ("\\&", "first.last"),
            ("\\\\", "first\\last"),
            ("a\\&b", "firsta.blast"),
        ] {
            config.uid_conversion_search = ".".to_owned();
            config.uid_conversion_replace = replacement.to_owned();
            assert_eq!(converted_uid("first.last", &config).unwrap(), expected);
        }
    }

    #[test]
    fn omniauth_string_helpers_match_the_model_limits() {
        assert_eq!(email_present(None), None);
        assert_eq!(email_present(Some("change@me-provider.com")), Some(false));
        assert_eq!(email_present(Some("real@example.com")), Some(true));
        assert_eq!(valid_omniauth_username("A.b-c_1@example.com"), "Abc_1");
        let info = OmniauthInfo {
            first_name: Some("Ada".to_owned()),
            last_name: Some("Lovelace".to_owned()),
            ..OmniauthInfo::default()
        };
        assert_eq!(omniauth_display_name(&info), "Ada Lovelace");
    }
}
