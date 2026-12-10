use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use futures_util::{stream, StreamExt};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::models::account::{AccountRow, COLUMNS as ACCOUNT_COLUMNS};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("No account(s) given")]
    NoAccounts,
    #[error("No such account")]
    NoAccount,
    #[error("No user with such username")]
    NoUser,
    #[error("Use username or --email, not both")]
    DeleteSelectorConflict,
    #[error("No username provided")]
    NoUsername,
    #[error("No user with such email")]
    NoUserEmail,
    #[error("Cannot find user role with that name")]
    MissingRole,
    #[error("Please specify either --follows or --followers, or both")]
    MissingRelationshipDirection,
    #[error("Use --replay or --target, not both")]
    MigrationConflict,
    #[error("Use either --replay or --target")]
    MissingMigrationMode,
    #[error("No such account: {0}")]
    MissingMigrationAccount(String),
    #[error("The specified account has not performed any migration")]
    MissingMigration,
    #[error(
        "The specified account is not redirecting to its last migration target. Use --force if you want to replay the migration anyway"
    )]
    ReplayTargetMismatch,
    #[error("The specified target account could not be found: {0}")]
    MissingMigrationTarget(String),
    #[error(
        "The specified account is redirecting to a different target account. Use --force if you want to change the migration target"
    )]
    MigrationTargetMismatch,
    #[error("Error: {0}")]
    MigrationValidation(String),
    #[error("{0}")]
    CreateValidation(String),
    #[error("Number must be positive")]
    NegativeNumber,
    #[error("Cannot run with this concurrency setting, must be at least 1")]
    InvalidConcurrency,
    #[error(
        "Accounts don't have the same public key, might not be duplicates!\nOverride with --force"
    )]
    PublicKeyMismatch,
    #[error("No such account ({0})")]
    MissingMergeAccount(String),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Application(#[from] crate::error::AppError),
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    #[error(transparent)]
    OpenSsl(#[from] openssl::error::ErrorStack),
    #[error(transparent)]
    Encryption(#[from] crate::vendor::active_record_encryption::Error),
}

async fn local_accounts(pool: &PgPool) -> Result<Vec<AccountRow>, sqlx::Error> {
    sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NULL AND suspended_at IS NULL ORDER BY id"
    )))
    .fetch_all(pool)
    .await
}

async fn rotate_one(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    account: &AccountRow,
    delay_seconds: f64,
) -> Result<(), Error> {
    let old_key =
        crate::models::keypair::local_signing_key(pool, account.id, Utc::now().naive_utc())
            .await?
            .ok_or_else(|| {
                crate::error::AppError::Internal("account has no local signing key".to_owned())
            })?;
    let environment = crate::config::env::process();
    let encryption = crate::vendor::active_record_encryption::Config::from_env(environment);
    let old_private_key = match encryption.as_ref() {
        Some(encryption) => old_key.private_key(encryption)?,
        None => old_key.encrypted_private_key.clone(),
    }
    .ok_or_else(|| {
        crate::error::AppError::Internal("account signing key has no private key".to_owned())
    })?;
    let (private_key, public_key) = crate::models::account::generate_keys_detached().await?;
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM keypairs WHERE account_id=$1")
        .bind(account.id)
        .execute(&mut *transaction)
        .await?;
    crate::models::keypair::insert_local(
        &mut transaction,
        account.id,
        "#main-key",
        &public_key,
        &private_key,
    )
    .await?;
    sqlx::query(
        "UPDATE accounts SET public_key='',updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
    )
    .bind(account.id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    account.trigger_update_webhooks(redis).await?;
    account
        .announce_to_subscribed_fasp(
            redis,
            crate::models::account::FaspLifecycleEvent::Update,
            &account_uri(ap_ctx, account),
            false,
        )
        .await?;
    crate::app::workers::perform_in(
        redis,
        crate::app::workers::activitypub_update_distribution(),
        delay_seconds,
        vec![
            serde_json::json!(account.id),
            serde_json::json!({
                "sign_with": {
                    "private_key": old_private_key,
                    "local_fragment": old_key.local_fragment,
                    "type": "rsa"
                }
            }),
        ],
    )
    .await?;
    Ok(())
}

pub async fn rotate(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    username: Option<&str>,
    all: bool,
) -> Result<usize, Error> {
    if all {
        let accounts = local_accounts(pool).await?;
        for (index, account) in accounts.iter().enumerate() {
            let delay = (index / 1_000) as f64 * 300.0;
            rotate_one(pool, redis, ap_ctx, account, delay).await?;
        }
        return Ok(accounts.len());
    }
    let Some(username) = username.filter(|value| !is_blank(value)) else {
        return Err(Error::NoAccounts);
    };
    let account = crate::models::account::find_local(pool, username)
        .await?
        .ok_or(Error::NoAccount)?;
    rotate_one(pool, redis, ap_ctx, &account, 0.0).await?;
    Ok(1)
}

pub fn rotate_output(all: bool, count: usize) -> String {
    if all {
        format!("OK, rotated keys for {count} accounts\n")
    } else {
        "OK\n".to_owned()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateOptions {
    pub email: String,
    pub confirmed: bool,
    pub role: Option<String>,
    pub reattach: bool,
    pub force: bool,
    pub approve: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateOutcome {
    Created(String),
    UsernameInUse,
}

fn create_error(error: crate::error::AppError) -> Error {
    match error {
        crate::error::AppError::RecordInvalid(validation) => {
            let mut output = String::new();
            let locale = crate::app::lib::validation_error_formatter::current_locale();
            for detail in validation.details(&locale) {
                for kind in detail.errors {
                    output.push_str(&format!(
                        "Failure/Error: {}\n    {}\n",
                        detail.attribute, kind
                    ));
                }
            }
            Error::CreateValidation(output)
        }
        other => Error::Application(other),
    }
}

pub async fn create(
    context: &mut crate::app::services::delete_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    username: &str,
    options: &CreateOptions,
    sign_up_context: &crate::models::user::SignUpContext<'_>,
    now: DateTime<Utc>,
) -> Result<CreateOutcome, Error> {
    let role_id = if let Some(role) = &options.role {
        Some(
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM user_roles WHERE name=$1 ORDER BY id LIMIT 1",
            )
            .bind(role)
            .fetch_optional(context.pool)
            .await?
            .ok_or(Error::MissingRole)?,
        )
    } else {
        None
    };
    let mut existing = if options.reattach {
        crate::models::account::find_local(context.pool, username).await?
    } else {
        None
    };
    if let Some(account) = existing.as_mut() {
        let has_user: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE account_id=$1)")
                .bind(account.id)
                .fetch_one(context.pool)
                .await?;
        if has_user && !options.force {
            return Ok(CreateOutcome::UsernameInUse);
        }
        if has_user {
            crate::app::services::delete_account_service::call(
                context,
                storage,
                account,
                &crate::app::services::delete_account_service::Options {
                    reserve_email: false,
                    reserve_username: false,
                    ..crate::app::services::delete_account_service::Options::default()
                },
            )
            .await?;
            account
                .announce_to_subscribed_fasp(
                    context.redis,
                    crate::models::account::FaspLifecycleEvent::Delete,
                    &account_uri(context.ap_ctx, account),
                    false,
                )
                .await?;
            existing = None;
        }
    }
    let password = crate::vendor::secure_random::hex(16);
    let signup_username = if existing.is_some() {
        format!("reattach_{}", crate::vendor::secure_random::hex(6))
    } else {
        username.to_owned()
    };
    let reattached = existing.is_some();
    let reattached_update = existing.as_ref().is_some_and(|account| {
        account.suspended_at.is_some() || account.requested_deletion_at.is_some()
    });
    let sign_up = crate::models::user::SignUp {
        email: Some(options.email.clone()),
        password: Some(password.clone()),
        password_confirmation: Some(password.clone()),
        agreement: true,
        username: Some(signup_username),
        bypass_registration_checks: true,
        ..crate::models::user::SignUp::default()
    };
    let mut transaction = context.pool.begin().await?;
    let mut created = crate::models::user::create_sign_up_in_transaction(
        context.pool,
        &mut transaction,
        &sign_up,
        sign_up_context,
        now,
    )
    .await
    .map_err(create_error)?;
    if let Some(mut account) = existing {
        sqlx::query("UPDATE users SET account_id=$2 WHERE id=$1")
            .bind(created.user.id)
            .bind(account.id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM accounts WHERE id=$1")
            .bind(created.account.id)
            .execute(&mut *transaction)
            .await?;
        if reattached_update {
            sqlx::query(
                "UPDATE accounts SET suspended_at=NULL,requested_deletion_at=NULL,\
                 updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
            )
            .bind(account.id)
            .execute(&mut *transaction)
            .await?;
        }
        account.suspended_at = None;
        account.requested_deletion_at = None;
        created.user.account_id = account.id;
        created.account = account;
    }
    if let Some(role_id) = role_id {
        let everyone = crate::models::user_role::UserRoleRow::everyone(context.pool).await?;
        let role_id = (role_id != everyone.id).then_some(role_id);
        sqlx::query("UPDATE users SET role_id=$2,updated_at=now() WHERE id=$1")
            .bind(created.user.id)
            .bind(role_id)
            .execute(&mut *transaction)
            .await?;
        created.user.role_id = role_id;
    }
    transaction.commit().await?;
    created
        .account
        .enqueue_accounts_index(context.redis)
        .await?;
    if !reattached {
        created
            .account
            .announce_to_subscribed_fasp(
                context.redis,
                crate::models::account::FaspLifecycleEvent::New,
                &account_uri(context.ap_ctx, &created.account),
                false,
            )
            .await?;
    } else if reattached_update {
        created
            .account
            .trigger_update_webhooks(context.redis)
            .await?;
        created
            .account
            .announce_to_subscribed_fasp(
                context.redis,
                crate::models::account::FaspLifecycleEvent::Update,
                &account_uri(context.ap_ctx, &created.account),
                false,
            )
            .await?;
    }
    created.user.trigger_created_webhook(context.redis).await?;
    if options.confirmed {
        created
            .user
            .mark_email_as_confirmed(
                context.pool,
                context.redis,
                sign_up_context.registrations_mode,
                false,
                now,
            )
            .await?;
    } else if let Some(token) = created.confirmation_token {
        // A user created disabled (`mails_disabled?`) gets the mail once enabled.
        crate::app::workers::user_mail_delivery::enqueue(
            context.redis,
            created.user.id,
            crate::app::workers::user_mail_delivery::Action::ConfirmationInstructions { token },
            &crate::models::user::mailer_locale(),
            None,
        )
        .await?;
    }
    if options.approve {
        created
            .user
            .approve(context.pool, context.redis, now)
            .await?;
    }
    Ok(CreateOutcome::Created(password))
}

pub fn create_output(outcome: &CreateOutcome) -> String {
    match outcome {
        CreateOutcome::Created(password) => format!("OK\nNew password: {password}\n"),
        CreateOutcome::UsernameInUse => {
            "The chosen username is currently in use\nUse --force to reattach it anyway and delete the other user\n".to_owned()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteSummary {
    pub statuses: i64,
    pub dry_run: bool,
}

pub async fn delete(
    context: &mut crate::app::services::delete_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    username: Option<&str>,
    email: Option<&str>,
    dry_run: bool,
) -> Result<DeleteSummary, Error> {
    let username = username.filter(|value| !is_blank(value));
    let email = email.filter(|value| !is_blank(value));
    if username.is_some() && email.is_some() {
        return Err(Error::DeleteSelectorConflict);
    }
    if username.is_none() && email.is_none() {
        return Err(Error::NoUsername);
    }
    let mut account = if let Some(username) = username {
        crate::models::account::find_local(context.pool, username)
            .await?
            .ok_or(Error::NoUser)?
    } else {
        let columns = ACCOUNT_COLUMNS
            .split(',')
            .map(|column| format!("accounts.{}", column.trim()))
            .collect::<Vec<_>>()
            .join(",");
        sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM accounts JOIN users ON users.account_id=accounts.id \
             WHERE users.email=$1 ORDER BY accounts.id LIMIT 1"
        )))
        .bind(email)
        .fetch_optional(context.pool)
        .await?
        .ok_or(Error::NoUserEmail)?
    };
    let statuses = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT statuses_count FROM account_stats WHERE account_id=$1",
    )
    .bind(account.id)
    .fetch_optional(context.pool)
    .await?
    .flatten()
    .unwrap_or(0);
    if !dry_run {
        crate::app::services::delete_account_service::call(
            context,
            storage,
            &mut account,
            &crate::app::services::delete_account_service::Options {
                reserve_email: false,
                ..crate::app::services::delete_account_service::Options::default()
            },
        )
        .await?;
        account
            .announce_to_subscribed_fasp(
                context.redis,
                crate::models::account::FaspLifecycleEvent::Delete,
                &account_uri(context.ap_ctx, &account),
                false,
            )
            .await?;
    }
    Ok(DeleteSummary { statuses, dry_run })
}

pub fn delete_output(summary: DeleteSummary) -> String {
    let suffix = if summary.dry_run { " (DRY RUN)" } else { "" };
    format!(
        "Deleting user with {} statuses, this might take a while...{suffix}\nOK{suffix}\n",
        summary.statuses
    )
}

pub async fn backup(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    username: &str,
) -> Result<i64, Error> {
    let account = crate::models::account::find_local(pool, username)
        .await?
        .ok_or(Error::NoUser)?;
    let user_id: Option<i64> = crate::models::user::id_for_account(pool, account.id).await?;
    let backup = crate::models::backup::Backup::create(pool, user_id.ok_or(Error::NoUser)?).await?;
    crate::app::workers::perform_async(
        redis,
        crate::app::workers::backup(),
        vec![serde_json::json!(backup.id)],
    )
    .await?;
    Ok(backup.id)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModifyOptions {
    pub role: Option<String>,
    pub remove_role: bool,
    pub email: Option<String>,
    pub confirm: bool,
    pub enable: bool,
    pub disable: bool,
    pub disable_2fa: bool,
    pub disable_sign_in_token: bool,
    pub approve: bool,
    pub reset_password: bool,
}

pub async fn modify(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    username: &str,
    options: &ModifyOptions,
    registrations_mode: &str,
    rails_env: crate::config::RailsEnv,
    now: DateTime<Utc>,
) -> Result<Option<String>, Error> {
    let account = crate::models::account::find_local(pool, username)
        .await?
        .ok_or(Error::NoUser)?;
    let user_id: Option<i64> = crate::models::user::id_for_account(pool, account.id).await?;
    let mut user =
        crate::models::user::PersistedUser::find(pool, user_id.ok_or(Error::NoUser)?).await?;
    if let Some(role) = &options.role {
        let role_id: Option<i64> =
            sqlx::query_scalar("SELECT id FROM user_roles WHERE name=$1 ORDER BY id LIMIT 1")
                .bind(role)
                .fetch_optional(pool)
                .await?;
        let role_id = role_id.ok_or(Error::MissingRole)?;
        let everyone = crate::models::user_role::UserRoleRow::everyone(pool).await?;
        user.role_id = (role_id != everyone.id).then_some(role_id);
        sqlx::query("UPDATE users SET role_id=$2,updated_at=now() WHERE id=$1")
            .bind(user.id)
            .bind(user.role_id)
            .execute(pool)
            .await?;
    } else if options.remove_role {
        user.role_id = None;
        sqlx::query("UPDATE users SET role_id=NULL,updated_at=now() WHERE id=$1")
            .bind(user.id)
            .execute(pool)
            .await?;
    }
    if let Some(email) = &options.email {
        user.change_email(pool, redis, email, now).await?;
    }
    if options.enable || options.disable {
        user.disabled = options.disable;
        sqlx::query("UPDATE users SET disabled=$2,updated_at=now() WHERE id=$1")
            .bind(user.id)
            .bind(user.disabled)
            .execute(pool)
            .await?;
    }
    if options.approve {
        user.approved = true;
        sqlx::query("UPDATE users SET approved=TRUE,updated_at=now() WHERE id=$1")
            .bind(user.id)
            .execute(pool)
            .await?;
    }
    if options.disable_2fa {
        user.disable_two_factor(pool).await?;
    }
    if options.disable_sign_in_token {
        crate::models::concerns::user::sign_in_token::disable(pool, redis, user.id).await?;
    }
    let password = options
        .reset_password
        .then(|| crate::vendor::secure_random::hex(16));
    if let Some(password) = &password {
        user.change_password(
            pool,
            redis,
            password,
            None,
            crate::vendor::devise::stretches(rails_env),
            now.naive_utc(),
        )
        .await?;
    }
    if options.confirm {
        let _ = user
            .confirm(pool, redis, registrations_mode, false, now)
            .await?;
    }
    Ok(password)
}

pub fn modify_output(password: Option<&str>) -> String {
    match password {
        Some(password) => format!("OK\nNew password: {password}\n"),
        None => "OK\n".to_owned(),
    }
}

pub async fn approve(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    username: Option<&str>,
    all: bool,
    number: Option<i64>,
    now: DateTime<Utc>,
) -> Result<bool, Error> {
    if number.is_some_and(|value| value < 0) {
        return Err(Error::NegativeNumber);
    }
    let user_ids = if all {
        sqlx::query_scalar("SELECT id FROM users WHERE approved=FALSE ORDER BY id")
            .fetch_all(pool)
            .await?
    } else if number.is_some_and(|value| value > 0) {
        sqlx::query_scalar(
            "SELECT id FROM users WHERE approved=FALSE ORDER BY created_at ASC,id ASC LIMIT $1",
        )
        .bind(number.unwrap_or_default())
        .fetch_all(pool)
        .await?
    } else if let Some(username) = username.filter(|value| !is_blank(value)) {
        let account = crate::models::account::find_local(pool, username)
            .await?
            .ok_or(Error::NoAccount)?;
        crate::models::user::id_for_account(pool, account.id)
            .await?
            .into_iter()
            .collect()
    } else {
        return Ok(false);
    };
    for id in user_ids {
        let mut user = crate::models::user::PersistedUser::find(pool, id).await?;
        user.approve(pool, redis, now).await?;
    }
    Ok(true)
}

fn split_acct(value: &str) -> (&str, Option<&str>) {
    let mut parts = value.split('@');
    (parts.next().unwrap_or_default(), parts.next())
}

fn account_uri(ctx: &crate::app::serializers::ap_serializer::Ctx, account: &AccountRow) -> String {
    ctx.uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
        crate::app::lib::inline_renderer::account_ref(account),
    ))
    .unwrap_or_else(|| account.uri.clone())
}

pub async fn merge(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    from_acct: &str,
    to_acct: &str,
    force: bool,
) -> Result<(), Error> {
    let (from_username, from_domain) = split_acct(from_acct);
    let from = crate::models::account::find_remote(pool, from_username, from_domain)
        .await?
        .filter(|account| !account.is_local())
        .ok_or_else(|| Error::MissingMergeAccount(from_acct.to_owned()))?;
    let (to_username, to_domain) = split_acct(to_acct);
    let to = crate::models::account::find_remote(pool, to_username, to_domain)
        .await?
        .filter(|account| !account.is_local())
        .ok_or_else(|| Error::MissingMergeAccount(to_acct.to_owned()))?;
    if from.public_key != to.public_key && !force {
        return Err(Error::PublicKeyMismatch);
    }
    to.merge_with(pool, redis, from.id).await?;
    crate::models::account::destroy(pool, redis, storage, &from).await?;
    from.enqueue_accounts_index(redis).await?;
    from.announce_to_subscribed_fasp(
        redis,
        crate::models::account::FaspLifecycleEvent::Delete,
        &account_uri(ap_ctx, &from),
        false,
    )
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchSummary {
    pub visited: usize,
    pub changed: usize,
    pub processed_ids: Vec<i64>,
    pub errors: Vec<(i64, String)>,
}

async fn prunable_accounts(pool: &PgPool) -> Result<Vec<AccountRow>, sqlx::Error> {
    sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NOT NULL \
         AND actor_type NOT IN ('Application','Service') \
         AND suspended_at IS NULL AND silenced_at IS NULL AND actor_type != 'Group' \
         AND NOT EXISTS(SELECT 1 FROM mentions WHERE mentions.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM favourites WHERE favourites.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM statuses WHERE statuses.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM follows WHERE follows.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM follows WHERE follows.target_account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM blocks WHERE blocks.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM blocks WHERE blocks.target_account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM mutes WHERE mutes.target_account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM reports WHERE reports.target_account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM follow_requests WHERE follow_requests.account_id=accounts.id) \
         AND NOT EXISTS(SELECT 1 FROM follow_requests WHERE follow_requests.target_account_id=accounts.id) \
         ORDER BY id"
    )))
    .fetch_all(pool)
    .await
}

pub async fn prune(
    pool: &PgPool,
    redis: &ConnectionManager,
    paperclip: &crate::support::paperclip::attachment::Options,
    backend: &crate::support::paperclip::storage::Backend,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    concurrency: i64,
    dry_run: bool,
) -> Result<BatchSummary, Error> {
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let rows = prunable_accounts(pool).await?;
    let visited = rows.len();
    let results = stream::iter(rows.into_iter().map(|account| {
        let pool = pool.clone();
        let mut redis = redis.clone();
        let paperclip = paperclip.clone();
        let backend = backend.clone();
        let ap_ctx = ap_ctx.clone();
        async move {
            let id = account.id;
            let outcome = async {
                if !dry_run {
                    let storage = crate::models::concerns::attachmentable::Storage {
                        options: &paperclip,
                        store: &backend,
                    };
                    crate::models::account::destroy(&pool, &mut redis, &storage, &account).await?;
                    account.enqueue_accounts_index(&mut redis).await?;
                    account
                        .announce_to_subscribed_fasp(
                            &mut redis,
                            crate::models::account::FaspLifecycleEvent::Delete,
                            &account_uri(&ap_ctx, &account),
                            false,
                        )
                        .await?;
                }
                Ok::<_, crate::error::AppError>(())
            }
            .await;
            (id, outcome)
        }
    }))
    .buffer_unordered(concurrency as usize)
    .collect::<Vec<_>>()
    .await;
    let mut summary = BatchSummary {
        visited,
        ..BatchSummary::default()
    };
    for (id, result) in results {
        match result {
            Ok(()) => summary.changed += 1,
            Err(error) => summary.errors.push((id, error.to_string())),
        }
    }
    Ok(summary)
}

pub fn prune_output(summary: &BatchSummary, dry_run: bool) -> String {
    format!(
        "OK, pruned {} accounts{}\n",
        summary.changed,
        if dry_run { " (DRY RUN)" } else { "" }
    )
}

pub trait CullFetcher: Send + Sync {
    fn head(&self, uri: &str) -> Result<u16, String>;
}

pub struct HttpCullFetcher {
    environment: crate::app::lib::request::Environment,
    date: String,
}

impl HttpCullFetcher {
    pub fn new(environment: crate::app::lib::request::Environment, now: DateTime<Utc>) -> Self {
        Self {
            environment,
            date: crate::app::services::activitypub_context::http_date(now),
        }
    }
}

impl CullFetcher for HttpCullFetcher {
    fn head(&self, uri: &str) -> Result<u16, String> {
        crate::app::lib::request::PreparedRequest::new(
            "head",
            uri,
            &self.date,
            None,
            &self.environment,
        )
        .and_then(|request| request.perform(None))
        .map(|response| response.code)
        .map_err(|error| format!("{error:?}"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CullSummary {
    pub visited: usize,
    pub removed: usize,
    pub unavailable_domains: Vec<String>,
    pub errors: Vec<(i64, String)>,
}

pub async fn cull(
    context: &mut crate::app::services::delete_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    fetcher: std::sync::Arc<dyn CullFetcher>,
    domains: &[String],
    concurrency: i64,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<CullSummary, Error> {
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let rows = if domains.is_empty() {
        sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NOT NULL AND protocol=$1 ORDER BY id"
        )))
        .bind(crate::models::account::PROTOCOL_ACTIVITYPUB)
        .fetch_all(context.pool)
        .await?
    } else {
        sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NOT NULL AND protocol=$1 \
             AND domain=ANY($2) ORDER BY id"
        )))
        .bind(crate::models::account::PROTOCOL_ACTIVITYPUB)
        .bind(domains)
        .fetch_all(context.pool)
        .await?
    };
    let mut summary = CullSummary {
        visited: rows.len(),
        ..CullSummary::default()
    };
    let threshold = now - chrono::Duration::days(7);
    let mut unavailable = std::collections::HashSet::new();
    let candidates = rows
        .into_iter()
        .filter(|account| {
            account.updated_at < threshold.naive_utc()
                && account
                    .last_webfingered_at
                    .is_none_or(|stamp| stamp < threshold.naive_utc())
        })
        .collect::<Vec<_>>();
    for chunk in candidates.chunks(concurrency as usize) {
        let probes = chunk
            .iter()
            .filter(|account| {
                account
                    .domain
                    .as_ref()
                    .is_none_or(|domain| !unavailable.contains(domain))
            })
            .cloned()
            .map(|account| {
                let fetcher = fetcher.clone();
                tokio::task::spawn_blocking(move || {
                    let result = fetcher.head(&account.uri);
                    (account, result)
                })
            })
            .collect::<Vec<_>>();
        for probe in probes {
            let (mut account, result) = probe
                .await
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
            let code = match result {
                Ok(code) => code,
                Err(_) => {
                    if let Some(domain) = &account.domain {
                        unavailable.insert(domain.clone());
                    }
                    0
                }
            };
            if matches!(code, 404 | 410) {
                if !dry_run {
                    let result = crate::app::services::delete_account_service::call(
                        context,
                        storage,
                        &mut account,
                        &crate::app::services::delete_account_service::Options {
                            reserve_username: false,
                            ..crate::app::services::delete_account_service::Options::default()
                        },
                    )
                    .await;
                    if let Err(error) = result {
                        summary.errors.push((account.id, error.to_string()));
                        continue;
                    }
                    account
                        .announce_to_subscribed_fasp(
                            context.redis,
                            crate::models::account::FaspLifecycleEvent::Delete,
                            &account_uri(context.ap_ctx, &account),
                            false,
                        )
                        .await?;
                }
                summary.removed += 1;
            } else if let Err(error) =
                sqlx::query("UPDATE accounts SET updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1")
                    .bind(account.id)
                    .execute(context.pool)
                    .await
            {
                summary.errors.push((account.id, error.to_string()));
            }
        }
    }
    summary.unavailable_domains = unavailable.into_iter().collect();
    summary.unavailable_domains.sort();
    Ok(summary)
}

pub fn cull_output(summary: &CullSummary, dry_run: bool) -> String {
    let mut output = format!(
        "Visited {} accounts, removed {}{}\n",
        summary.visited,
        summary.removed,
        if dry_run { " (DRY RUN)" } else { "" }
    );
    if !summary.unavailable_domains.is_empty() {
        output.push_str("The following domains were not available during the check:\n");
        for domain in &summary.unavailable_domains {
            output.push_str(&format!("  {domain}\n"));
        }
    }
    output
}

pub async fn follow(
    pool: &PgPool,
    redis: &ConnectionManager,
    config: &crate::config::MastodonConfig,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    username: &str,
    concurrency: i64,
) -> Result<BatchSummary, Error> {
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let target = crate::models::account::find_local(pool, username)
        .await?
        .ok_or(Error::NoAccount)?;
    let sources = local_accounts(pool).await?;
    let visited = sources.len();
    let results = stream::iter(sources.into_iter().map(|source| {
        let pool = pool.clone();
        let mut redis = redis.clone();
        let target = target.clone();
        async move {
            let id = source.id;
            let result = crate::app::services::follow_service::call(
                &pool,
                &mut redis,
                config,
                &source,
                Some(&target),
                &crate::app::services::follow_service::Options {
                    bypass_limit: true,
                    ..crate::app::services::follow_service::Options::default()
                },
                &|request| {
                    crate::app::serializers::ap_hydrate::relation_payload(
                        &renderer.ctx,
                        &source,
                        &target,
                        request.id,
                        request.uri.clone(),
                        crate::app::serializers::ap_serializer::follow,
                    )
                },
            )
            .await
            .map(|_| true);
            (id, result)
        }
    }))
    .buffer_unordered(concurrency as usize)
    .collect::<Vec<_>>()
    .await;
    Ok(batch_summary(visited, results))
}

pub async fn unfollow(
    pool: &PgPool,
    redis: &ConnectionManager,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    acct: &str,
    concurrency: i64,
) -> Result<BatchSummary, Error> {
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    let (username, domain) = split_acct(acct);
    let target = crate::models::account::find_remote(pool, username, domain)
        .await?
        .ok_or(Error::NoAccount)?;
    let columns = ACCOUNT_COLUMNS
        .split(',')
        .map(|column| format!("accounts.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(",");
    let sources = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM accounts JOIN follows ON follows.account_id=accounts.id \
         WHERE follows.target_account_id=$1 AND accounts.domain IS NULL ORDER BY accounts.id"
    )))
    .bind(target.id)
    .fetch_all(pool)
    .await?;
    let visited = sources.len();
    let results = stream::iter(sources.into_iter().map(|source| {
        let pool = pool.clone();
        let mut redis = redis.clone();
        let target = target.clone();
        async move {
            let id = source.id;
            let result = crate::app::services::unfollow_service::call(
                &pool,
                &mut redis,
                &source,
                &target,
                false,
                |follow_id| {
                    crate::app::serializers::ap_hydrate::relation_payload(
                        &renderer.ctx,
                        &source,
                        &target,
                        follow_id,
                        None,
                        crate::app::serializers::ap_serializer::undo_follow,
                    )
                },
                |request_id| {
                    crate::app::serializers::ap_hydrate::relation_payload(
                        &renderer.ctx,
                        &target,
                        &source,
                        request_id,
                        None,
                        crate::app::serializers::ap_serializer::reject_follow,
                    )
                },
            )
            .await
            .map(|_| true);
            (id, result)
        }
    }))
    .buffer_unordered(concurrency as usize)
    .collect::<Vec<_>>()
    .await;
    Ok(batch_summary(visited, results))
}

fn batch_summary(
    visited: usize,
    results: Vec<(i64, Result<bool, crate::error::AppError>)>,
) -> BatchSummary {
    let mut summary = BatchSummary {
        visited,
        processed_ids: results.iter().map(|(id, _)| *id).collect(),
        ..BatchSummary::default()
    };
    for (id, result) in results {
        match result {
            Ok(true) => summary.changed += 1,
            Ok(false) => {}
            Err(error) => summary.errors.push((id, error.to_string())),
        }
    }
    summary
}

pub fn follow_output(summary: &BatchSummary) -> String {
    format!("OK, followed target from {} accounts\n", summary.visited)
}

pub fn unfollow_output(summary: &BatchSummary) -> String {
    format!("OK, unfollowed target from {} accounts\n", summary.visited)
}

pub async fn reset_relationships(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    username: &str,
    follows: bool,
    followers: bool,
) -> Result<BatchSummary, Error> {
    if !follows && !followers {
        return Err(Error::MissingRelationshipDirection);
    }
    let account = crate::models::account::find_local(pool, username)
        .await?
        .ok_or(Error::NoAccount)?;
    let mut pairs = Vec::new();
    if follows {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT target_account_id FROM follows WHERE account_id=$1 ORDER BY id",
        )
        .bind(account.id)
        .fetch_all(pool)
        .await?;
        pairs.extend(ids.into_iter().map(|id| (account.id, id)));
    }
    if followers {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT account_id FROM follows WHERE target_account_id=$1 ORDER BY id",
        )
        .bind(account.id)
        .fetch_all(pool)
        .await?;
        pairs.extend(ids.into_iter().map(|id| (id, account.id)));
    }
    let mut summary = BatchSummary {
        visited: pairs.len(),
        ..BatchSummary::default()
    };
    for (source_id, target_id) in pairs {
        let source = match crate::models::account::find(pool, source_id).await {
            Ok(account) => account,
            Err(error) => {
                summary.errors.push((target_id, error.to_string()));
                continue;
            }
        };
        let target = match crate::models::account::find(pool, target_id).await {
            Ok(account) => account,
            Err(error) => {
                summary.errors.push((target_id, error.to_string()));
                continue;
            }
        };
        let result = crate::app::services::unfollow_service::call(
            pool,
            redis,
            &source,
            &target,
            false,
            |follow_id| {
                crate::app::serializers::ap_hydrate::relation_payload(
                    &renderer.ctx,
                    &source,
                    &target,
                    follow_id,
                    None,
                    crate::app::serializers::ap_serializer::undo_follow,
                )
            },
            |request_id| {
                crate::app::serializers::ap_hydrate::relation_payload(
                    &renderer.ctx,
                    &target,
                    &source,
                    request_id,
                    None,
                    crate::app::serializers::ap_serializer::reject_follow,
                )
            },
        )
        .await;
        match result {
            Ok(_) => summary.changed += 1,
            Err(error) => summary.errors.push((target.id, error.to_string())),
        }
    }
    if follows {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::bootstrap_timeline(),
            vec![serde_json::json!(account.id)],
        )
        .await?;
    }
    Ok(summary)
}

pub fn reset_relationships_output(summary: &BatchSummary) -> String {
    format!("Processed {} relationships\n", summary.visited)
}

pub async fn migrate(
    context: &mut crate::app::services::activitypub_process_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    username: &str,
    replay: bool,
    target: Option<&str>,
    force: bool,
    now: DateTime<Utc>,
) -> Result<(String, String), Error> {
    if replay && target.is_some() {
        return Err(Error::MigrationConflict);
    }
    if !replay && target.is_none() {
        return Err(Error::MissingMigrationMode);
    }
    let account = crate::models::account::find_local(context.pool, username)
        .await?
        .ok_or_else(|| Error::MissingMigrationAccount(username.to_owned()))?;
    let migration = if replay {
        let migration = crate::models::account_migration::AccountMigration::all_for_account(
            context.pool,
            account.id,
        )
        .await?
        .into_iter()
        .next()
        .ok_or(Error::MissingMigration)?;
        if (!force || account.moved_to_account_id == migration.target_account_id)
            && account.moved_to_account_id != migration.target_account_id
        {
            return Err(Error::ReplayTargetMismatch);
        }
        migration
    } else {
        let target_acct = target.unwrap_or_default();
        let resolved = crate::app::services::resolve_account_service::call(
            context,
            storage,
            target_acct,
            &crate::app::services::resolve_account_service::Options {
                skip_cache: true,
                ..crate::app::services::resolve_account_service::Options::default()
            },
        )
        .await?;
        let target_account = match resolved {
            Ok(Some(account)) => account,
            Ok(None) | Err(_) => {
                return Err(Error::MissingMigrationTarget(target_acct.to_owned()));
            }
        };
        if !force
            && account.moved_to_account_id.is_some()
            && account.moved_to_account_id != Some(target_account.id)
        {
            return Err(Error::MigrationTargetMismatch);
        }
        let account_uri = context
            .uris
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&account),
            ))
            .unwrap_or_else(|| account.uri.clone());
        let cooldown = crate::models::account_migration::AccountMigration::within_cooldown(
            context.pool,
            account.id,
            now,
        )
        .await?
        .is_some();
        let validation = crate::models::account_migration::validate(
            target_acct,
            account.id,
            &account_uri,
            account.moved_to_account_id,
            Some(&crate::models::account_migration::Target {
                id: target_account.id,
                also_known_as: target_account.also_known_as.as_deref().unwrap_or(&[]),
            }),
            cooldown,
            &crate::models::account_migration::Messages {
                not_found: "could not be found",
                missing_also_known_as: "is not an alias of this account",
                already_moved: "is the same account you have already moved to",
                move_to_self: "cannot be current account",
                on_cooldown: "You are on cooldown",
            },
        );
        if !validation.is_empty() {
            let messages = validation
                .iter()
                .map(|error| {
                    let attribute = match error.attribute() {
                        "base" => String::new(),
                        "acct" => "Acct ".to_owned(),
                        other => format!("{other} "),
                    };
                    format!(
                        "{attribute}{}",
                        error.message("can't be blank", "is invalid")
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Error::MigrationValidation(format!(
                "Validation failed: {messages}"
            )));
        }
        let followers_count = sqlx::query_scalar::<_, Option<i64>>(
            "SELECT followers_count FROM account_stats WHERE account_id=$1",
        )
        .bind(account.id)
        .fetch_optional(context.pool)
        .await?
        .flatten()
        .unwrap_or(0);
        crate::models::account_migration::AccountMigration::create(
            context.pool,
            account.id,
            &crate::models::account_migration::normalize_acct(target_acct),
            target_account.id,
            followers_count,
        )
        .await?
    };
    let target_id = migration.target_account_id.ok_or(Error::MissingMigration)?;
    crate::app::services::move_service::call(
        context.pool,
        context.redis,
        &crate::app::services::move_service::Migration {
            id: migration.id,
            account_id: account.id,
            target_account_id: target_id,
        },
    )
    .await?;
    let target_account = crate::models::account::find(context.pool, target_id).await?;
    Ok((account.acct(), target_account.acct()))
}

pub fn migrate_output(source: &str, target: &str) -> String {
    format!("OK, migrated {source} to {target}\n")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshSummary {
    pub processed: usize,
    pub bulk: bool,
    pub processed_ids: Vec<i64>,
    pub failures: Vec<String>,
    pub errors: Vec<(i64, String)>,
}

enum RefreshError {
    UnexpectedResponse,
    Application(crate::error::AppError),
}

impl From<crate::error::AppError> for RefreshError {
    fn from(error: crate::error::AppError) -> Self {
        Self::Application(error)
    }
}

impl From<sqlx::Error> for RefreshError {
    fn from(error: sqlx::Error) -> Self {
        Self::Application(error.into())
    }
}

impl From<redis::RedisError> for RefreshError {
    fn from(error: redis::RedisError) -> Self {
        Self::Application(error.into())
    }
}

async fn refresh_one(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    paperclip: &crate::support::paperclip::attachment::Options,
    backend: &crate::support::paperclip::storage::Backend,
    environment: &crate::app::lib::request::Environment,
    account: &mut AccountRow,
    now: DateTime<Utc>,
) -> Result<(), RefreshError> {
    crate::support::paperclip::write::destroy(&account.avatar_attachment(), paperclip, backend)
        .await
        .map_err(|error| {
            RefreshError::Application(crate::error::AppError::Internal(error.to_string()))
        })?;
    sqlx::query(
        "UPDATE accounts SET avatar_content_type=NULL,avatar_file_name=NULL,avatar_file_size=NULL,
         avatar_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
    )
    .bind(account.id)
    .execute(pool)
    .await?;
    account.clear_avatar();
    crate::support::paperclip::write::destroy(&account.header_attachment(), paperclip, backend)
        .await
        .map_err(|error| {
            RefreshError::Application(crate::error::AppError::Internal(error.to_string()))
        })?;
    sqlx::query(
        "UPDATE accounts SET header_content_type=NULL,header_file_name=NULL,header_file_size=NULL,
         header_updated_at=NULL,updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1",
    )
    .bind(account.id)
    .execute(pool)
    .await?;
    account.clear_header();
    let date = crate::app::services::activitypub_context::http_date(now);
    let avatar_url = account.avatar_remote_url.clone();
    let avatar = crate::models::account::assign_remote_media(
        account,
        crate::models::account::MediaKind::Avatar,
        avatar_url.as_deref(),
        crate::models::account::AVATAR_LIMIT as usize,
        crate::models::concerns::remotable::Fetch {
            date: &date,
            environment,
            signer: None,
        },
    )
    .await;
    if avatar.raised.is_some() {
        return Err(RefreshError::UnexpectedResponse);
    }
    let header_url = account.header_remote_url.clone();
    let header = crate::models::account::assign_remote_media(
        account,
        crate::models::account::MediaKind::Header,
        Some(&header_url),
        crate::models::account::HEADER_LIMIT as usize,
        crate::models::concerns::remotable::Fetch {
            date: &date,
            environment,
            signer: None,
        },
    )
    .await;
    if header.raised.is_some() {
        return Err(RefreshError::UnexpectedResponse);
    }
    crate::models::account::save_full_with_optional_media(pool, account).await?;
    let storage = crate::models::concerns::attachmentable::Storage {
        options: paperclip,
        store: backend,
    };
    if let Some(staged) = avatar.staged {
        crate::models::account::write_staged_media(account, &staged, &storage)
            .await
            .map_err(|error| {
                RefreshError::Application(crate::error::AppError::Internal(error.to_string()))
            })?;
    }
    if let Some(staged) = header.staged {
        crate::models::account::write_staged_media(account, &staged, &storage)
            .await
            .map_err(|error| {
                RefreshError::Application(crate::error::AppError::Internal(error.to_string()))
            })?;
    }
    account
        .announce_to_subscribed_fasp(
            redis,
            crate::models::account::FaspLifecycleEvent::Update,
            &account.uri,
            false,
        )
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct RefreshOptions<'a> {
    pub usernames: &'a [String],
    pub all: bool,
    pub domain: Option<&'a str>,
    pub concurrency: i64,
    pub dry_run: bool,
}

pub async fn refresh(
    pool: &PgPool,
    redis: &ConnectionManager,
    paperclip: &crate::support::paperclip::attachment::Options,
    backend: &crate::support::paperclip::storage::Backend,
    environment: &crate::app::lib::request::Environment,
    options: &RefreshOptions<'_>,
    now: DateTime<Utc>,
) -> Result<RefreshSummary, Error> {
    let RefreshOptions {
        usernames,
        all,
        domain,
        concurrency,
        dry_run,
    } = *options;
    if concurrency < 1 {
        return Err(Error::InvalidConcurrency);
    }
    if all || domain.is_some() {
        let rows = match domain {
            Some(domain) => {
                sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
                    "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain=$1 ORDER BY id"
                )))
                .bind(domain)
                .fetch_all(pool)
                .await?
            }
            None => {
                sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
                    "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE domain IS NOT NULL ORDER BY id"
                )))
                .fetch_all(pool)
                .await?
            }
        };
        let processed = rows.len();
        let results = stream::iter(rows.into_iter().map(|mut account| {
            let pool = pool.clone();
            let mut redis = redis.clone();
            let paperclip = paperclip.clone();
            let backend = backend.clone();
            let environment = environment.clone();
            async move {
                let id = account.id;
                let result = if dry_run {
                    Ok(())
                } else {
                    refresh_one(
                        &pool,
                        &mut redis,
                        &paperclip,
                        &backend,
                        &environment,
                        &mut account,
                        now,
                    )
                    .await
                };
                (id, result)
            }
        }))
        .buffer_unordered(concurrency as usize)
        .collect::<Vec<_>>()
        .await;
        return Ok(RefreshSummary {
            processed,
            bulk: true,
            processed_ids: results.iter().map(|(id, _)| *id).collect(),
            errors: results
                .into_iter()
                .filter_map(|(id, result)| match result {
                    Ok(()) => None,
                    Err(RefreshError::UnexpectedResponse) => {
                        Some((id, "Unexpected response".to_owned()))
                    }
                    Err(RefreshError::Application(error)) => Some((id, error.to_string())),
                })
                .collect(),
            ..RefreshSummary::default()
        });
    }
    if usernames.is_empty() {
        return Err(Error::NoAccounts);
    }
    let mut summary = RefreshSummary::default();
    for acct in usernames {
        let (username, domain) = split_acct(acct);
        let mut account = crate::models::account::find_remote(pool, username, domain)
            .await?
            .ok_or(Error::NoAccount)?;
        summary.processed += 1;
        summary.processed_ids.push(account.id);
        if dry_run {
            continue;
        }
        let mut redis = redis.clone();
        let backend = backend.clone();
        match refresh_one(
            pool,
            &mut redis,
            paperclip,
            &backend,
            environment,
            &mut account,
            now,
        )
        .await
        {
            Ok(()) => {}
            Err(RefreshError::UnexpectedResponse) => summary
                .failures
                .push(format!("{username}@{}", domain.unwrap_or_default())),
            Err(RefreshError::Application(error)) => return Err(Error::Application(error)),
        }
    }
    Ok(summary)
}

pub fn refresh_output(summary: &RefreshSummary, dry_run: bool) -> String {
    let mut output = String::new();
    for account in &summary.failures {
        output.push_str(&format!("Account failed: {account}\n"));
    }
    if summary.bulk {
        output.push_str(&format!(
            "Refreshed {} accounts{}\n",
            summary.processed,
            if dry_run { " (DRY RUN)" } else { "" }
        ));
    } else {
        output.push_str(&format!("OK{}\n", if dry_run { " (DRY RUN)" } else { "" }));
    }
    output
}
