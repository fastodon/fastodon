use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::mail_delivery_job;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    ConfirmationInstructions {
        token: String,
    },
    ResetPasswordInstructions {
        token: String,
    },
    PasswordChange,
    EmailChanged,
    TwoFactorEnabled,
    TwoFactorDisabled,
    TwoFactorRecoveryCodesChanged,
    WebauthnEnabled,
    WebauthnDisabled,
    WebauthnCredentialAdded {
        credential_id: i64,
    },
    WebauthnCredentialDeleted {
        credential_id: i64,
    },
    Welcome,
    BackupReady {
        backup_id: i64,
    },
    Warning {
        warning_id: i64,
    },
    AppealApproved {
        appeal_id: i64,
    },
    AppealRejected {
        appeal_id: i64,
    },
    SuspiciousSignIn {
        remote_ip: String,
        user_agent: Option<String>,
        timestamp: DateTime<Utc>,
    },
    Failed2fa {
        remote_ip: String,
        user_agent: Option<String>,
        timestamp: DateTime<Utc>,
    },
    /// The code itself is read from the user at delivery, as the mailer reads
    /// `@resource.sign_in_token`.
    SignInToken {
        remote_ip: String,
        user_agent: Option<String>,
        timestamp: DateTime<Utc>,
    },
    TermsOfServiceChanged {
        terms_of_service_id: i64,
    },
    AnnouncementPublished {
        announcement_id: i64,
    },
}

impl Action {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::ConfirmationInstructions { .. } => "confirmation_instructions",
            Self::ResetPasswordInstructions { .. } => "reset_password_instructions",
            Self::PasswordChange => "password_change",
            Self::EmailChanged => "email_changed",
            Self::TwoFactorEnabled => "two_factor_enabled",
            Self::TwoFactorDisabled => "two_factor_disabled",
            Self::TwoFactorRecoveryCodesChanged => "two_factor_recovery_codes_changed",
            Self::WebauthnEnabled => "webauthn_enabled",
            Self::WebauthnDisabled => "webauthn_disabled",
            Self::WebauthnCredentialAdded { .. } => "webauthn_credential_added",
            Self::WebauthnCredentialDeleted { .. } => "webauthn_credential_deleted",
            Self::Welcome => "welcome",
            Self::BackupReady { .. } => "backup_ready",
            Self::Warning { .. } => "warning",
            Self::AppealApproved { .. } => "appeal_approved",
            Self::AppealRejected { .. } => "appeal_rejected",
            Self::SuspiciousSignIn { .. } => "suspicious_sign_in",
            Self::Failed2fa { .. } => "failed_2fa",
            Self::SignInToken { .. } => "sign_in_token",
            Self::TermsOfServiceChanged { .. } => "terms_of_service_changed",
            Self::AnnouncementPublished { .. } => "announcement_published",
        }
    }

    fn security(&self) -> bool {
        matches!(
            self,
            Self::ConfirmationInstructions { .. }
                | Self::ResetPasswordInstructions { .. }
                | Self::PasswordChange
                | Self::EmailChanged
                | Self::TwoFactorEnabled
                | Self::TwoFactorDisabled
                | Self::TwoFactorRecoveryCodesChanged
                | Self::WebauthnEnabled
                | Self::WebauthnDisabled
                | Self::WebauthnCredentialAdded { .. }
                | Self::WebauthnCredentialDeleted { .. }
                | Self::SuspiciousSignIn { .. }
                | Self::Failed2fa { .. }
                | Self::SignInToken { .. }
        )
    }

    fn active_required(&self) -> bool {
        matches!(
            self,
            Self::ConfirmationInstructions { .. }
                | Self::ResetPasswordInstructions { .. }
                | Self::PasswordChange
                | Self::EmailChanged
                | Self::TwoFactorEnabled
                | Self::TwoFactorDisabled
                | Self::TwoFactorRecoveryCodesChanged
                | Self::WebauthnEnabled
                | Self::WebauthnDisabled
                | Self::WebauthnCredentialAdded { .. }
                | Self::WebauthnCredentialDeleted { .. }
                | Self::Welcome
                | Self::BackupReady { .. }
        )
    }

    fn uses_current_locale(&self) -> bool {
        matches!(
            self,
            Self::ResetPasswordInstructions { .. }
                | Self::PasswordChange
                | Self::EmailChanged
                | Self::TwoFactorEnabled
                | Self::TwoFactorDisabled
                | Self::TwoFactorRecoveryCodesChanged
                | Self::WebauthnEnabled
                | Self::WebauthnDisabled
                | Self::WebauthnCredentialAdded { .. }
                | Self::WebauthnCredentialDeleted { .. }
        )
    }

    pub fn bulk(&self) -> bool {
        matches!(
            self,
            Self::TermsOfServiceChanged { .. } | Self::AnnouncementPublished { .. }
        )
    }
}

#[derive(sqlx::FromRow)]
struct Recipient {
    id: i64,
    account_id: i64,
    email: String,
    unconfirmed_email: Option<String>,
    locale: Option<String>,
    time_zone: Option<String>,
    confirmed: bool,
    approved: bool,
    disabled: bool,
    sign_in_token: Option<String>,
}

pub async fn enqueue(
    redis: &mut redis::aio::ConnectionManager,
    user_id: i64,
    action: Action,
    locale: &str,
    scheduled_at: Option<DateTime<Utc>>,
) -> crate::error::AppResult<String> {
    mail_delivery_job::enqueue(
        redis,
        &mail_delivery_job::Payload::User {
            user_id,
            action,
            locale: locale.to_owned(),
        },
        scheduled_at,
    )
    .await
}

pub async fn prepare(
    context: &mut mail_delivery_job::Context<'_>,
    user_id: i64,
    action: &Action,
    fallback_locale: &str,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let recipient = sqlx::query_as::<_, Recipient>(
        "SELECT id,account_id,email,unconfirmed_email,locale,time_zone,\
         confirmed_at IS NOT NULL AS confirmed,approved,disabled,sign_in_token \
         FROM users WHERE id=$1",
    )
    .bind(user_id)
    .fetch_optional(context.pool)
    .await?;
    let Some(recipient) = recipient else {
        return Ok(None);
    };
    let account = match crate::models::account::find(context.pool, recipient.account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if action.active_required() && account.memorial {
        return Ok(None);
    }
    let fallback_locale = if action.uses_current_locale() {
        fallback_locale
    } else {
        crate::config::i18n::default_locale_from_process()
    };
    let locale = crate::models::user::normalize_locale(recipient.locale.as_deref())
        .or_else(|| crate::models::user::normalize_locale(Some(fallback_locale)))
        .unwrap_or_else(|| "en".to_owned());
    let translations = crate::app::mailers::application_mailer::Translations::load_detached(
        context.rails_root,
        &locale,
    )
    .await?;
    if action.security() {
        return prepare_security(context, &translations, &locale, &recipient, action).await;
    }
    match action {
        Action::AppealApproved { appeal_id } => {
            prepare_appeal(
                context,
                &translations,
                &locale,
                &recipient,
                *appeal_id,
                true,
            )
            .await
        }
        Action::AppealRejected { appeal_id } => {
            prepare_appeal(
                context,
                &translations,
                &locale,
                &recipient,
                *appeal_id,
                false,
            )
            .await
        }
        Action::Warning { warning_id } => {
            prepare_warning(context, &translations, &locale, &recipient, *warning_id).await
        }
        Action::Welcome => {
            prepare_welcome(context, &translations, &locale, &recipient, &account, now).await
        }
        Action::BackupReady { backup_id } => {
            prepare_backup(context, &translations, &locale, &recipient, *backup_id).await
        }
        Action::TermsOfServiceChanged {
            terms_of_service_id,
        } => {
            prepare_terms(
                context,
                &translations,
                &locale,
                &recipient,
                *terms_of_service_id,
                now,
            )
            .await
        }
        Action::AnnouncementPublished { announcement_id } => {
            prepare_announcement(
                context,
                &translations,
                &locale,
                &recipient,
                *announcement_id,
            )
            .await
        }
        _ => Ok(None),
    }
}

async fn prepare_security(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    action: &Action,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let routes = &context.renderer.ctx.routes;
    if matches!(action, Action::SignInToken { .. }) && recipient.disabled {
        return Ok(None);
    }
    let pending_reconfirmation = recipient.confirmed
        && recipient
            .unconfirmed_email
            .as_deref()
            .is_some_and(|value| !is_blank(value));
    let template_action =
        if matches!(action, Action::ConfirmationInstructions { .. }) && pending_reconfirmation {
            "reconfirmation_instructions"
        } else {
            action.name()
        };
    let reply_to = match action {
        Action::SignInToken { .. } => Some(
            context
                .settings
                .read_string(context.pool, context.redis, "site_contact_email")
                .await?,
        ),
        _ => None,
    };
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: action.name(),
            email: &recipient.email,
            unconfirmed_email: recipient.unconfirmed_email.as_deref(),
            pending_reconfirmation,
            local_domain: context.local_domain,
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: reply_to.as_deref(),
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let account_settings_url = routes.edit_user_registration_url();
    let mut links = Vec::new();
    match action {
        Action::ConfirmationInstructions { token } => {
            links.push(routes.user_confirmation_url(token));
            if !pending_reconfirmation {
                links.push(routes.about_more_url_instance_actor());
                links.push(routes.privacy_policy_url());
            }
        }
        Action::ResetPasswordInstructions { token } => {
            links.push(routes.edit_user_password_url(token));
        }
        Action::TwoFactorEnabled
        | Action::TwoFactorDisabled
        | Action::TwoFactorRecoveryCodesChanged
        | Action::WebauthnEnabled
        | Action::WebauthnDisabled
        | Action::WebauthnCredentialAdded { .. }
        | Action::WebauthnCredentialDeleted { .. }
        | Action::SuspiciousSignIn { .. }
        | Action::Failed2fa { .. }
        | Action::SignInToken { .. } => links.push(account_settings_url.clone()),
        Action::PasswordChange | Action::EmailChanged => {}
        _ => return Ok(None),
    }
    let link_refs = links.iter().map(String::as_str).collect::<Vec<_>>();
    let (remote_ip, user_agent, timestamp) = match action {
        Action::SuspiciousSignIn {
            remote_ip,
            user_agent,
            timestamp,
        }
        | Action::Failed2fa {
            remote_ip,
            user_agent,
            timestamp,
        }
        | Action::SignInToken {
            remote_ip,
            user_agent,
            timestamp,
        } => (
            Some(remote_ip.as_str()),
            user_agent.as_deref(),
            Some(mail_delivery_job::localized_time(
                translations,
                timestamp.naive_utc(),
                time_zone(recipient.time_zone.as_deref()),
            )),
        ),
        _ => (None, None, None),
    };
    // `sign_in_token.text.erb` prints `l(@timestamp)`: the default format, in UTC.
    let text_timestamp = match action {
        Action::SignInToken { timestamp, .. } => Some(mail_delivery_job::localized_time_as(
            translations,
            timestamp.naive_utc(),
            None,
            "default",
        )),
        _ => timestamp.clone(),
    };
    let sign_in_token = match action {
        Action::SignInToken { .. } => Some(recipient.sign_in_token.as_deref().unwrap_or_default()),
        _ => None,
    };
    let nickname = match action {
        Action::WebauthnCredentialAdded { credential_id }
        | Action::WebauthnCredentialDeleted { credential_id } => {
            // A key that is gone fails to deserialize, and `discard_on` drops the job.
            let nickname = sqlx::query_scalar::<_, String>(
                "SELECT nickname FROM webauthn_credentials WHERE id=$1",
            )
            .bind(credential_id)
            .fetch_optional(context.pool)
            .await?;
            let Some(nickname) = nickname else {
                return Ok(None);
            };
            Some(nickname)
        }
        _ => None,
    };
    let text = crate::app::mailers::user_mailer::text(
        &crate::app::mailers::user_mailer::TextInput {
            action: template_action,
            local_domain: context.local_domain,
            approved: recipient.approved,
            remote_ip,
            user_agent,
            timestamp: text_timestamp.as_deref(),
            sign_in_token,
            new_email: recipient.unconfirmed_email.as_deref(),
            links: &link_refs,
            preferences_url: &routes.settings_preferences_url(),
        },
        translations,
    );
    let Some(text) = text else {
        return Ok(None);
    };
    let heading = heading_asset(action, pending_reconfirmation);
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(context, &format!("images/mailer-new/heading/{heading}.png"))?;
    let html = crate::app::mailers::user_mailer::html(
        &crate::app::mailers::user_mailer::HtmlInput {
            action: template_action,
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            account_settings_url: &account_settings_url,
            approved: recipient.approved,
            remote_ip,
            user_agent,
            timestamp: timestamp.as_deref(),
            sign_in_token,
            new_email: recipient.unconfirmed_email.as_deref(),
            webauthn_credential_nickname: nickname.as_deref(),
            links: &link_refs,
        },
        translations,
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_appeal(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    appeal_id: i64,
    approved: bool,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let Some(appeal) = crate::models::appeal::Appeal::find(context.pool, appeal_id).await? else {
        return Ok(None);
    };
    if appeal.account_id != recipient.account_id {
        return Ok(None);
    }
    let Some(strike) = crate::models::account_warning::AccountWarning::find(
        context.pool,
        appeal.account_warning_id,
    )
    .await?
    else {
        return Ok(None);
    };
    let zone = time_zone(recipient.time_zone.as_deref());
    let subject_date = localized(translations, appeal.created_at, zone, "default");
    let appeal_date = localized(translations, appeal.created_at, zone, "with_time_zone");
    let strike_date = localized(translations, strike.created_at, zone, "with_time_zone");
    let action_name = if approved {
        "appeal_approved"
    } else {
        "appeal_rejected"
    };
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: action_name,
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: Some(&subject_date),
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let routes = &context.renderer.ctx.routes;
    let root_url = routes.root_url();
    let text = crate::app::mailers::user_mailer::appeal_text(
        approved,
        translations,
        &appeal_date,
        &strike_date,
        &root_url,
        &routes.settings_preferences_url(),
    );
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(
        context,
        if approved {
            "images/mailer-new/heading/appeal-approved.png"
        } else {
            "images/mailer-new/heading/appeal-rejected.png"
        },
    )?;
    let html = crate::app::mailers::user_mailer::notice_html(
        &crate::app::mailers::user_mailer::NoticeHtmlInput {
            action: action_name,
            locale,
            root_url: &root_url,
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            action_url: Some(&root_url),
            content_html: None,
            appeal_date: Some(&appeal_date),
            strike_date: Some(&strike_date),
            effective_date: None,
        },
        translations,
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_backup(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    backup_id: i64,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let backup = match crate::models::backup::Backup::find(context.pool, backup_id).await {
        Ok(backup) => backup,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if backup.user_id != Some(recipient.id) {
        return Ok(None);
    }
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: "backup_ready",
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let routes = &context.renderer.ctx.routes;
    let download_url = routes.download_backup_url(backup.id);
    let text = crate::app::mailers::user_mailer::backup_text(
        translations,
        &download_url,
        &routes.settings_preferences_url(),
    );
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(context, "images/mailer-new/heading/archive.png")?;
    let html = crate::app::mailers::user_mailer::notice_html(
        &crate::app::mailers::user_mailer::NoticeHtmlInput {
            action: "backup_ready",
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            action_url: Some(&download_url),
            content_html: None,
            appeal_date: None,
            strike_date: None,
            effective_date: None,
        },
        translations,
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_terms(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    terms_of_service_id: i64,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let terms = match crate::models::terms_of_service::TermsOfService::find(
        context.pool,
        terms_of_service_id,
    )
    .await
    {
        Ok(terms) => terms,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let effective = terms.usable_effective_date(now.date_naive());
    let effective_date = localized_date(translations, effective);
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: "terms_of_service_changed",
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let routes = &context.renderer.ctx.routes;
    let terms_url = routes.terms_of_service_version_url(effective);
    let text = crate::app::mailers::user_mailer::terms_of_service_text(
        translations,
        context.local_domain,
        &effective_date,
        &terms_url,
        &terms.changelog,
        &routes.settings_preferences_url(),
    );
    let changelog_html = crate::app::lib::inline_renderer::linkify_text(
        context.pool,
        context.redis,
        context.renderer,
        &terms.changelog,
    )
    .await?;
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(context, "images/mailer-new/heading/user.png")?;
    let html = crate::app::mailers::user_mailer::notice_html(
        &crate::app::mailers::user_mailer::NoticeHtmlInput {
            action: "terms_of_service_changed",
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            action_url: Some(&terms_url),
            content_html: Some(&changelog_html),
            appeal_date: None,
            strike_date: None,
            effective_date: Some(&effective_date),
        },
        translations,
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_announcement(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    announcement_id: i64,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let announcement = match crate::models::announcement::Announcement::find(
        context.pool,
        announcement_id,
    )
    .await
    {
        Ok(announcement) => announcement,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: "announcement_published",
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let routes = &context.renderer.ctx.routes;
    let text = crate::app::mailers::user_mailer::announcement_text(
        translations,
        context.local_domain,
        &announcement.text,
        &routes.settings_preferences_url(),
    );
    let content_html = crate::app::lib::inline_renderer::linkify_text(
        context.pool,
        context.redis,
        context.renderer,
        &announcement.text,
    )
    .await?;
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(context, "images/mailer-new/heading/user.png")?;
    let html = crate::app::mailers::user_mailer::notice_html(
        &crate::app::mailers::user_mailer::NoticeHtmlInput {
            action: "announcement_published",
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            action_url: None,
            content_html: Some(&content_html),
            appeal_date: None,
            strike_date: None,
            effective_date: None,
        },
        translations,
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_warning(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    warning_id: i64,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let Some(warning) =
        crate::models::account_warning::AccountWarning::find(context.pool, warning_id).await?
    else {
        return Ok(None);
    };
    if warning.target_account_id != Some(recipient.account_id) {
        return Ok(None);
    }
    let Some(action) = warning.action() else {
        return Ok(None);
    };
    let account = match crate::models::account::find(context.pool, recipient.account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let account_address = format!("@{}@{}", account.username, context.local_domain);
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: "warning",
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: None,
            warning_action: Some(action.name()),
            account_address: Some(&account_address),
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let report = match warning.report_id {
        Some(report_id) => match crate::models::report::Report::find(context.pool, report_id).await
        {
            Ok(report) => Some(report),
            Err(crate::error::AppError::NotFound) => None,
            Err(error) => return Err(error),
        },
        None => None,
    };
    // `@warning.include_rule_violations? && @warning.report && !@warning.report.other?`.
    let report_category = report
        .as_ref()
        .filter(|_| warning.include_rule_violations)
        .and_then(crate::models::report::Report::category)
        .filter(|category| *category != crate::models::report::Category::Other)
        .map(crate::models::report::Category::name);
    let rule_ids = report
        .as_ref()
        .and_then(|report| report.rule_ids.as_deref())
        .unwrap_or_default();
    let rules = if rule_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_scalar::<_, String>(
            "SELECT text FROM rules WHERE id=ANY($1) AND deleted_at IS NULL ORDER BY priority,id",
        )
        .bind(rule_ids)
        .fetch_all(context.pool)
        .await?
    };
    let zone = time_zone(recipient.time_zone.as_deref());
    let mut statuses = Vec::new();
    for status_id in warning.status_ids_present(context.pool).await? {
        let Some(row) =
            crate::models::status::StatusRow::find_by_id(context.pool, status_id).await?
        else {
            continue;
        };
        statuses.push(
            mail_delivery_job::load_mail_status(context, translations, &row, true, zone).await?,
        );
    }
    let text_statuses = statuses
        .iter()
        .map(
            |status| crate::app::mailers::notification_mailer::TextStatus {
                spoiler_text: &status.spoiler_text,
                text: &status.text,
                quoted_text: status.quote.as_ref().map(|quote| quote.text.as_str()),
                url: &status.url,
            },
        )
        .collect::<Vec<_>>();
    let media = statuses
        .iter()
        .map(|status| warning_media(&status.media))
        .collect::<Vec<_>>();
    let quote_media = statuses
        .iter()
        .map(|status| {
            status
                .quote
                .as_ref()
                .map_or_else(Vec::new, |quote| warning_media(&quote.media))
        })
        .collect::<Vec<_>>();
    let html_statuses = statuses
        .iter()
        .enumerate()
        .map(
            |(index, status)| crate::app::mailers::notification_mailer::HtmlStatus {
                account_name: &status.account_name,
                account_acct: &status.account_acct,
                account_avatar_url: &status.account_avatar_url,
                spoiler_text: &status.spoiler_text,
                content_html: &status.content_html,
                media: &media[index],
                created_at: &status.created_at,
                url: &status.url,
                quote: status.quote.as_ref().map(|quote| {
                    crate::app::mailers::notification_mailer::NestedHtmlStatus {
                        account_name: &quote.account_name,
                        account_acct: &quote.account_acct,
                        account_avatar_url: &quote.account_avatar_url,
                        spoiler_text: &quote.spoiler_text,
                        content_html: &quote.content_html,
                        media: &quote_media[index],
                        created_at: &quote.created_at,
                        url: &quote.url,
                    }
                }),
            },
        )
        .collect::<Vec<_>>();
    let routes = &context.renderer.ctx.routes;
    let appeal_url = routes.disputes_strike_url(warning.id);
    let preferences_url = routes.settings_preferences_url();
    let rule_refs = rules.iter().map(String::as_str).collect::<Vec<_>>();
    let text = crate::app::mailers::user_mailer::warning_text(
        &crate::app::mailers::user_mailer::WarningTextInput {
            action: action.name(),
            local_domain: context.local_domain,
            moderator_text: &warning.text,
            report_category,
            rules: &rule_refs,
            statuses: &text_statuses,
            appeal_url: &appeal_url,
            preferences_url: &preferences_url,
        },
        translations,
    );
    let moderator_html = crate::app::lib::inline_renderer::linkify_text(
        context.pool,
        context.redis,
        context.renderer,
        &warning.text,
    )
    .await?;
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let heading_image = asset_url(context, "images/mailer-new/heading/warning.png")?;
    let html = crate::app::mailers::user_mailer::warning_html(
        &crate::app::mailers::user_mailer::WarningHtmlInput {
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image,
            preferences_url: &routes.settings_notifications_url(),
            action: action.name(),
            moderator_html: &moderator_html,
            report_category,
            rules: &rule_refs,
            statuses: &html_statuses,
            appeal_url: &appeal_url,
        },
        translations,
    );
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

async fn prepare_welcome(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    locale: &str,
    recipient: &Recipient,
    account: &crate::models::account::AccountRow,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let plan = crate::app::mailers::user_mailer::metadata(
        &crate::app::mailers::user_mailer::Input {
            action: "welcome",
            email: &recipient.email,
            unconfirmed_email: None,
            pending_reconfirmation: false,
            local_domain: context.local_domain,
            date: None,
            warning_action: None,
            account_address: None,
            reply_to: None,
        },
        translations,
    );
    let Some(plan) = plan else {
        return Ok(None);
    };
    let recommendation_setting = context
        .settings
        .read(context.pool, context.redis, "follow_recommendations")
        .await?;
    let local_domains = [context.local_domain];
    let inputs = crate::models::account_suggestions::SourceInputs {
        setting: recommendation_setting.as_str(),
        local_domains: &local_domains,
        locale,
    };
    let mut entries = crate::models::account_suggestions::collect(
        context.pool,
        context.redis,
        recipient.account_id,
        &inputs,
    )
    .await?;
    crate::models::account_suggestions::shuffle(&mut entries);
    entries.truncate(5);
    let entry_ids: Vec<i64> = entries.iter().map(|(account_id, _)| *account_id).collect();
    let suggestion_accounts = crate::models::account::find_by_ids(context.pool, &entry_ids).await?;
    let suggestion_names = suggestion_accounts
        .iter()
        .map(|account| {
            if is_blank(&account.display_name) {
                account.username.clone()
            } else {
                account.display_name.clone()
            }
        })
        .collect::<Vec<_>>();
    let suggestion_accts = suggestion_accounts
        .iter()
        .map(|account| account.decision(false).acct())
        .collect::<Vec<_>>();
    let suggestion_urls = suggestion_accts
        .iter()
        .map(|acct| format!("{}/web/@{acct}", context.renderer.ctx.routes.base()))
        .collect::<Vec<_>>();
    let suggestion_avatars = suggestion_accounts
        .iter()
        .map(|account| {
            asset_url(
                context,
                &account.avatar_original_url(&context.renderer.paperclip),
            )
        })
        .collect::<crate::error::AppResult<Vec<_>>>()?;
    let text_suggestions = suggestion_accounts
        .iter()
        .enumerate()
        .map(
            |(index, _)| crate::app::mailers::user_mailer::WelcomeSuggestion {
                name: &suggestion_names[index],
                acct: &suggestion_accts[index],
                url: &suggestion_urls[index],
            },
        )
        .collect::<Vec<_>>();
    let html_suggestions = suggestion_accounts
        .iter()
        .enumerate()
        .map(
            |(index, _)| crate::app::mailers::user_mailer::WelcomeHtmlSuggestion {
                name: &suggestion_names[index],
                acct: &suggestion_accts[index],
                avatar_url: &suggestion_avatars[index],
                url: &suggestion_urls[index],
            },
        )
        .collect::<Vec<_>>();
    let tags = crate::models::trends::tags::query()
        .allowed()
        .limit(5)
        .tags(context.pool)
        .await?;
    let mut tag_usage = Vec::with_capacity(tags.len());
    let mut tag_urls = Vec::with_capacity(tags.len());
    let mut tag_avatar_urls = Vec::with_capacity(tags.len());
    for tag in &tags {
        let dates = (0_u64..=2)
            .filter_map(|offset| now.date_naive().checked_sub_days(chrono::Days::new(offset)));
        let people = tag
            .history()
            .aggregate(dates)
            .accounts(context.redis)
            .await?;
        tag_usage.push(crate::vendor::i18n::interpolate(
            &translations.plural_text(&["user_mailer", "welcome", "hashtags_recent_count"], people),
            &[
                ("people", &people.to_string()),
                ("count", &people.to_string()),
            ],
        ));
        tag_urls.push(context.renderer.ctx.routes.tag_url(tag.to_param()));
        let account_ids = sqlx::query_scalar::<_, i64>(
            "SELECT statuses.account_id FROM statuses_tags \
             JOIN statuses ON statuses.id=statuses_tags.status_id \
             JOIN accounts ON accounts.id=statuses.account_id \
             WHERE statuses_tags.tag_id=$1 AND statuses.deleted_at IS NULL \
             AND statuses.visibility=0 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
             AND accounts.silenced_at IS NULL GROUP BY statuses.account_id \
             ORDER BY MAX(statuses.id) DESC LIMIT 3",
        )
        .bind(tag.id)
        .fetch_all(context.pool)
        .await?;
        let mut avatars = Vec::new();
        for recent in crate::models::account::find_by_ids(context.pool, &account_ids).await? {
            avatars.push(asset_url(
                context,
                &recent.avatar_original_url(&context.renderer.paperclip),
            )?);
        }
        tag_avatar_urls.push(avatars);
    }
    let tag_avatar_refs = tag_avatar_urls
        .iter()
        .map(|urls| urls.iter().map(String::as_str).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let text_tags = tags
        .iter()
        .enumerate()
        .map(
            |(index, tag)| crate::app::mailers::user_mailer::WelcomeTag {
                display_name: tag.display_name(),
                recent_usage: &tag_usage[index],
                url: &tag_urls[index],
            },
        )
        .collect::<Vec<_>>();
    let html_tags = tags
        .iter()
        .enumerate()
        .map(
            |(index, tag)| crate::app::mailers::user_mailer::WelcomeHtmlTag {
                display_name: tag.display_name(),
                recent_usage: &tag_usage[index],
                recent_user_avatar_urls: &tag_avatar_refs[index],
            },
        )
        .collect::<Vec<_>>();
    let routes = &context.renderer.ctx.routes;
    let text = crate::app::mailers::user_mailer::welcome_text(
        translations,
        &account.username,
        &text_suggestions,
        &text_tags,
        routes,
        &routes.settings_preferences_url(),
    );
    let instance_description = context
        .settings
        .read(context.pool, context.redis, "site_short_description")
        .await?
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let instance_thumbnail_url =
        match crate::app::presenters::instance_presenter::thumbnail(context.pool, context.redis)
            .await?
        {
            Some(upload) => asset_url(
                context,
                &upload.file_url(&context.renderer.paperclip, Some("@1x")),
            )?,
            None => asset_url(context, "images/preview.png")?,
        };
    let has_account_fields = !is_blank(&account.display_name)
        || !is_blank(&account.note)
        || account.avatar_file_name.is_some();
    let has_active_relationships: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM follows WHERE account_id=$1)")
            .bind(recipient.account_id)
            .fetch_one(context.pool)
            .await?;
    let has_statuses: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM statuses WHERE account_id=$1 AND deleted_at IS NULL)",
    )
    .bind(recipient.account_id)
    .fetch_one(context.pool)
    .await?;
    let base = routes.base();
    let web = format!("{base}/web");
    let logo_footer = asset_url(context, "images/mailer-new/common/logo-footer.png")?;
    let assets = welcome_assets(context)?;
    let html = crate::app::mailers::user_mailer::welcome_html(
        &crate::app::mailers::user_mailer::WelcomeHtmlInput {
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            footer_logo_url: &logo_footer,
            site_hostname: context.local_domain,
            preferences_url: &routes.settings_notifications_url(),
            username: &account.username,
            instance_description: &instance_description,
            instance_thumbnail_url: &instance_thumbnail_url,
            sign_in_url: &format!("{base}/auth/sign_in"),
            has_account_fields,
            has_active_relationships,
            has_statuses,
            profile_url: &format!("{web}/start/profile"),
            follows_url: &format!("{web}/start/follows"),
            post_url: &web,
            suggestions_url: &format!("{web}/explore/suggestions"),
            tags_url: &format!("{web}/explore/tags"),
            app_store_url_ios: crate::app::helpers::application_helper::APP_STORE_URL_IOS,
            app_store_url_android: crate::app::helpers::application_helper::APP_STORE_URL_ANDROID,
            assets: crate::app::mailers::user_mailer::WelcomeHtmlAssets {
                checkbox_on: &assets[0],
                checkbox_off: &assets[1],
                edit_profile_step_on: &assets[2],
                edit_profile_step_off: &assets[3],
                follow_step_on: &assets[4],
                follow_step_off: &assets[5],
                post_step_on: &assets[6],
                post_step_off: &assets[7],
                apps_step_off: &assets[8],
                app_store: &assets[9],
                google_play: &assets[10],
                feature_control: &assets[11],
                feature_audience: &assets[12],
                feature_moderation: &assets[13],
                feature_creativity: &assets[14],
            },
            suggestions: &html_suggestions,
            tags: &html_tags,
        },
        translations,
    );
    Ok(Some(
        crate::app::mailers::delivery::build_message(
            context.delivery,
            &plan.metadata,
            text,
            Some(html),
        )
        .await?,
    ))
}

fn welcome_assets(
    context: &mail_delivery_job::Context<'_>,
) -> crate::error::AppResult<Vec<String>> {
    [
        "images/mailer-new/welcome/checkbox-on.png",
        "images/mailer-new/welcome/checkbox-off.png",
        "images/mailer-new/welcome-icons/edit_profile_step-on.png",
        "images/mailer-new/welcome-icons/edit_profile_step-off.png",
        "images/mailer-new/welcome-icons/follow_step-on.png",
        "images/mailer-new/welcome-icons/follow_step-off.png",
        "images/mailer-new/welcome-icons/post_step-on.png",
        "images/mailer-new/welcome-icons/post_step-off.png",
        "images/mailer-new/welcome-icons/apps_step-off.png",
        "images/mailer-new/store-icons/btn-app-store.png",
        "images/mailer-new/store-icons/btn-google-play.png",
        "images/mailer-new/welcome/feature_control.png",
        "images/mailer-new/welcome/feature_audience.png",
        "images/mailer-new/welcome/feature_moderation.png",
        "images/mailer-new/welcome/feature_creativity.png",
    ]
    .into_iter()
    .map(|path| asset_url(context, path))
    .collect()
}

fn warning_media(
    media: &[mail_delivery_job::MailMedia],
) -> Vec<crate::app::mailers::notification_mailer::HtmlMedia<'_>> {
    media
        .iter()
        .map(|media| {
            if media.image {
                crate::app::mailers::notification_mailer::HtmlMedia::Image {
                    url: &media.url,
                    description: &media.description,
                }
            } else {
                crate::app::mailers::notification_mailer::HtmlMedia::Link { url: &media.url }
            }
        })
        .collect()
}

fn heading_asset(action: &Action, pending_reconfirmation: bool) -> &'static str {
    match action {
        Action::ConfirmationInstructions { .. } => "email",
        Action::ResetPasswordInstructions { .. } | Action::PasswordChange => "password",
        Action::EmailChanged => "email",
        Action::TwoFactorEnabled => "2fa-enabled",
        Action::TwoFactorDisabled => "2fa-disabled",
        Action::TwoFactorRecoveryCodesChanged => "2fa-recovery",
        Action::WebauthnEnabled => "key-enabled",
        Action::WebauthnDisabled => "key-disabled",
        Action::WebauthnCredentialAdded { .. } => "key-added",
        Action::WebauthnCredentialDeleted { .. } => "key-deleted",
        Action::SuspiciousSignIn { .. } | Action::Failed2fa { .. } | Action::SignInToken { .. } => {
            "login"
        }
        _ if pending_reconfirmation => "email",
        _ => "user",
    }
}

fn asset_url(
    context: &mail_delivery_job::Context<'_>,
    source: &str,
) -> crate::error::AppResult<String> {
    mail_delivery_job::frontend_asset_url(context.vite, context.renderer, source)
}

fn time_zone(value: Option<&str>) -> Option<chrono_tz::Tz> {
    value.and_then(|value| {
        crate::app::helpers::settings_helper::time_zone_identifier(value)
            .unwrap_or(value)
            .parse()
            .ok()
    })
}

fn localized(
    translations: &crate::app::mailers::application_mailer::Translations,
    value: chrono::NaiveDateTime,
    time_zone: Option<chrono_tz::Tz>,
    format_name: &str,
) -> String {
    use chrono::Datelike;

    let format = translations.text(&["time", "formats", format_name]);
    let abbreviated = translations.list(&["date", "abbr_month_names"]);
    let full = translations.list(&["date", "month_names"]);
    let abbreviated_name = abbreviated
        .get(value.month() as usize)
        .map(String::as_str)
        .unwrap_or("%b");
    let full_name = full
        .get(value.month() as usize)
        .map(String::as_str)
        .unwrap_or("%B");
    let format = format
        .replace("%b", "__ABBR_MONTH__")
        .replace("%B", "__FULL_MONTH__");
    let formatted = match time_zone {
        Some(zone) => value
            .and_utc()
            .with_timezone(&zone)
            .format(&format)
            .to_string(),
        None => value.and_utc().format(&format).to_string(),
    };
    formatted
        .replace("__ABBR_MONTH__", abbreviated_name)
        .replace("__FULL_MONTH__", full_name)
}

fn localized_date(
    translations: &crate::app::mailers::application_mailer::Translations,
    value: chrono::NaiveDate,
) -> String {
    use chrono::Datelike;

    let format = translations.text(&["date", "formats", "default"]);
    let abbreviated = translations.list(&["date", "abbr_month_names"]);
    let full = translations.list(&["date", "month_names"]);
    let abbreviated_name = abbreviated
        .get(value.month() as usize)
        .map(String::as_str)
        .unwrap_or("%b");
    let full_name = full
        .get(value.month() as usize)
        .map(String::as_str)
        .unwrap_or("%B");
    value
        .format(
            &format
                .replace("%b", abbreviated_name)
                .replace("%B", full_name),
        )
        .to_string()
}
