use crate::models::concerns::user::confirmation;
use crate::vendor::ruby_string::{is_blank, is_nil_or_blank};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct User {
    pub confirmed: bool,
    pub approved: bool,
    pub disabled: bool,
    pub otp_required_for_login: bool,
    pub has_webauthn_credentials: bool,
    pub invite_id: Option<i64>,
    pub role_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccountState {
    pub unavailable: bool,
    pub memorial: bool,
    pub moved: bool,
}

/// `User#nonfunctional_reason`: why a login cannot be used, checked in upstream's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonfunctionalReason {
    PendingConfirmation,
    PendingApproval,
    AccountDeleted,
    AccountSuspended,
    Memorial,
    LoginDisabled,
    TwoFactorRequired,
}

impl NonfunctionalReason {
    /// The symbol, which is also the key under `accounts.api_errors`.
    pub fn code(self) -> &'static str {
        match self {
            Self::PendingConfirmation => "pending_confirmation",
            Self::PendingApproval => "pending_approval",
            Self::AccountDeleted => "account_deleted",
            Self::AccountSuspended => "account_suspended",
            Self::Memorial => "memorial",
            Self::LoginDisabled => "login_disabled",
            Self::TwoFactorRequired => "2fa_required",
        }
    }
}

/// The account facts `nonfunctional_reason` reads; `deleted` and `suspended` are `deleted?` and
/// `suspended?`, which both exempt the instance actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AccountStanding {
    pub deleted: bool,
    pub suspended: bool,
    pub memorial: bool,
}

impl User {
    pub fn nonfunctional_reason(
        &self,
        account: AccountStanding,
        role_requires_2fa: bool,
    ) -> Option<NonfunctionalReason> {
        if !self.confirmed {
            Some(NonfunctionalReason::PendingConfirmation)
        } else if !self.approved {
            Some(NonfunctionalReason::PendingApproval)
        } else if account.deleted {
            Some(NonfunctionalReason::AccountDeleted)
        } else if account.suspended {
            Some(NonfunctionalReason::AccountSuspended)
        } else if account.memorial {
            Some(NonfunctionalReason::Memorial)
        } else if self.disabled {
            Some(NonfunctionalReason::LoginDisabled)
        } else if self.missing_2fa(role_requires_2fa) {
            Some(NonfunctionalReason::TwoFactorRequired)
        } else {
            None
        }
    }

    pub fn otp_enabled(&self) -> bool {
        self.otp_required_for_login
    }

    pub fn webauthn_enabled(&self) -> bool {
        self.has_webauthn_credentials
    }

    pub fn two_factor_enabled(&self) -> bool {
        self.otp_required_for_login || self.has_webauthn_credentials
    }

    pub fn missing_2fa(&self, role_requires_2fa: bool) -> bool {
        !self.two_factor_enabled() && role_requires_2fa
    }

    pub fn is_pending(&self) -> bool {
        !self.approved
    }

    pub fn active_for_authentication(&self, account: AccountState) -> bool {
        !account.memorial
    }

    pub fn functional_or_moved(&self, account: AccountState, role_requires_2fa: bool) -> bool {
        self.confirmed
            && self.approved
            && !self.disabled
            && !account.unavailable
            && !account.memorial
            && !self.missing_2fa(role_requires_2fa)
    }

    pub fn functional(&self, account: AccountState, role_requires_2fa: bool) -> bool {
        self.functional_or_moved(account, role_requires_2fa) && !account.moved
    }

    pub fn invited(&self) -> bool {
        self.invite_id.is_some()
    }

    pub fn valid_invitation(&self, invite_usable: bool) -> bool {
        self.invited() && invite_usable
    }

    pub fn valid_bypassing_invitation(&self, invite_usable: bool, bypass_privilege: bool) -> bool {
        self.valid_invitation(invite_usable) && bypass_privilege
    }
}

#[derive(sqlx::FromRow)]
struct FunctionalRow {
    confirmed: bool,
    approved: bool,
    disabled: bool,
    otp_required_for_login: bool,
    has_webauthn_credentials: bool,
    role_requires_2fa: bool,
    suspended: bool,
    memorial: bool,
    moved: bool,
}

pub async fn id_for_account(
    pool: &sqlx::PgPool,
    account_id: i64,
) -> crate::error::AppResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT id FROM users WHERE account_id = $1")
            .bind(account_id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn functional_by_id(pool: &sqlx::PgPool, user_id: i64) -> crate::error::AppResult<bool> {
    let row = sqlx::query_as::<_, FunctionalRow>(
        "SELECT \
           (u.confirmed_at IS NOT NULL) AS confirmed, \
           u.approved AS approved, \
           u.disabled AS disabled, \
           u.otp_required_for_login AS otp_required_for_login, \
           EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id = u.id) \
             AS has_webauthn_credentials, \
           COALESCE(r.require_2fa, false) AS role_requires_2fa, \
           (a.suspended_at IS NOT NULL) AS suspended, \
           a.memorial AS memorial, \
           (a.moved_to_account_id IS NOT NULL) AS moved \
         FROM users u \
         JOIN accounts a ON a.id = u.account_id \
         LEFT JOIN user_roles r ON r.id = u.role_id \
         WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(false);
    };

    let user = User {
        confirmed: row.confirmed,
        approved: row.approved,
        disabled: row.disabled,
        otp_required_for_login: row.otp_required_for_login,
        has_webauthn_credentials: row.has_webauthn_credentials,
        invite_id: None,
        role_id: None,
    };
    let account = AccountState {
        unavailable: row.suspended,
        memorial: row.memorial,
        moved: row.moved,
    };
    Ok(user.functional(account, row.role_requires_2fa))
}

pub fn invite_valid_for_use(
    max_uses: Option<i32>,
    uses: i32,
    expired: bool,
    inviter_functional: bool,
) -> bool {
    max_uses.is_none_or(|max| uses < max) && !expired && inviter_functional
}

pub fn requires_approval(ip: bool, email: bool, username: bool) -> bool {
    ip || email || username
}

pub fn set_approved(
    requires_approval: bool,
    open_registrations: bool,
    valid_bypassing_invitation: bool,
    external: bool,
) -> bool {
    if requires_approval {
        false
    } else {
        open_registrations || valid_bypassing_invitation || external
    }
}

pub fn grant_approval_on_confirmation(open_registrations: bool, requires_approval: bool) -> bool {
    open_registrations && !requires_approval
}

pub fn signed_in_recently(
    current_sign_in_at: Option<chrono::NaiveDateTime>,
    now: chrono::NaiveDateTime,
    active_days: i64,
) -> bool {
    current_sign_in_at.is_some_and(|value| value >= now - chrono::Duration::days(active_days))
}

pub const DEFAULT_ACTIVE_DAYS: i64 = 7;

pub fn active_duration_days() -> i64 {
    let env = crate::config::env::process();
    match crate::config::env::get(env, "USER_ACTIVE_DAYS") {
        Some(value) => crate::vendor::ruby_coerce::to_i(value),
        None => DEFAULT_ACTIVE_DAYS,
    }
}

pub async fn aggregates_reblogs_for_account(
    pool: &sqlx::PgPool,
    account_id: i64,
) -> crate::error::AppResult<Option<bool>> {
    let user_id = id_for_account(pool, account_id).await?;

    let Some(user_id) = user_id else {
        return Ok(None);
    };

    let settings = crate::models::user_settings::UserSettings::load_for_user(pool, user_id)
        .await
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;

    Ok(Some(
        settings
            .get("aggregate_reblogs")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(true),
    ))
}

pub fn skip_mx_check(rails_env: crate::config::RailsEnv) -> bool {
    rails_env.is_local()
}

pub fn normalize_locale(locale: Option<&str>) -> Option<String> {
    locale
        .filter(|value| crate::app::serializers::web_notification_i18n::locale_available(value))
        .map(str::to_owned)
}

pub fn normalize_time_zone(time_zone: Option<&str>) -> Option<String> {
    time_zone
        .filter(|value| {
            super::user_normalization_data::TIME_ZONES
                .binary_search(value)
                .is_ok()
        })
        .map(str::to_owned)
}

pub fn normalize_chosen_languages(languages: Vec<Option<String>>) -> Option<Vec<String>> {
    let values: Vec<String> = languages
        .into_iter()
        .flatten()
        .filter(|value| !is_blank(value))
        .collect();
    (!values.is_empty()).then_some(values)
}

pub fn invite_text_required(
    setting_requires_text: bool,
    open_registrations: bool,
    invite_bypasses_approval: bool,
    external: bool,
    bypass_registration_checks: bool,
) -> bool {
    setting_requires_text
        && !open_registrations
        && !invite_bypasses_approval
        && !external
        && !bypass_registration_checks
}

pub fn role_elevation_invalid(
    current_account_was_supplied: bool,
    proposed_role: Option<&crate::models::user_role::UserRole>,
    current_account_role: Option<&crate::models::user_role::UserRole>,
) -> bool {
    current_account_was_supplied
        && proposed_role.is_some_and(|role| role.overrides(current_account_role))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegistrationApproval {
    pub ip: bool,
    pub email: bool,
    pub username: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum OtpPersistenceError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Encryption(#[from] crate::vendor::active_record_encryption::Error),
}

impl RegistrationApproval {
    pub fn required(self) -> bool {
        self.ip || self.email || self.username
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PersistedUser {
    pub id: i64,
    pub account_id: i64,
    pub role_id: Option<i64>,
    pub email: String,
    pub encrypted_password: String,
    pub confirmed_at: Option<chrono::NaiveDateTime>,
    pub current_sign_in_at: Option<chrono::NaiveDateTime>,
    pub last_sign_in_at: Option<chrono::NaiveDateTime>,
    pub sign_in_count: i32,
    pub approved: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SignUp {
    pub email: Option<String>,
    pub password: Option<String>,
    pub password_confirmation: Option<String>,
    pub agreement: bool,
    pub locale: Option<String>,
    pub time_zone: Option<String>,
    pub invite_code: Option<String>,
    pub date_of_birth: Option<chrono::NaiveDate>,
    pub username: Option<String>,
    pub reason: Option<String>,
    pub sign_up_ip: Option<std::net::IpAddr>,
    pub created_by_application_id: Option<i64>,
    pub registration_form_time: Option<i64>,
    pub website: Option<String>,
    pub confirm_password: Option<String>,
    pub external: bool,
    pub bypass_registration_checks: bool,
}

pub struct SignUpContext<'a> {
    pub registrations_mode: &'a str,
    pub require_invite_text: bool,
    pub email_allowlist: &'a str,
    pub email_denylist: &'a str,
    pub min_age: Option<i64>,
    /// `Setting.postpone_confirmation_emails`.
    pub postpone_confirmation_emails: bool,
    pub rails_env: crate::config::RailsEnv,
    pub pepper: Option<&'a str>,
}

pub struct CreatedSignUp {
    pub user: PersistedUser,
    pub account: crate::models::account::AccountRow,
    /// `None` for a user created disabled, whose `mails_disabled?` skips the token and mail.
    pub confirmation_token: Option<String>,
}

impl CreatedSignUp {
    pub async fn post_commit(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> crate::error::AppResult<()> {
        self.account.enqueue_accounts_index(redis).await?;
        if let Some(token) = &self.confirmation_token {
            crate::app::workers::user_mail_delivery::enqueue(
                redis,
                self.user.id,
                crate::app::workers::user_mail_delivery::Action::ConfirmationInstructions {
                    token: token.clone(),
                },
                &mailer_locale(),
                None,
            )
            .await?;
        }
        self.user.trigger_created_webhook(redis).await
    }
}

pub async fn create_sign_up(
    pool: &sqlx::PgPool,
    redis: &mut redis::aio::ConnectionManager,
    sign_up: &SignUp,
    context: &SignUpContext<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<PersistedUser> {
    let mut transaction = pool.begin().await?;
    let created =
        create_sign_up_in_transaction(pool, &mut transaction, sign_up, context, now).await?;
    transaction.commit().await?;
    created.post_commit(redis).await?;
    Ok(created.user)
}

pub const MODEL_NAME: &str = "user";

pub async fn create_sign_up_in_transaction(
    pool: &sqlx::PgPool,
    connection: &mut sqlx::PgConnection,
    sign_up: &SignUp,
    context: &SignUpContext<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> crate::error::AppResult<CreatedSignUp> {
    use crate::error::AppError;

    let mut errors: Vec<crate::app::lib::validation_error_formatter::Entry> = Vec::new();

    use crate::app::lib::validation_error_formatter::Entry;
    let entry = |attribute: &str, error: &str| Entry::new(MODEL_NAME, attribute, error);

    if crate::validators::registration_was_too_fast(sign_up.registration_form_time, now.timestamp())
    {
        errors.push(Entry::base_message(MODEL_NAME, "auth.too_fast"));
    }
    if !is_nil_or_blank(sign_up.website.as_deref()) {
        errors.push(entry("website", "present"));
    }
    if !is_nil_or_blank(sign_up.confirm_password.as_deref()) {
        errors.push(entry("confirm_password", "present"));
    }

    let invite = match sign_up
        .invite_code
        .as_deref()
        .filter(|code| !is_blank(code))
    {
        Some(code) => crate::models::invite::Invite::find_by_code(pool, code).await?,
        None => None,
    };
    let (invite_valid, invite_bypasses) = match &invite {
        None => (false, false),
        Some(invite) => {
            let expired = invite
                .expires_at
                .is_some_and(|expires_at| expires_at < now.naive_utc());
            let inviter_functional: Option<bool> = sqlx::query_scalar(
                "SELECT users.disabled = FALSE AND users.approved AND users.confirmed_at IS NOT NULL \
                 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
                 FROM users JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
            )
            .bind(invite.user_id)
            .fetch_optional(pool)
            .await?;
            let valid = crate::models::invite::valid_for_use(
                invite.max_uses.map(i64::from),
                i64::from(invite.uses),
                expired,
                inviter_functional,
            );
            (valid, invite.bypasses_approval(pool).await?)
        }
    };

    if !sign_up.agreement {
        errors.push(entry("agreement", "accepted"));
    }

    let reason_blank = is_nil_or_blank(sign_up.reason.as_deref());
    if invite_text_required(
        context.require_invite_text,
        crate::app::helpers::registrations::open_registrations(context.registrations_mode),
        invite_bypasses,
        sign_up.external,
        sign_up.bypass_registration_checks,
    ) && reason_blank
    {
        errors.push(
            Entry::new(
                crate::models::user_invite_request::MODEL_NAME,
                "text",
                "blank",
            )
            .nested(MODEL_NAME, "invite_request"),
        );
    }
    if sign_up.reason.as_deref().is_some_and(|reason| {
        reason.chars().count() > crate::models::user_invite_request::TEXT_SIZE_LIMIT
    }) {
        errors.push(
            Entry::new(
                crate::models::user_invite_request::MODEL_NAME,
                "text",
                "too_long",
            )
            .counting(crate::models::user_invite_request::TEXT_SIZE_LIMIT as i64)
            .nested(MODEL_NAME, "invite_request"),
        );
    }

    if is_nil_or_blank(sign_up.email.as_deref()) {
        errors.push(entry("email", "blank"));
    } else if !crate::vendor::devise::email_matches_devise(
        sign_up.email.as_deref().unwrap_or_default(),
    ) {
        errors.push(entry("email", "invalid"));
    } else {
        let taken: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(email) = lower($1))")
                .bind(sign_up.email.as_deref())
                .fetch_one(pool)
                .await?;
        if taken {
            errors.push(entry("email", "taken"));
        }
    }

    if !sign_up.external {
        match sign_up.password.as_deref() {
            None => errors.push(entry("password", "blank")),
            Some(password) => {
                if password.is_empty() {
                    errors.push(entry("password", "blank"));
                } else if !crate::vendor::devise::password_length_valid(password) {
                    errors.push(
                        entry("password", "too_short")
                            .counting(crate::vendor::devise::PASSWORD_MIN_LENGTH as i64),
                    );
                }
                if sign_up
                    .password_confirmation
                    .as_deref()
                    .is_some_and(|confirmation| confirmation != password)
                {
                    errors.push(
                        entry("password_confirmation", "confirmation")
                            .attribute_of(MODEL_NAME, "password"),
                    );
                }
            }
        }
    }

    let email_domain_blocked = match sign_up.email.as_deref() {
        None => false,
        Some(email) => {
            crate::models::email_domain_block::EmailDomainBlockRow::block(pool, &[email]).await?
        }
    };
    let canonical_email_blocked = match sign_up.email.as_deref() {
        None => false,
        Some(email) => crate::models::canonical_email_block::is_blocked(pool, email).await?,
    };
    for error in crate::validators::user_email::validate(
        invite_valid,
        sign_up.email.as_deref(),
        email_domain_blocked,
        context.email_allowlist,
        context.email_denylist,
        canonical_email_blocked,
    ) {
        let kind = match error {
            crate::validators::user_email::Error::Blocked => "blocked",
            crate::validators::user_email::Error::Taken => "taken",
        };
        errors.push(entry("email", kind));
    }

    if context.min_age.is_some() && !sign_up.bypass_registration_checks {
        match sign_up.date_of_birth {
            None => errors.push(entry("date_of_birth", "blank")),
            Some(date_of_birth) => {
                let seconds = date_of_birth
                    .and_hms_opt(0, 0, 0)
                    .map(|value| value.and_utc().timestamp());
                if crate::validators::is_below_age_limit(
                    seconds,
                    now.timestamp(),
                    context.min_age.unwrap_or(0),
                ) {
                    errors.push(entry("date_of_birth", "below_limit"));
                }
            }
        }
    }

    let account_errors = crate::models::account::AccountRow::validate_create_attributes(
        pool,
        &crate::models::account::AccountAttributes {
            username: sign_up.username.clone(),
            ..crate::models::account::AccountAttributes::default()
        },
        sign_up.bypass_registration_checks,
    )
    .await?;
    errors.extend(
        account_errors
            .into_iter()
            .map(|error| error.entry().nested(MODEL_NAME, "account")),
    );

    if !errors.is_empty() {
        return Err(AppError::RecordInvalid(
            crate::app::lib::validation_error_formatter::ValidationError::record_invalid(
                MODEL_NAME, &errors,
            ),
        ));
    }

    let prepared_account = crate::models::account::AccountRow::prepare_create_attributes(
        pool,
        &crate::models::account::AccountAttributes {
            username: sign_up.username.clone(),
            ..crate::models::account::AccountAttributes::default()
        },
        sign_up.bypass_registration_checks,
    )
    .await?;
    let account =
        crate::models::account::AccountRow::insert_prepared_create(connection, &prepared_account)
            .await?;

    let approval = registration_approval_for(
        pool,
        sign_up.sign_up_ip,
        sign_up.email.as_deref(),
        sign_up.username.as_deref(),
    )
    .await?;
    let requires = requires_approval(approval.ip, approval.email, approval.username);
    let approved = set_approved(
        requires,
        crate::app::helpers::registrations::open_registrations(context.registrations_mode),
        invite_valid && invite_bypasses,
        sign_up.external,
    );
    // `set_approved` runs before Devise's callbacks, so a user created disabled has no
    // confirmation token: `generate_confirmation_token` returns early on `mails_disabled?`.
    let disabled = !approved && context.postpone_confirmation_emails;

    let locale = normalize_locale(sign_up.locale.as_deref());
    let time_zone = normalize_time_zone(sign_up.time_zone.as_deref());

    let encrypted_password = match sign_up.password.as_deref() {
        Some(password) if !sign_up.external => crate::vendor::devise::digest_detached(
            password,
            context.pepper,
            crate::vendor::devise::stretches(context.rails_env),
        )
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?,
        _ => String::new(),
    };

    let confirmation_token = (!disabled).then(|| crate::vendor::devise::friendly_token(20));
    let user = sqlx::query_as::<_, PersistedUser>(
        "INSERT INTO users \
         (account_id, email, encrypted_password, locale, time_zone, invite_id, \
          sign_up_ip, created_by_application_id, approved, age_verified_at, \
          confirmation_token, confirmation_sent_at, disabled, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7::inet, $8, $9, $10, $11, $12, $13, $14, $14) \
         RETURNING id,account_id,role_id,email,encrypted_password,confirmed_at,\
                   current_sign_in_at,last_sign_in_at,sign_in_count,approved,disabled",
    )
    .bind(account.id)
    .bind(sign_up.email.as_deref())
    .bind(&encrypted_password)
    .bind(locale.as_deref())
    .bind(time_zone.as_deref())
    .bind(invite.as_ref().map(|invite| invite.id))
    .bind(sign_up.sign_up_ip.map(|ip| ip.to_string()))
    .bind(sign_up.created_by_application_id)
    .bind(approved)
    .bind(context.min_age.map(|_| now.naive_utc()))
    .bind(confirmation_token.as_deref())
    .bind(confirmation_token.as_ref().map(|_| now.naive_utc()))
    .bind(disabled)
    .bind(now.naive_utc())
    .fetch_one(&mut *connection)
    .await?;

    if let Some(invite_id) = invite.as_ref().map(|invite| invite.id) {
        sqlx::query("UPDATE invites SET uses = uses + 1 WHERE id = $1")
            .bind(invite_id)
            .execute(&mut *connection)
            .await?;
    }

    if !is_nil_or_blank(sign_up.reason.as_deref()) {
        sqlx::query(
            "INSERT INTO user_invite_requests (text,user_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$3)",
        )
        .bind(sign_up.reason.as_deref())
        .bind(user.id)
        .bind(now.naive_utc())
        .execute(&mut *connection)
        .await?;
    }

    Ok(CreatedSignUp {
        user,
        account,
        confirmation_token,
    })
}

async fn registration_approval_for(
    pool: &sqlx::PgPool,
    sign_up_ip: Option<std::net::IpAddr>,
    email: Option<&str>,
    username: Option<&str>,
) -> crate::error::AppResult<RegistrationApproval> {
    let ip = match sign_up_ip {
        None => false,
        Some(ip) => {
            crate::models::ip_block::IpBlock::exists_containing(
                pool,
                crate::models::ip_block::Severity::SignUpRequiresApproval,
                ip,
            )
            .await?
        }
    };

    let email = match email.and_then(|email| email.rsplit_once('@')) {
        None => false,
        Some((_, domain)) => {
            crate::models::email_domain_block::EmailDomainBlockRow::requires_approval(
                pool,
                &[domain],
            )
            .await?
        }
    };

    let username = match username {
        None => false,
        Some(username) => crate::models::username_block::matches(pool, username, true).await?,
    };

    Ok(RegistrationApproval {
        ip,
        email,
        username,
    })
}

impl PersistedUser {
    pub async fn find(pool: &sqlx::PgPool, id: i64) -> crate::error::AppResult<Self> {
        Ok(sqlx::query_as(
            "SELECT id,account_id,role_id,email,encrypted_password,confirmed_at,\
             current_sign_in_at,last_sign_in_at,sign_in_count,approved,disabled \
             FROM users WHERE id=$1",
        )
        .bind(id)
        .fetch_one(pool)
        .await?)
    }

    pub fn is_confirmed(&self) -> bool {
        super::concerns::user::confirmation::confirmed(self.confirmed_at)
    }

    pub async fn change_email(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        new_email: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<()> {
        if is_blank(new_email) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "email", "blank",
                ),
            ]));
        }
        if new_email.chars().count() > 320 || !crate::validators::email_address::is_valid(new_email)
        {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "email", "invalid",
                ),
            ]));
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id <> $1 \
             AND (lower(email) = lower($2) OR lower(unconfirmed_email) = lower($2)))",
        )
        .bind(self.id)
        .bind(new_email)
        .fetch_one(pool)
        .await?;
        if taken {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "email", "taken",
                ),
            ]));
        }

        let Some(state) = confirmation::load(pool, self.id).await? else {
            return Err(crate::error::AppError::NotFound);
        };

        confirmation::postpone_email_change(pool, &state, new_email, now).await?;

        crate::app::workers::user_mail_delivery::enqueue(
            redis,
            self.id,
            crate::app::workers::user_mail_delivery::Action::EmailChanged,
            &mailer_locale(),
            None,
        )
        .await?;
        Ok(())
    }

    pub fn is_unconfirmed(&self) -> bool {
        !self.is_confirmed()
    }

    pub async fn confirmed(pool: &sqlx::PgPool) -> crate::error::AppResult<Vec<i64>> {
        super::concerns::user::confirmation::ids(pool, true).await
    }

    pub async fn unconfirmed(pool: &sqlx::PgPool) -> crate::error::AppResult<Vec<i64>> {
        super::concerns::user::confirmation::ids(pool, false).await
    }

    pub async fn settings(
        &self,
        pool: &sqlx::PgPool,
        i18n_locale: &str,
    ) -> Result<
        super::concerns::user::has_settings::HasSettings,
        super::concerns::user::has_settings::Error,
    > {
        super::concerns::user::has_settings::HasSettings::load(pool, self.id, i18n_locale).await
    }

    pub async fn role(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<crate::models::user_role::UserRoleRow> {
        match self.role_id {
            Some(id) => crate::models::user_role::UserRoleRow::find(pool, id).await,
            None => crate::models::user_role::UserRoleRow::everyone(pool).await,
        }
    }

    pub async fn those_who_can(
        pool: &sqlx::PgPool,
        privileges: &[crate::models::user_role::Privilege],
    ) -> crate::error::AppResult<Vec<i64>> {
        let roles = crate::models::user_role::UserRoleRow::that_can(pool, privileges).await?;
        if roles.is_empty() {
            return Ok(Vec::new());
        }
        let role_ids: Vec<i64> = roles.into_iter().map(|role| role.id).collect();
        Ok(
            sqlx::query_scalar("SELECT id FROM users WHERE role_id=ANY($1)")
                .bind(role_ids)
                .fetch_all(pool)
                .await?,
        )
    }

    pub async fn send_reset_password_instructions(
        &self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        secret_key_base: &str,
    ) -> crate::error::AppResult<Option<String>> {
        if self.encrypted_password.trim().is_empty() {
            return Ok(None);
        }
        let (raw, digest) = loop {
            let pair =
                crate::vendor::devise::generate_token(secret_key_base, "reset_password_token");
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM users WHERE reset_password_token=$1)",
            )
            .bind(&pair.1)
            .fetch_one(pool)
            .await?;
            if !exists {
                break pair;
            }
        };
        sqlx::query(
            "UPDATE users SET reset_password_token=$2,reset_password_sent_at=now(),\
             updated_at=now() WHERE id=$1",
        )
        .bind(self.id)
        .bind(digest)
        .execute(pool)
        .await?;
        crate::app::workers::user_mail_delivery::enqueue(
            redis,
            self.id,
            crate::app::workers::user_mail_delivery::Action::ResetPasswordInstructions {
                token: raw.clone(),
            },
            &mailer_locale(),
            None,
        )
        .await?;
        Ok(Some(raw))
    }

    pub async fn reset_password(
        &mut self,
        pool: &sqlx::PgPool,
        password: &str,
        confirmation: &str,
        pepper: Option<&str>,
        stretches: u32,
    ) -> crate::error::AppResult<bool> {
        if self.encrypted_password.trim().is_empty()
            || password != confirmation
            || !crate::vendor::devise::password_length_valid(password)
        {
            return Ok(false);
        }
        let digest = crate::vendor::devise::digest_detached(password, pepper, stretches)
            .await
            .map_err(|_| crate::error::AppError::Validation("Password is invalid".to_owned()))?;
        sqlx::query(
            "UPDATE users SET encrypted_password=$2,reset_password_token=NULL,\
             updated_at=now() WHERE id=$1",
        )
        .bind(self.id)
        .bind(&digest)
        .execute(pool)
        .await?;
        self.encrypted_password = digest;
        Ok(true)
    }

    pub async fn disable(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> crate::error::AppResult<()> {
        sqlx::query("UPDATE users SET disabled=TRUE,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.disabled = true;
        let _: usize = redis::cmd("PUBLISH")
            .arg(format!("timeline:system:{}", self.account_id))
            .arg(r#"{"event":"kill"}"#)
            .query_async(redis)
            .await?;
        Ok(())
    }

    /// `User#enable!`. A user disabled at creation has no confirmation link yet, so it is sent
    /// now.
    pub async fn enable(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<()> {
        sqlx::query("UPDATE users SET disabled=FALSE,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.disabled = false;
        let state = crate::models::concerns::user::confirmation::load(pool, self.id)
            .await?
            .ok_or(crate::error::AppError::NotFound)?;
        if state.confirmation_sent_at.is_none() && state.confirmed_at.is_none() {
            crate::models::concerns::user::confirmation::send_confirmation_instructions(
                pool,
                redis,
                &state,
                &mailer_locale(),
                now,
            )
            .await?;
        }
        Ok(())
    }

    pub async fn update_sign_in(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        new_sign_in: bool,
        active_days: i64,
    ) -> crate::error::AppResult<()> {
        let now = chrono::Utc::now();
        let previous = self.current_sign_in_at;
        self.last_sign_in_at = Some(previous.unwrap_or(now.naive_utc()));
        self.current_sign_in_at = Some(now.naive_utc());
        if new_sign_in {
            self.sign_in_count += 1;
        }
        sqlx::query(
            "UPDATE users SET last_sign_in_at=$2,current_sign_in_at=$3,\
             sign_in_count=$4,updated_at=now() WHERE id=$1",
        )
        .bind(self.id)
        .bind(self.last_sign_in_at)
        .bind(self.current_sign_in_at)
        .bind(self.sign_in_count)
        .execute(pool)
        .await?;
        self.prepare_returning_user(redis, now, active_days).await
    }

    /// `User#disable_otp_login!`: OTP off, security keys and recovery codes kept.
    pub async fn disable_otp_login(&self, pool: &sqlx::PgPool) -> crate::error::AppResult<()> {
        sqlx::query(
            "UPDATE users SET otp_required_for_login=FALSE,otp_secret=NULL,updated_at=now() \
             WHERE id=$1 AND otp_required_for_login",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn disable_two_factor(&self, pool: &sqlx::PgPool) -> crate::error::AppResult<()> {
        let mut transaction = pool.begin().await?;
        sqlx::query(
            "UPDATE users SET otp_required_for_login=FALSE,otp_secret=NULL,\
             otp_backup_codes=CASE WHEN otp_backup_codes IS NULL THEN NULL \
             ELSE '{}'::varchar[] END,updated_at=now() WHERE id=$1",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM webauthn_credentials WHERE user_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn otp_secret(
        &self,
        pool: &sqlx::PgPool,
        encryption: &crate::vendor::active_record_encryption::Config,
    ) -> Result<Option<String>, OtpPersistenceError> {
        let encrypted: Option<String> =
            sqlx::query_scalar("SELECT otp_secret FROM users WHERE id=$1")
                .bind(self.id)
                .fetch_one(pool)
                .await?;
        encrypted
            .map(|value| {
                crate::vendor::active_record_encryption::decrypt_or_plaintext(
                    &value,
                    &encryption.encryption_key(),
                )
            })
            .transpose()
            .map_err(Into::into)
    }

    pub async fn set_otp_secret(
        &self,
        pool: &sqlx::PgPool,
        encryption: &crate::vendor::active_record_encryption::Config,
        secret: &str,
    ) -> Result<(), OtpPersistenceError> {
        let encrypted =
            crate::vendor::active_record_encryption::encrypt(secret, &encryption.encryption_key())?;
        sqlx::query("UPDATE users SET otp_secret=$2,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind(encrypted)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn verify_and_consume_otp(
        &self,
        pool: &sqlx::PgPool,
        encryption: &crate::vendor::active_record_encryption::Config,
        code: &str,
        epoch_seconds: i64,
    ) -> Result<bool, OtpPersistenceError> {
        let mut transaction = pool.begin().await?;
        let row: (Option<String>, Option<i32>) =
            sqlx::query_as("SELECT otp_secret,consumed_timestep FROM users WHERE id=$1 FOR UPDATE")
                .bind(self.id)
                .fetch_one(&mut *transaction)
                .await?;
        let Some(encrypted) = row.0 else {
            transaction.rollback().await?;
            return Ok(false);
        };
        let secret = crate::vendor::active_record_encryption::decrypt_or_plaintext(
            &encrypted,
            &encryption.encryption_key(),
        )?;
        let after = row
            .1
            .map(|timestep| i64::from(timestep) * crate::vendor::rotp::INTERVAL);
        let matched = crate::vendor::rotp::totp_verify(
            &secret,
            code,
            epoch_seconds,
            crate::vendor::devise::OTP_ALLOWED_DRIFT,
            crate::vendor::devise::OTP_ALLOWED_DRIFT,
            after,
        );
        let Some(matched) = matched else {
            transaction.rollback().await?;
            return Ok(false);
        };
        sqlx::query("UPDATE users SET consumed_timestep=$2,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind((matched / crate::vendor::rotp::INTERVAL) as i32)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn applications_last_used(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<Vec<(Option<i64>, chrono::NaiveDateTime)>> {
        Ok(sqlx::query_as(
            "SELECT application_id,MAX(last_used_at) \
             FROM oauth_access_tokens WHERE resource_owner_id=$1 \
             AND last_used_at IS NOT NULL \
             GROUP BY application_id",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn token_for_app(
        &self,
        pool: &sqlx::PgPool,
        application_id: Option<i64>,
    ) -> crate::error::AppResult<Option<i64>> {
        let Some(application_id) = application_id else {
            return Ok(None);
        };
        let scopes: Option<String> = sqlx::query_scalar(
            "SELECT scopes FROM oauth_applications \
             WHERE id=$1 AND owner_id=$2 AND owner_type='User'",
        )
        .bind(application_id)
        .bind(self.id)
        .fetch_optional(pool)
        .await?;
        let Some(scopes) = scopes else {
            return Ok(None);
        };
        if let Some(id) = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM oauth_access_tokens \
             WHERE application_id=$1 AND resource_owner_id=$2 LIMIT 1",
        )
        .bind(application_id)
        .bind(self.id)
        .fetch_optional(pool)
        .await?
        {
            return Ok(Some(id));
        }
        let (id, _) = crate::app::lib::access_token_extension::create(
            pool,
            &crate::app::lib::access_token_extension::NewAccessToken {
                application_id: Some(application_id),
                resource_owner_id: Some(self.id),
                refresh_token: None,
                scopes: &scopes,
                expires_in: None,
                created_at: crate::app::lib::access_token_extension::CreatedAt::Now,
            },
        )
        .await?;
        Ok(Some(id))
    }

    pub async fn activate_session(
        &self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        user_agent: Option<&str>,
        remote_ip: Option<&str>,
        max_session_activations: i64,
    ) -> crate::error::AppResult<String> {
        super::session_activation::activate(
            pool,
            redis,
            self.id,
            user_agent,
            remote_ip,
            max_session_activations,
        )
        .await
    }

    pub async fn revoke_access(
        &self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        now: chrono::NaiveDateTime,
    ) -> crate::error::AppResult<()> {
        sqlx::query(
            "UPDATE oauth_access_grants SET revoked_at=$2 \
             WHERE resource_owner_id=$1",
        )
        .bind(self.id)
        .bind(now)
        .execute(pool)
        .await?;
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM oauth_access_tokens \
             WHERE resource_owner_id=$1 ORDER BY id",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?;
        for ids in ids.chunks(1_000) {
            sqlx::query("UPDATE oauth_access_tokens SET revoked_at=$2 WHERE id=ANY($1)")
                .bind(ids)
                .bind(now)
                .execute(pool)
                .await?;
            sqlx::query("DELETE FROM web_push_subscriptions WHERE access_token_id=ANY($1)")
                .bind(ids)
                .execute(pool)
                .await?;
            crate::app::lib::access_token_extension::publish_kills(redis, ids).await?;
        }
        Ok(())
    }

    pub async fn change_password(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        new_password: &str,
        pepper: Option<&str>,
        stretches: u32,
        now: chrono::NaiveDateTime,
    ) -> crate::error::AppResult<()> {
        let mut transaction = pool.begin().await?;
        let digest = if crate::vendor::devise::password_length_valid(new_password) {
            crate::vendor::devise::digest_detached(new_password, pepper, stretches)
                .await
                .ok()
        } else {
            None
        };
        if let Some(digest) = digest.as_deref() {
            sqlx::query("UPDATE users SET encrypted_password=$2,updated_at=now() WHERE id=$1")
                .bind(self.id)
                .bind(digest)
                .execute(&mut *transaction)
                .await?;
        }
        let session_token_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT access_token_id FROM session_activations \
             WHERE user_id=$1 AND access_token_id IS NOT NULL",
        )
        .bind(self.id)
        .fetch_all(&mut *transaction)
        .await?;
        let session_push_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT web_push_subscription_id FROM session_activations \
             WHERE user_id=$1 AND web_push_subscription_id IS NOT NULL",
        )
        .bind(self.id)
        .fetch_all(&mut *transaction)
        .await?;
        if !session_push_ids.is_empty() {
            sqlx::query("DELETE FROM web_push_subscriptions WHERE id=ANY($1)")
                .bind(&session_push_ids)
                .execute(&mut *transaction)
                .await?;
        }
        if !session_token_ids.is_empty() {
            sqlx::query("DELETE FROM oauth_access_tokens WHERE id=ANY($1)")
                .bind(&session_token_ids)
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::query("DELETE FROM session_activations WHERE user_id=$1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        crate::app::lib::access_token_extension::publish_kills(redis, &session_token_ids).await?;
        if let Some(digest) = digest {
            self.encrypted_password = digest;
            send_password_change_notification(redis, self.id).await?;
        }
        self.revoke_access(pool, redis, now).await
    }

    pub async fn reset_password_and_notify(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        secret_key_base: &str,
        pepper: Option<&str>,
        stretches: u32,
        now: chrono::NaiveDateTime,
    ) -> crate::error::AppResult<Option<String>> {
        self.change_password(
            pool,
            redis,
            &crate::vendor::secure_random::hex(16),
            pepper,
            stretches,
            now,
        )
        .await?;
        self.send_reset_password_instructions(pool, redis, secret_key_base)
            .await
    }

    pub async fn approve(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<()> {
        if self.approved {
            return Ok(());
        }
        if self.disabled {
            self.enable(pool, redis, now).await?;
        }
        sqlx::query("UPDATE users SET approved=TRUE,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.approved = true;
        if self.confirmed_at.is_none() {
            let row: (Option<chrono::NaiveDateTime>, bool) =
                sqlx::query_as("SELECT confirmed_at,approved FROM users WHERE id=$1")
                    .bind(self.id)
                    .fetch_one(pool)
                    .await?;
            self.confirmed_at = row.0;
            self.approved = row.1;
        }
        if self.confirmed_at.is_some() {
            self.prepare_new_user(redis, now).await?;
        }
        Ok(())
    }

    pub async fn prepare_new_user(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<()> {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::bootstrap_timeline(),
            vec![serde_json::Value::from(self.account_id)],
        )
        .await?;
        activity_increment(redis, "activity:accounts:local", now).await?;
        activity_record(redis, "activity:logins", self.id, now).await?;
        crate::app::workers::user_mail_delivery::enqueue(
            redis,
            self.id,
            crate::app::workers::user_mail_delivery::Action::Welcome,
            &mailer_locale(),
            Some(chrono::Utc::now() + chrono::Duration::hours(1)),
        )
        .await?;
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::trigger_webhook(),
            vec![
                serde_json::Value::String("account.approved".to_owned()),
                serde_json::Value::String("Account".to_owned()),
                serde_json::Value::from(self.account_id),
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn prepare_returning_user(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: chrono::DateTime<chrono::Utc>,
        active_days: i64,
    ) -> crate::error::AppResult<()> {
        if self.confirmed_at.is_none() {
            return Ok(());
        }
        activity_record(redis, "activity:logins", self.id, now).await?;
        let inactive = self
            .last_sign_in_at
            .is_some_and(|last| last < now.naive_utc() - chrono::Duration::days(active_days));
        if !inactive {
            return Ok(());
        }
        let key = format!("account:{}:regeneration", self.account_id);
        let status: Result<Option<String>, redis::RedisError> = redis::cmd("HGET")
            .arg(&key)
            .arg("status")
            .query_async(redis)
            .await;
        let status = match status {
            Ok(status) => status,
            Err(error) => {
                let key_type: String = redis::cmd("TYPE").arg(&key).query_async(redis).await?;
                if key_type != "string" {
                    return Err(error.into());
                }
                let mut pipeline = redis::pipe();
                pipeline
                    .cmd("DEL")
                    .arg(&key)
                    .ignore()
                    .cmd("HSET")
                    .arg(&key)
                    .arg("status")
                    .arg("running")
                    .ignore()
                    .cmd("EXPIRE")
                    .arg(&key)
                    .arg(86_400)
                    .ignore();
                pipeline.query_async::<()>(redis).await?;
                return Ok(());
            }
        };
        if status.as_deref() == Some("running") {
            return Ok(());
        }
        let mut pipeline = redis::pipe();
        pipeline
            .cmd("HSET")
            .arg(&key)
            .arg("status")
            .arg("running")
            .ignore()
            .cmd("EXPIRE")
            .arg(&key)
            .arg(86_400)
            .ignore();
        pipeline.query_async::<()>(redis).await?;
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::regeneration(),
            vec![serde_json::Value::from(self.account_id)],
        )
        .await?;
        Ok(())
    }

    pub async fn trigger_created_webhook(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> crate::error::AppResult<()> {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::trigger_webhook(),
            vec![
                serde_json::Value::String("account.created".to_owned()),
                serde_json::Value::String("Account".to_owned()),
                serde_json::Value::from(self.account_id),
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn registration_approval(
        &self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        skip_mx_check: bool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<RegistrationApproval> {
        let sign_up_ip: Option<String> =
            sqlx::query_scalar("SELECT host(sign_up_ip) FROM users WHERE id=$1")
                .bind(self.id)
                .fetch_one(pool)
                .await?;
        let ip = if let Some(raw) = sign_up_ip.as_deref() {
            match raw.parse::<std::net::IpAddr>() {
                Ok(address) => {
                    crate::models::ip_block::IpBlock::exists_containing(
                        pool,
                        crate::models::ip_block::Severity::SignUpRequiresApproval,
                        address,
                    )
                    .await?
                }
                Err(_) => false,
            }
        } else {
            false
        };

        let domain = self.email.rsplit_once('@').map(|(_, domain)| domain);
        let email = if let Some(domain) = domain.filter(|value| !value.trim().is_empty()) {
            let mut domains = if skip_mx_check {
                Vec::new()
            } else {
                crate::app::lib::domain_resource::resolve_mx(domain).await
            };
            domains.push(domain.to_owned());
            if let Some(attempt_ip) = sign_up_ip.as_deref() {
                crate::models::email_domain_block::EmailDomainBlockRow::requires_approval_with_history(
                    pool,
                    &domains,
                    crate::models::email_domain_block::HistoryTick {
                        redis,
                        attempt_ip,
                        now,
                    },
                )
                .await?
            } else {
                crate::models::email_domain_block::EmailDomainBlockRow::requires_approval(
                    pool, &domains,
                )
                .await?
            }
        } else {
            false
        };
        let username: String = sqlx::query_scalar("SELECT username FROM accounts WHERE id=$1")
            .bind(self.account_id)
            .fetch_one(pool)
            .await?;
        let username = !username.is_empty()
            && crate::models::username_block::matches(pool, &username, true).await?;
        Ok(RegistrationApproval {
            ip,
            email,
            username,
        })
    }

    pub async fn invite_request(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<Option<super::user_invite_request::UserInviteRequest>> {
        super::user_invite_request::UserInviteRequest::find_by_user(pool, self.id).await
    }

    pub async fn webauthn_credentials(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<Vec<super::webauthn_credential::WebauthnCredential>> {
        super::webauthn_credential::WebauthnCredential::for_user(pool, self.id).await
    }

    pub async fn ips(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<Vec<super::user_ip::UserIp>> {
        super::user_ip::UserIp::for_user(pool, self.id).await
    }

    pub async fn web_setting(
        &self,
        pool: &sqlx::PgPool,
    ) -> crate::error::AppResult<Option<super::web::setting::Setting>> {
        super::web::setting::Setting::find_by_user(pool, self.id).await
    }

    pub fn to_log_human_identifier<'a>(&self, account_acct: &'a str) -> &'a str {
        account_acct
    }

    pub fn to_log_route_param(&self) -> i64 {
        self.account_id
    }

    pub fn email_domain(&self) -> Option<&str> {
        self.email
            .rsplit_once('@')
            .map(|(_, domain)| domain)
            .filter(|domain| !domain.is_empty())
    }

    pub async fn web_push_subscription(
        &self,
        pool: &sqlx::PgPool,
        session_id: &str,
    ) -> crate::error::AppResult<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT web_push_subscription_id FROM session_activations \
             WHERE user_id=$1 AND session_id=$2",
        )
        .bind(self.id)
        .bind(session_id)
        .fetch_optional(pool)
        .await?
        .flatten())
    }

    pub async fn mark_email_as_confirmed(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        registrations_mode: &str,
        skip_mx_check: bool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<()> {
        let new_user = self.confirmed_at.is_none();
        let approval = self
            .registration_approval(pool, redis, skip_mx_check, now)
            .await?;
        if crate::app::helpers::registrations::open_registrations(registrations_mode)
            && !approval.required()
        {
            self.approved = true;
        }
        self.confirmed_at = Some(now.naive_utc());
        sqlx::query("UPDATE users SET confirmed_at=$2,approved=$3,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind(self.confirmed_at)
            .bind(self.approved)
            .execute(pool)
            .await?;
        if new_user {
            if !self.approved {
                self.approved = sqlx::query_scalar("SELECT approved FROM users WHERE id=$1")
                    .bind(self.id)
                    .fetch_one(pool)
                    .await?;
            }
            if self.approved {
                self.prepare_new_user(redis, now).await?;
            } else {
                self.notify_staff_about_pending_account(pool, redis).await?;
            }
        }
        Ok(())
    }

    pub async fn confirm(
        &mut self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        registrations_mode: &str,
        skip_mx_check: bool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<Result<(), confirmation::Error>> {
        let Some(state) = confirmation::load(pool, self.id).await? else {
            return Ok(Err(confirmation::Error::NotFound));
        };
        if !state.pending_any_confirmation() {
            return Ok(Err(confirmation::Error::AlreadyConfirmed));
        }
        if state.period_expired(now) {
            return Ok(Err(confirmation::Error::PeriodExpired));
        }

        if state.pending_reconfirmation() {
            confirmation::apply_reconfirmation(pool, &state, now).await?;
            self.email = state
                .unconfirmed_email
                .clone()
                .unwrap_or_else(|| self.email.clone());
            self.confirmed_at = Some(now.naive_utc());
            return Ok(Ok(()));
        }

        self.mark_email_as_confirmed(pool, redis, registrations_mode, skip_mx_check, now)
            .await?;
        Ok(Ok(()))
    }

    pub async fn confirm_by_token(
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
        secret_key_base: &str,
        token: &str,
        registrations_mode: &str,
        skip_mx_check: bool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> crate::error::AppResult<Result<Self, confirmation::Error>> {
        if is_blank(token) {
            return Ok(Err(confirmation::Error::Blank));
        }
        let Some(state) =
            confirmation::find_by_confirmation_token(pool, secret_key_base, token).await?
        else {
            return Ok(Err(confirmation::Error::NotFound));
        };

        let mut user = Self::find(pool, state.id).await?;
        match user
            .confirm(pool, redis, registrations_mode, skip_mx_check, now)
            .await?
        {
            Ok(()) => Ok(Ok(user)),
            Err(error) => Ok(Err(error)),
        }
    }

    pub async fn notify_staff_about_pending_account(
        &self,
        pool: &sqlx::PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> crate::error::AppResult<()> {
        for account_id in pending_account_mail_recipients(pool).await? {
            crate::app::workers::admin_mail_delivery::enqueue(
                redis,
                account_id,
                crate::app::workers::admin_mail_delivery::Action::NewPendingAccount {
                    user_id: self.id,
                },
                &mailer_locale(),
            )
            .await?;
        }
        Ok(())
    }
}

/// The accounts of `User.those_who_can(:manage_users).find_each` that pass
/// `allows_pending_account_emails?`.
pub async fn pending_account_mail_recipients(
    pool: &sqlx::PgPool,
) -> crate::error::AppResult<Vec<i64>> {
    let mut user_ids =
        PersistedUser::those_who_can(pool, &[crate::models::user_role::Privilege::ManageUsers])
            .await?;
    user_ids.sort_unstable();
    let mut recipients = Vec::new();
    for user_id in user_ids {
        let account_id: i64 = sqlx::query_scalar("SELECT account_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
        let settings =
            crate::models::user_settings::UserSettings::load_for_user(pool, user_id).await?;
        let allowed = settings
            .get("notification_emails.pending_account")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        if allowed {
            recipients.push(account_id);
        }
    }
    Ok(recipients)
}

/// Devise's `after_update :send_password_change_notification`: every save of a new password
/// tells the owner.
pub async fn send_password_change_notification(
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
) -> crate::error::AppResult<()> {
    crate::app::workers::user_mail_delivery::enqueue(
        redis,
        user_id,
        crate::app::workers::user_mail_delivery::Action::PasswordChange,
        &mailer_locale(),
        None,
    )
    .await?;
    Ok(())
}

pub fn mailer_locale() -> String {
    let environment = crate::config::env::process();
    crate::config::env::get(environment, "DEFAULT_LOCALE")
        .filter(|value| crate::app::serializers::web_notification_i18n::locale_available(value))
        .unwrap_or("en")
        .to_owned()
}

fn activity_key(prefix: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let midnight = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("midnight")
        .and_utc()
        .timestamp();
    format!("{prefix}:{midnight}")
}

async fn activity_increment(
    redis: &mut redis::aio::ConnectionManager,
    prefix: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), redis::RedisError> {
    let key = activity_key(prefix, now);
    let mut pipeline = redis::pipe();
    pipeline
        .cmd("INCRBY")
        .arg(&key)
        .arg(1)
        .ignore()
        .cmd("EXPIRE")
        .arg(&key)
        .arg(15_778_476)
        .ignore();
    pipeline.query_async(redis).await
}

async fn activity_record(
    redis: &mut redis::aio::ConnectionManager,
    prefix: &str,
    value: i64,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), redis::RedisError> {
    let key = activity_key(prefix, now);
    let mut pipeline = redis::pipe();
    pipeline
        .cmd("PFADD")
        .arg(&key)
        .arg(value)
        .ignore()
        .cmd("EXPIRE")
        .arg(&key)
        .arg(15_778_476)
        .ignore();
    pipeline.query_async(redis).await
}

/// OTP was enabled; `recovery_codes` are the new ones, when there were none before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpEnabled {
    pub recovery_codes: Option<Vec<String>>,
}

impl PersistedUser {
    /// `Settings::TwoFactorAuthentication::ConfirmationsController#create`: the code is checked
    /// against the new secret, then OTP is enabled. Recovery codes are generated only when the
    /// user has none (a security key may have made them already); `None` is a wrong code.
    pub async fn enable_two_factor(
        &self,
        pool: &sqlx::PgPool,
        encryption: &crate::vendor::active_record_encryption::Config,
        secret: &str,
        code: &str,
        epoch_seconds: i64,
        stretches: u32,
    ) -> crate::error::AppResult<Option<OtpEnabled>> {
        let mut transaction = pool.begin().await?;
        let (consumed, existing_codes): (Option<i32>, Option<Vec<String>>) = sqlx::query_as(
            "SELECT consumed_timestep, otp_backup_codes FROM users WHERE id=$1 FOR UPDATE",
        )
        .bind(self.id)
        .fetch_one(&mut *transaction)
        .await?;
        let after = consumed.map(|step| i64::from(step) * crate::vendor::rotp::INTERVAL);
        let Some(matched) = crate::vendor::rotp::totp_verify(
            secret,
            code,
            epoch_seconds,
            crate::vendor::devise::OTP_ALLOWED_DRIFT,
            crate::vendor::devise::OTP_ALLOWED_DRIFT,
            after,
        ) else {
            transaction.rollback().await?;
            return Ok(None);
        };
        let encrypted =
            crate::vendor::active_record_encryption::encrypt(secret, &encryption.encryption_key())
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
        let recovery_codes = if existing_codes.as_ref().is_none_or(Vec::is_empty) {
            Some(
                (0..crate::vendor::devise::OTP_NUMBER_OF_BACKUP_CODES)
                    .map(|_| {
                        crate::vendor::secure_random::hex(
                            crate::vendor::devise::OTP_BACKUP_CODE_LENGTH / 2,
                        )
                    })
                    .collect::<Vec<String>>(),
            )
        } else {
            None
        };
        let hashed = match &recovery_codes {
            Some(codes) => {
                let mut hashed = Vec::with_capacity(codes.len());
                for recovery_code in codes {
                    hashed.push(
                        crate::vendor::devise::digest_detached(recovery_code, None, stretches)
                            .await
                            .map_err(|error| {
                                crate::error::AppError::Internal(format!("{error:?}"))
                            })?,
                    );
                }
                Some(hashed)
            }
            None => existing_codes,
        };
        sqlx::query(
            "UPDATE users SET otp_required_for_login=TRUE,otp_secret=$2,otp_backup_codes=$3,\
             consumed_timestep=$4,updated_at=now() WHERE id=$1",
        )
        .bind(self.id)
        .bind(encrypted)
        .bind(hashed)
        .bind((matched / crate::vendor::rotp::INTERVAL) as i32)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Some(OtpEnabled { recovery_codes }))
    }

    pub async fn generate_otp_backup_codes(
        &self,
        pool: &sqlx::PgPool,
        pepper: Option<&str>,
        stretches: u32,
    ) -> crate::error::AppResult<Vec<String>> {
        let codes: Vec<String> = (0..crate::vendor::devise::OTP_NUMBER_OF_BACKUP_CODES)
            .map(|_| {
                crate::vendor::secure_random::hex(crate::vendor::devise::OTP_BACKUP_CODE_LENGTH / 2)
            })
            .collect();
        let mut hashed = Vec::with_capacity(codes.len());
        for code in &codes {
            hashed.push(
                crate::vendor::devise::digest_detached(code, pepper, stretches)
                    .await
                    .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?,
            );
        }
        sqlx::query("UPDATE users SET otp_backup_codes=$2,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind(&hashed)
            .execute(pool)
            .await?;
        Ok(codes)
    }

    pub async fn invalidate_otp_backup_code(
        &self,
        pool: &sqlx::PgPool,
        pepper: Option<&str>,
        code: &str,
    ) -> crate::error::AppResult<bool> {
        let mut transaction = pool.begin().await?;
        let stored: Option<Vec<String>> =
            sqlx::query_scalar("SELECT otp_backup_codes FROM users WHERE id=$1 FOR UPDATE")
                .bind(self.id)
                .fetch_one(&mut *transaction)
                .await?;
        let codes = stored.unwrap_or_default();

        let mut matched = None;
        for (index, candidate) in codes.iter().enumerate() {
            if crate::vendor::devise::compare_detached(candidate, code, pepper).await {
                matched = Some(index);
                break;
            }
        }
        let Some(index) = matched else {
            transaction.rollback().await?;
            return Ok(false);
        };

        let mut remaining = codes;
        remaining.remove(index);
        sqlx::query("UPDATE users SET otp_backup_codes=$2,updated_at=now() WHERE id=$1")
            .bind(self.id)
            .bind(&remaining)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> User {
        User {
            confirmed: true,
            approved: true,
            ..User::default()
        }
    }

    #[test]
    fn functional_needs_everything_to_hold() {
        let account = AccountState::default();
        assert!(healthy().functional(account, false));

        for break_it in [
            |u: &mut User| u.confirmed = false,
            |u: &mut User| u.approved = false,
            |u: &mut User| u.disabled = true,
        ] {
            let mut subject = healthy();
            break_it(&mut subject);
            assert!(!subject.functional(account, false));
        }

        for state in [
            AccountState {
                unavailable: true,
                ..AccountState::default()
            },
            AccountState {
                memorial: true,
                ..AccountState::default()
            },
            AccountState {
                moved: true,
                ..AccountState::default()
            },
        ] {
            assert!(!healthy().functional(state, false));
        }
    }

    #[test]
    fn moved_only_fails_the_stricter_predicate() {
        let moved = AccountState {
            moved: true,
            ..AccountState::default()
        };

        assert!(healthy().functional_or_moved(moved, false));
        assert!(!healthy().functional(moved, false));
    }

    #[test]
    fn a_role_requiring_2fa_blocks_a_user_without_it() {
        let account = AccountState::default();

        assert!(!healthy().functional(account, true));

        let mut with_otp = healthy();
        with_otp.otp_required_for_login = true;
        assert!(with_otp.functional(account, true));

        let mut with_webauthn = healthy();
        with_webauthn.has_webauthn_credentials = true;
        assert!(with_webauthn.functional(account, true));
    }

    #[test]
    fn active_for_authentication_is_far_looser_than_functional() {
        let mut subject = healthy();
        subject.disabled = true;

        let suspended = AccountState {
            unavailable: true,
            ..AccountState::default()
        };

        assert!(subject.active_for_authentication(suspended));
        assert!(!subject.functional(suspended, false));

        let memorial = AccountState {
            memorial: true,
            ..AccountState::default()
        };
        assert!(!subject.active_for_authentication(memorial));
    }

    #[test]
    fn invitations_need_the_invite_to_exist_and_be_usable() {
        let mut subject = healthy();

        assert!(!subject.invited());
        assert!(!subject.valid_invitation(true));

        subject.invite_id = Some(5);
        assert!(subject.invited());
        assert!(subject.valid_invitation(true));
        assert!(!subject.valid_invitation(false));

        assert!(subject.valid_bypassing_invitation(true, true));
        assert!(!subject.valid_bypassing_invitation(true, false));
        assert!(!subject.valid_bypassing_invitation(false, true));
    }

    #[test]
    fn an_invite_is_exhausted_by_uses_or_expiry_or_a_broken_inviter() {
        assert!(invite_valid_for_use(None, 100, false, true), "unlimited");
        assert!(invite_valid_for_use(Some(5), 4, false, true));
        assert!(!invite_valid_for_use(Some(5), 5, false, true), "exhausted");
        assert!(!invite_valid_for_use(Some(5), 0, true, true), "expired");
        assert!(
            !invite_valid_for_use(Some(5), 0, false, false),
            "the inviter is not functional"
        );
    }

    #[test]
    fn requiring_approval_overrides_every_permissive_condition() {
        assert!(!set_approved(true, true, true, true));
        assert!(set_approved(false, true, false, false));
        assert!(set_approved(false, false, true, false));
        assert!(set_approved(false, false, false, true));
        assert!(!set_approved(false, false, false, false));
    }

    #[test]
    fn late_approval_is_narrower_than_initial_approval() {
        assert!(grant_approval_on_confirmation(true, false));
        assert!(!grant_approval_on_confirmation(false, false));
        assert!(!grant_approval_on_confirmation(true, true));

        assert!(set_approved(false, false, true, false));
        assert!(!grant_approval_on_confirmation(false, false));
    }
}
