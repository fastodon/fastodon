use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const NATIVE_QUEUE: &str = "mailers";
/// The jobs of earlier Fastodon builds, still run.
pub const NATIVE_KIND: &str = "mail";
pub const ACTIVE_JOB_KIND: &str = "Sidekiq::ActiveJob::Wrapper";
const MAIL_DELIVERY_JOB: &str = "ActionMailer::MailDeliveryJob";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationAction {
    Mention,
    Quote,
    Follow,
    Favourite,
    Reblog,
    FollowRequest,
}

impl NotificationAction {
    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "mention" => Some(Self::Mention),
            "quote" => Some(Self::Quote),
            "follow" => Some(Self::Follow),
            "favourite" => Some(Self::Favourite),
            "reblog" => Some(Self::Reblog),
            "follow_request" => Some(Self::FollowRequest),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Mention => "mention",
            Self::Quote => "quote",
            Self::Follow => "follow",
            Self::Favourite => "favourite",
            Self::Reblog => "reblog",
            Self::FollowRequest => "follow_request",
        }
    }

    fn status(self) -> bool {
        matches!(
            self,
            Self::Mention | Self::Quote | Self::Favourite | Self::Reblog
        )
    }

    fn heading_image(self) -> &'static str {
        match self {
            Self::Mention => "mention.png",
            Self::Quote => "quote.png",
            Self::Follow => "user.png",
            Self::Favourite => "favorite.png",
            Self::Reblog => "boost.png",
            Self::FollowRequest => "follow.png",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mailer", rename_all = "snake_case")]
pub enum Payload {
    EmailSubscriptionConfirmation {
        subscription_id: i64,
        locale: String,
    },
    EmailSubscriptionNotification {
        subscription_id: i64,
        status_ids: Vec<i64>,
        locale: String,
    },
    Notification {
        recipient_account_id: i64,
        notification_id: i64,
        action: NotificationAction,
        locale: String,
    },
    Admin {
        recipient_account_id: i64,
        action: super::admin_mail_delivery::Action,
        locale: String,
    },
    User {
        user_id: i64,
        action: super::user_mail_delivery::Action,
        locale: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum ActiveJobMail {
    Ready(Payload),
    EmailSubscriptionConfirmation {
        subscription_id: i64,
    },
    EmailSubscriptionNotification {
        subscription_id: i64,
        status_ids: Vec<i64>,
    },
}

pub(super) fn is_active_job_mail(kind: &str, payload: &Value) -> bool {
    sidekiq_job_class(kind, payload) == MAIL_DELIVERY_JOB
}

pub(crate) fn sidekiq_job_class<'a>(kind: &'a str, payload: &'a Value) -> &'a str {
    active_job_data(kind, payload)
        .and_then(|value| value.get("job_class"))
        .and_then(Value::as_str)
        .unwrap_or(kind)
}

pub async fn decode_active_job_mail(
    pool: &PgPool,
    kind: &str,
    payload: &Value,
) -> AppResult<Payload> {
    match parse_active_job_mail(kind, payload)? {
        ActiveJobMail::Ready(payload) => Ok(payload),
        ActiveJobMail::EmailSubscriptionConfirmation { subscription_id } => {
            let locale = email_subscription_locale(pool, subscription_id).await?;
            Ok(Payload::EmailSubscriptionConfirmation {
                subscription_id,
                locale,
            })
        }
        ActiveJobMail::EmailSubscriptionNotification {
            subscription_id,
            status_ids,
        } => {
            let locale = email_subscription_locale(pool, subscription_id).await?;
            Ok(Payload::EmailSubscriptionNotification {
                subscription_id,
                status_ids,
                locale,
            })
        }
    }
}

fn active_job_data<'a>(kind: &str, payload: &'a Value) -> Option<&'a Value> {
    if !matches!(
        kind,
        "Sidekiq::ActiveJob::Wrapper" | "ActiveJob::QueueAdapters::SidekiqAdapter::JobWrapper"
    ) {
        return None;
    }
    payload.as_array()?.first()
}

fn parse_active_job_mail(kind: &str, payload: &Value) -> AppResult<ActiveJobMail> {
    let data = active_job_data(kind, payload)
        .filter(|value| value.get("job_class").and_then(Value::as_str) == Some(MAIL_DELIVERY_JOB))
        .ok_or_else(|| invalid_active_job("unsupported wrapper"))?;
    let arguments = data
        .get("arguments")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_active_job("missing arguments"))?;
    let mailer = string_argument(arguments, 0, "mailer")?;
    let method = string_argument(arguments, 1, "mailer method")?;
    let delivery = string_argument(arguments, 2, "delivery method")?;
    if !matches!(delivery, "deliver_now" | "deliver_now!") {
        return Err(invalid_active_job("unsupported delivery method"));
    }
    let options = arguments
        .get(3)
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_active_job("missing delivery options"))?;
    let args = options
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_active_job("missing mailer arguments"))?;
    let params = options.get("params").and_then(Value::as_object);
    let locale = data
        .get("locale")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("en")
        .to_owned();
    match mailer {
        "AdminMailer" => parse_admin_mail(method, args, params, locale),
        "UserMailer" => parse_user_mail(method, args, locale),
        "NotificationMailer" => parse_notification_mail(method, params, locale),
        "EmailSubscriptionMailer" => parse_email_subscription_mail(method, args, params),
        _ => Err(invalid_active_job("unknown mailer")),
    }
}

fn parse_admin_mail(
    method: &str,
    args: &[Value],
    params: Option<&Map<String, Value>>,
    locale: String,
) -> AppResult<ActiveJobMail> {
    let recipient_account_id = global_id_parameter(params, "recipient", "Account")?;
    let action = match method {
        "new_report" => super::admin_mail_delivery::Action::NewReport {
            report_id: global_id_argument(args, 0, "Report")?,
        },
        "new_appeal" => super::admin_mail_delivery::Action::NewAppeal {
            appeal_id: global_id_argument(args, 0, "Appeal")?,
        },
        "new_pending_account" => super::admin_mail_delivery::Action::NewPendingAccount {
            user_id: global_id_argument(args, 0, "User")?,
        },
        "new_pending_accounts" => super::admin_mail_delivery::Action::NewPendingAccounts {
            account_ids: global_id_list(args.first(), "Account")?,
        },
        "new_trends" => super::admin_mail_delivery::Action::NewTrends {
            link_ids: global_id_list(args.first(), "PreviewCard")?,
            tag_ids: global_id_list(args.get(1), "Tag")?,
            status_ids: global_id_list(args.get(2), "Status")?,
        },
        "new_software_updates" => super::admin_mail_delivery::Action::NewSoftwareUpdates,
        "new_critical_software_updates" => {
            super::admin_mail_delivery::Action::NewCriticalSoftwareUpdates
        }
        "end_of_support_three_months_warning" => {
            super::admin_mail_delivery::Action::EndOfSupportThreeMonthsWarning
        }
        "end_of_support_two_weeks_warning" => {
            super::admin_mail_delivery::Action::EndOfSupportTwoWeeksWarning
        }
        "end_of_support_out_of_support_warning" => {
            super::admin_mail_delivery::Action::EndOfSupportOutOfSupportWarning
        }
        "auto_close_registrations" => super::admin_mail_delivery::Action::AutoCloseRegistrations,
        "new_moderation_suggestions" => {
            super::admin_mail_delivery::Action::NewModerationSuggestions
        }
        _ => return Err(invalid_active_job("unknown AdminMailer method")),
    };
    Ok(ActiveJobMail::Ready(Payload::Admin {
        recipient_account_id,
        action,
        locale,
    }))
}

fn parse_user_mail(method: &str, args: &[Value], locale: String) -> AppResult<ActiveJobMail> {
    let user_id = global_id_argument(args, 0, "User")?;
    let action = match method {
        "confirmation_instructions" => {
            super::user_mail_delivery::Action::ConfirmationInstructions {
                token: string_argument(args, 1, "confirmation token")?.to_owned(),
            }
        }
        "reset_password_instructions" => {
            super::user_mail_delivery::Action::ResetPasswordInstructions {
                token: string_argument(args, 1, "reset token")?.to_owned(),
            }
        }
        "password_change" => super::user_mail_delivery::Action::PasswordChange,
        "email_changed" => super::user_mail_delivery::Action::EmailChanged,
        "two_factor_enabled" => super::user_mail_delivery::Action::TwoFactorEnabled,
        "two_factor_disabled" => super::user_mail_delivery::Action::TwoFactorDisabled,
        "two_factor_recovery_codes_changed" => {
            super::user_mail_delivery::Action::TwoFactorRecoveryCodesChanged
        }
        "webauthn_enabled" => super::user_mail_delivery::Action::WebauthnEnabled,
        "webauthn_disabled" => super::user_mail_delivery::Action::WebauthnDisabled,
        "webauthn_credential_added" => super::user_mail_delivery::Action::WebauthnCredentialAdded {
            credential_id: global_id_argument(args, 1, "WebauthnCredential")?,
        },
        "webauthn_credential_deleted" => {
            super::user_mail_delivery::Action::WebauthnCredentialDeleted {
                credential_id: global_id_argument(args, 1, "WebauthnCredential")?,
            }
        }
        "welcome" => super::user_mail_delivery::Action::Welcome,
        "backup_ready" => super::user_mail_delivery::Action::BackupReady {
            backup_id: global_id_argument(args, 1, "Backup")?,
        },
        "warning" => super::user_mail_delivery::Action::Warning {
            warning_id: global_id_argument(args, 1, "AccountWarning")?,
        },
        "appeal_approved" => super::user_mail_delivery::Action::AppealApproved {
            appeal_id: global_id_argument(args, 1, "Appeal")?,
        },
        "appeal_rejected" => super::user_mail_delivery::Action::AppealRejected {
            appeal_id: global_id_argument(args, 1, "Appeal")?,
        },
        "suspicious_sign_in" => super::user_mail_delivery::Action::SuspiciousSignIn {
            remote_ip: string_argument(args, 1, "remote IP")?.to_owned(),
            user_agent: optional_string_argument(args, 2, "user agent")?,
            timestamp: time_argument(args, 3)?,
        },
        "failed_2fa" => super::user_mail_delivery::Action::Failed2fa {
            remote_ip: string_argument(args, 1, "remote IP")?.to_owned(),
            user_agent: optional_string_argument(args, 2, "user agent")?,
            timestamp: time_argument(args, 3)?,
        },
        "sign_in_token" => super::user_mail_delivery::Action::SignInToken {
            remote_ip: string_argument(args, 1, "remote IP")?.to_owned(),
            user_agent: optional_string_argument(args, 2, "user agent")?,
            timestamp: chrono::NaiveDateTime::parse_from_str(
                string_argument(args, 3, "timestamp")?,
                SIGN_IN_TOKEN_TIME,
            )
            .map_err(|_| invalid_active_job("invalid timestamp"))?
            .and_utc(),
        },
        "terms_of_service_changed" => super::user_mail_delivery::Action::TermsOfServiceChanged {
            terms_of_service_id: global_id_argument(args, 1, "TermsOfService")?,
        },
        "announcement_published" => super::user_mail_delivery::Action::AnnouncementPublished {
            announcement_id: global_id_argument(args, 1, "Announcement")?,
        },
        _ => return Err(invalid_active_job("unknown UserMailer method")),
    };
    Ok(ActiveJobMail::Ready(Payload::User {
        user_id,
        action,
        locale,
    }))
}

fn parse_notification_mail(
    method: &str,
    params: Option<&Map<String, Value>>,
    locale: String,
) -> AppResult<ActiveJobMail> {
    let action = NotificationAction::from_name(method)
        .ok_or_else(|| invalid_active_job("unknown NotificationMailer method"))?;
    Ok(ActiveJobMail::Ready(Payload::Notification {
        recipient_account_id: global_id_parameter(params, "recipient", "Account")?,
        notification_id: global_id_parameter(params, "notification", "Notification")?,
        action,
        locale,
    }))
}

fn parse_email_subscription_mail(
    method: &str,
    args: &[Value],
    params: Option<&Map<String, Value>>,
) -> AppResult<ActiveJobMail> {
    let subscription_id = global_id_parameter(params, "subscription", "EmailSubscription")?;
    match method {
        "confirmation" => Ok(ActiveJobMail::EmailSubscriptionConfirmation { subscription_id }),
        "notification" => Ok(ActiveJobMail::EmailSubscriptionNotification {
            subscription_id,
            status_ids: global_id_list(args.first(), "Status")?,
        }),
        _ => Err(invalid_active_job("unknown EmailSubscriptionMailer method")),
    }
}

/// `Time.now.utc.to_s`, which the sign-in token mail is given.
const SIGN_IN_TOKEN_TIME: &str = "%Y-%m-%d %H:%M:%S UTC";

fn global_id_value(model: &str, id: i64) -> Value {
    serde_json::json!({ "_aj_globalid": format!("gid://mastodon/{model}/{id}") })
}

fn active_job_time(value: &DateTime<Utc>) -> String {
    value.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

/// The job `deliver_later` enqueues, which upstream's Sidekiq runs too.
fn active_job(
    payload: &Payload,
    enqueued_at: DateTime<Utc>,
    scheduled_at: Option<DateTime<Utc>>,
) -> Value {
    use super::admin_mail_delivery::Action as Admin;
    use super::user_mail_delivery::Action as User;
    let gid = global_id_value;
    let gids =
        |model: &str, ids: &[i64]| -> Value { ids.iter().map(|id| gid(model, *id)).collect() };
    let mut params = Map::new();
    // `bang`: upstream sends the mail with `deliver_later!`.
    let (mailer, method, args, locale, bang) = match payload {
        Payload::Admin {
            recipient_account_id,
            action,
            locale,
        } => {
            params.insert(
                "recipient".to_owned(),
                gid("Account", *recipient_account_id),
            );
            let (method, args) = match action {
                Admin::NewReport { report_id } => ("new_report", vec![gid("Report", *report_id)]),
                Admin::NewAppeal { appeal_id } => ("new_appeal", vec![gid("Appeal", *appeal_id)]),
                Admin::NewPendingAccount { user_id } => {
                    ("new_pending_account", vec![gid("User", *user_id)])
                }
                Admin::NewPendingAccounts { account_ids } => {
                    ("new_pending_accounts", vec![gids("Account", account_ids)])
                }
                Admin::NewTrends {
                    link_ids,
                    tag_ids,
                    status_ids,
                } => (
                    "new_trends",
                    vec![
                        gids("PreviewCard", link_ids),
                        gids("Tag", tag_ids),
                        gids("Status", status_ids),
                    ],
                ),
                Admin::NewSoftwareUpdates => ("new_software_updates", Vec::new()),
                Admin::NewCriticalSoftwareUpdates => ("new_critical_software_updates", Vec::new()),
                Admin::EndOfSupportThreeMonthsWarning => {
                    ("end_of_support_three_months_warning", Vec::new())
                }
                Admin::EndOfSupportTwoWeeksWarning => {
                    ("end_of_support_two_weeks_warning", Vec::new())
                }
                Admin::EndOfSupportOutOfSupportWarning => {
                    ("end_of_support_out_of_support_warning", Vec::new())
                }
                Admin::AutoCloseRegistrations => ("auto_close_registrations", Vec::new()),
                Admin::NewModerationSuggestions => ("new_moderation_suggestions", Vec::new()),
            };
            let bang = matches!(action, Admin::NewTrends { .. });
            ("AdminMailer", method, args, locale, bang)
        }
        Payload::User {
            user_id,
            action,
            locale,
        } => {
            let (args, bang) = match action {
                User::ConfirmationInstructions { token }
                | User::ResetPasswordInstructions { token } => (vec![token.as_str().into()], false),
                User::PasswordChange | User::EmailChanged | User::Welcome => (Vec::new(), false),
                User::TwoFactorEnabled
                | User::TwoFactorDisabled
                | User::TwoFactorRecoveryCodesChanged
                | User::WebauthnEnabled
                | User::WebauthnDisabled => (Vec::new(), true),
                User::WebauthnCredentialAdded { credential_id }
                | User::WebauthnCredentialDeleted { credential_id } => {
                    (vec![gid("WebauthnCredential", *credential_id)], true)
                }
                User::BackupReady { backup_id } => (vec![gid("Backup", *backup_id)], false),
                User::Warning { warning_id } => (vec![gid("AccountWarning", *warning_id)], true),
                User::AppealApproved { appeal_id } | User::AppealRejected { appeal_id } => {
                    (vec![gid("Appeal", *appeal_id)], false)
                }
                User::SuspiciousSignIn {
                    remote_ip,
                    user_agent,
                    timestamp,
                }
                | User::Failed2fa {
                    remote_ip,
                    user_agent,
                    timestamp,
                } => {
                    let timestamp = serde_json::json!({
                        "_aj_serialized": "ActiveJob::Serializers::TimeSerializer",
                        "value": active_job_time(timestamp),
                    });
                    let args = vec![
                        remote_ip.as_str().into(),
                        user_agent.as_deref().into(),
                        timestamp,
                    ];
                    (args, true)
                }
                User::SignInToken {
                    remote_ip,
                    user_agent,
                    timestamp,
                } => {
                    let timestamp = timestamp.format(SIGN_IN_TOKEN_TIME).to_string();
                    let args = vec![
                        remote_ip.as_str().into(),
                        user_agent.as_deref().into(),
                        timestamp.into(),
                    ];
                    (args, true)
                }
                User::TermsOfServiceChanged {
                    terms_of_service_id,
                } => (vec![gid("TermsOfService", *terms_of_service_id)], false),
                User::AnnouncementPublished { announcement_id } => {
                    (vec![gid("Announcement", *announcement_id)], false)
                }
            };
            let args = std::iter::once(gid("User", *user_id)).chain(args).collect();
            ("UserMailer", action.name(), args, locale, bang)
        }
        Payload::Notification {
            recipient_account_id,
            notification_id,
            action,
            locale,
        } => {
            params.insert(
                "recipient".to_owned(),
                gid("Account", *recipient_account_id),
            );
            params.insert(
                "notification".to_owned(),
                gid("Notification", *notification_id),
            );
            (
                "NotificationMailer",
                action.name(),
                Vec::new(),
                locale,
                false,
            )
        }
        Payload::EmailSubscriptionConfirmation {
            subscription_id,
            locale,
        } => {
            params.insert(
                "subscription".to_owned(),
                gid("EmailSubscription", *subscription_id),
            );
            (
                "EmailSubscriptionMailer",
                "confirmation",
                Vec::new(),
                locale,
                false,
            )
        }
        Payload::EmailSubscriptionNotification {
            subscription_id,
            status_ids,
            locale,
        } => {
            params.insert(
                "subscription".to_owned(),
                gid("EmailSubscription", *subscription_id),
            );
            let args = vec![gids("Status", status_ids)];
            (
                "EmailSubscriptionMailer",
                "notification",
                args,
                locale,
                false,
            )
        }
    };
    let mut options = Map::new();
    let keywords = if params.is_empty() {
        serde_json::json!(["args"])
    } else {
        let keys: Vec<Value> = params.keys().cloned().map(Value::String).collect();
        params.insert("_aj_symbol_keys".to_owned(), Value::Array(keys));
        options.insert("params".to_owned(), Value::Object(params));
        serde_json::json!(["params", "args"])
    };
    options.insert("args".to_owned(), Value::Array(args));
    options.insert("_aj_ruby2_keywords".to_owned(), keywords);
    let delivery = if bang { "deliver_now!" } else { "deliver_now" };
    serde_json::json!([{
        "job_class": MAIL_DELIVERY_JOB,
        "job_id": crate::vendor::secure_random::uuid(),
        "provider_job_id": null,
        "queue_name": NATIVE_QUEUE,
        "priority": null,
        "arguments": [mailer, method, delivery, options],
        "executions": 0,
        "exception_executions": {},
        "locale": locale,
        "timezone": "UTC",
        "enqueued_at": active_job_time(&enqueued_at),
        "scheduled_at": scheduled_at.as_ref().map(active_job_time),
    }])
}

fn string_argument<'a>(args: &'a [Value], index: usize, name: &str) -> AppResult<&'a str> {
    args.get(index)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_active_job(&format!("missing {name}")))
}

fn optional_string_argument(args: &[Value], index: usize, name: &str) -> AppResult<Option<String>> {
    match args.get(index) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        _ => Err(invalid_active_job(&format!("invalid {name}"))),
    }
}

fn global_id_parameter(
    params: Option<&Map<String, Value>>,
    name: &str,
    model: &str,
) -> AppResult<i64> {
    global_id(
        params.and_then(|params| params.get(name)),
        model,
        &format!("{name} parameter"),
    )
}

fn global_id_argument(args: &[Value], index: usize, model: &str) -> AppResult<i64> {
    global_id(args.get(index), model, &format!("{model} argument"))
}

fn global_id(value: Option<&Value>, model: &str, name: &str) -> AppResult<i64> {
    let raw = value
        .and_then(|value| value.get("_aj_globalid"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_active_job(&format!("missing {name}")))?;
    let parsed =
        url::Url::parse(raw).map_err(|_| invalid_active_job(&format!("invalid {name}")))?;
    let mut segments = parsed
        .path_segments()
        .ok_or_else(|| invalid_active_job(&format!("invalid {name}")))?;
    let parsed_model = segments
        .next()
        .ok_or_else(|| invalid_active_job(&format!("invalid {name}")))?;
    let id = segments
        .next()
        .filter(|_| segments.next().is_none())
        .ok_or_else(|| invalid_active_job(&format!("invalid {name}")))?;
    if parsed.scheme() != "gid" || parsed_model != model {
        return Err(invalid_active_job(&format!("invalid {name}")));
    }
    id.parse::<i64>()
        .map_err(|_| invalid_active_job(&format!("invalid {name}")))
}

fn global_id_list(value: Option<&Value>, model: &str) -> AppResult<Vec<i64>> {
    value
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_active_job(&format!("missing {model} list")))?
        .iter()
        .map(|value| global_id(Some(value), model, &format!("{model} list item")))
        .collect()
}

fn time_argument(args: &[Value], index: usize) -> AppResult<DateTime<Utc>> {
    let value = args
        .get(index)
        .and_then(Value::as_object)
        .filter(|value| {
            matches!(
                value.get("_aj_serialized").and_then(Value::as_str),
                Some(
                    "ActiveJob::Serializers::TimeSerializer"
                        | "ActiveJob::Serializers::DateTimeSerializer"
                        | "ActiveJob::Serializers::TimeWithZoneSerializer"
                )
            )
        })
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_active_job("missing timestamp"))?;
    DateTime::parse_from_rfc3339(value)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| invalid_active_job("invalid timestamp"))
}

fn invalid_active_job(message: &str) -> AppError {
    AppError::InvalidParameter(format!("invalid ActionMailer job: {message}"))
}

async fn email_subscription_locale(pool: &PgPool, id: i64) -> AppResult<String> {
    sqlx::query_scalar::<_, String>("SELECT locale FROM email_subscriptions WHERE id=$1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub renderer: &'a crate::app::lib::inline_renderer::Renderer,
    pub delivery: &'a crate::app::mailers::delivery::DeliveryConfig,
    pub secret_key_base: &'a str,
    pub local_domain: &'a str,
    pub rails_root: &'a std::path::Path,
    pub logo_url: &'a str,
    /// The frontend build, whose files the emails' images are.
    pub vite: &'a crate::ViteRuntime,
    pub settings: &'a crate::app::services::activitypub_context::Settings,
    pub omniauth_only: bool,
    pub sso_account_sign_up: Option<&'a str>,
}

pub async fn prepare(
    context: &mut Context<'_>,
    payload: &Payload,
    now: DateTime<Utc>,
) -> crate::error::AppResult<crate::app::mailers::delivery::PreparedMessage> {
    prepare_optional(context, payload, now)
        .await?
        .ok_or(crate::error::AppError::NotFound)
}

async fn prepare_optional(
    context: &mut Context<'_>,
    payload: &Payload,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    match payload {
        Payload::EmailSubscriptionConfirmation {
            subscription_id,
            locale,
        } => Ok(Some(
            prepare_email_subscription_confirmation(context, *subscription_id, locale, now).await?,
        )),
        Payload::EmailSubscriptionNotification {
            subscription_id,
            status_ids,
            locale,
        } => Ok(Some(
            prepare_email_subscription_notification(
                context,
                *subscription_id,
                status_ids,
                locale,
                now,
            )
            .await?,
        )),
        Payload::Notification {
            recipient_account_id,
            notification_id,
            action,
            locale,
        } => {
            prepare_notification(
                context,
                *recipient_account_id,
                *notification_id,
                *action,
                locale,
                now,
            )
            .await
        }
        Payload::Admin {
            recipient_account_id,
            action,
            locale,
        } => {
            super::admin_mail_delivery::prepare(context, *recipient_account_id, action, locale, now)
                .await
        }
        Payload::User {
            user_id,
            action,
            locale,
        } => super::user_mail_delivery::prepare(context, *user_id, action, locale, now).await,
    }
}

pub async fn perform(
    context: &mut Context<'_>,
    payload: &Payload,
    now: DateTime<Utc>,
) -> crate::error::AppResult<()> {
    let Some(message) = prepare_optional(context, payload, now).await? else {
        return Ok(());
    };
    let bulk = matches!(payload, Payload::EmailSubscriptionNotification { .. })
        || matches!(payload, Payload::User { action, .. } if action.bulk());
    crate::app::mailers::delivery::deliver(context.delivery, message, bulk).await
}

async fn prepare_email_subscription_confirmation(
    context: &mut Context<'_>,
    subscription_id: i64,
    locale: &str,
    now: DateTime<Utc>,
) -> crate::error::AppResult<crate::app::mailers::delivery::PreparedMessage> {
    let subscription =
        crate::models::email_subscription::EmailSubscription::find(context.pool, subscription_id)
            .await?;
    let account = subscription.account(context.pool).await?;
    let locale = if locale.is_empty() { "en" } else { locale };
    let translations = crate::app::mailers::application_mailer::Translations::load_detached(
        context.rails_root,
        locale,
    )
    .await?;
    let signed = crate::vendor::signed_global_id::generate(
        context.secret_key_base,
        "EmailSubscription",
        subscription.id,
        "unsubscribe",
        now,
    );
    let routes = &context.renderer.ctx.routes;
    let unsubscribe_url = routes.unsubscribe_url(&signed, None);
    let confirmation_token = subscription.confirmation_token.as_deref().ok_or_else(|| {
        crate::error::AppError::Internal(
            "unconfirmed email subscription has no confirmation token".to_owned(),
        )
    })?;
    let confirmation_url = routes.root_url_with_confirmation_token(confirmation_token);
    let confirmation_html_url = routes.email_subscriptions_confirmation_url(confirmation_token);
    let avatar_path = account.avatar_original_url(&context.renderer.paperclip);
    let account_avatar_url = crate::app::helpers::routing_helper::full_asset_url(
        &avatar_path,
        &context.renderer.ctx.assets,
        routes,
    )
    .map_err(|error| crate::error::AppError::Internal(format!("asset URL failed: {error:?}")))?;
    let footer = context
        .settings
        .read(context.pool, context.redis, "email_footer_text")
        .await?;
    let footer = footer.as_str().filter(|value| !is_blank(value));
    let plan = crate::app::mailers::email_subscription_mailer::metadata(
        crate::app::mailers::email_subscription_mailer::Action::Confirmation,
        &translations,
        &subscription.email,
        &account.username,
        &account.display_name,
        context.local_domain,
        &unsubscribe_url,
    );
    let text = crate::app::mailers::email_subscription_mailer::confirmation_text(
        &translations,
        &account.username,
        &account.display_name,
        context.local_domain,
        &confirmation_url,
        &unsubscribe_url,
    );
    let html = crate::app::mailers::email_subscription_mailer::confirmation_html(
        &translations,
        &crate::app::mailers::email_subscription_mailer::HtmlContext {
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            site_hostname: context.local_domain,
            account_username: &account.username,
            account_display_name: &account.display_name,
            account_avatar_url: &account_avatar_url,
            unsubscribe_url: &unsubscribe_url,
            privacy_policy_url: &routes.privacy_policy_url(),
            available_sign_up_url: &routes.new_user_registration_url(),
            email_footer_text: footer,
        },
        &confirmation_html_url,
    );
    crate::app::mailers::delivery::build_message(context.delivery, &plan.metadata, text, Some(html))
        .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MailMedia {
    pub(super) image: bool,
    pub(super) url: String,
    pub(super) description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MailStatus {
    pub(super) account_name: String,
    pub(super) account_acct: String,
    pub(super) account_avatar_url: String,
    pub(super) spoiler_text: String,
    pub(super) text: String,
    pub(super) content_html: String,
    pub(super) media: Vec<MailMedia>,
    pub(super) created_at: String,
    pub(super) url: String,
    pub(super) quote: Option<Box<MailStatus>>,
}

#[derive(sqlx::FromRow)]
struct NotificationRecipient {
    id: i64,
    email: String,
    locale: Option<String>,
    time_zone: Option<String>,
    confirmed: bool,
    approved: bool,
    disabled: bool,
    otp_required_for_login: bool,
    has_webauthn_credentials: bool,
    role_requires_2fa: bool,
}

async fn prepare_notification(
    context: &mut Context<'_>,
    recipient_account_id: i64,
    notification_id: i64,
    action: NotificationAction,
    fallback_locale: &str,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let notification =
        match crate::models::notification::NotificationRow::find(context.pool, notification_id)
            .await
        {
            Ok(notification) => notification,
            Err(crate::error::AppError::NotFound)
            | Err(crate::error::AppError::Db(sqlx::Error::RowNotFound)) => return Ok(None),
            Err(error) => return Err(error),
        };
    if notification.account_id != recipient_account_id
        || match notification.resolved_type() {
            Some(crate::models::notification::NotificationType::Known(kind)) => {
                kind.name() != action.name()
            }
            _ => true,
        }
    {
        return Ok(None);
    }
    let recipient_account =
        match crate::models::account::find(context.pool, recipient_account_id).await {
            Ok(account) => account,
            Err(crate::error::AppError::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
    let everyone = crate::models::user_role::UserRoleRow::everyone(context.pool).await?;
    let recipient = sqlx::query_as::<_, NotificationRecipient>(
        "SELECT u.id,u.email,u.locale,u.time_zone,u.confirmed_at IS NOT NULL AS confirmed,\
         u.approved,u.disabled,u.otp_required_for_login,\
         EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id=u.id) \
           AS has_webauthn_credentials,\
         COALESCE(r.require_2fa,FALSE) AS role_requires_2fa \
         FROM users u LEFT JOIN user_roles r ON r.id=COALESCE(u.role_id,$2) \
         WHERE u.account_id=$1 ORDER BY u.id ASC LIMIT 1",
    )
    .bind(recipient_account_id)
    .bind(everyone.id)
    .fetch_optional(context.pool)
    .await?;
    let Some(recipient) = recipient else {
        return Ok(None);
    };
    let recipient_account_state = recipient_account.decision(false);
    let functional = crate::models::user::User {
        confirmed: recipient.confirmed,
        approved: recipient.approved,
        disabled: recipient.disabled,
        otp_required_for_login: recipient.otp_required_for_login,
        has_webauthn_credentials: recipient.has_webauthn_credentials,
        invite_id: None,
        role_id: None,
    }
    .functional(
        crate::models::user::AccountState {
            unavailable: recipient_account_state.is_unavailable(),
            memorial: recipient_account.memorial,
            moved: recipient_account_state.is_moved(),
        },
        recipient.role_requires_2fa,
    );
    if !functional {
        return Ok(None);
    }
    let sender =
        match crate::models::account::find(context.pool, notification.from_account_id).await {
            Ok(account) => account,
            Err(crate::error::AppError::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
    let locale = crate::models::user::normalize_locale(recipient.locale.as_deref())
        .or_else(|| crate::models::user::normalize_locale(Some(fallback_locale)))
        .unwrap_or_else(|| "en".to_owned());
    let translations = crate::app::mailers::application_mailer::Translations::load_detached(
        context.rails_root,
        &locale,
    )
    .await?;
    let signed = crate::vendor::signed_global_id::generate(
        context.secret_key_base,
        "User",
        recipient.id,
        "unsubscribe",
        now,
    );
    let routes = &context.renderer.ctx.routes;
    let unsubscribe_url = routes.unsubscribe_url(&signed, Some(action.name()));
    let sender_account = sender.decision(false);
    let sender_acct = sender_account.acct();
    let sender_pretty_acct = sender_account.pretty_acct();
    let time_zone = notification_time_zone(recipient.time_zone.as_deref());
    let status_row = if action.status() {
        let Some(status_id) = notification.target_status_id(context.pool).await? else {
            return Ok(None);
        };
        match crate::models::status::StatusRow::find_by_id(context.pool, status_id).await? {
            Some(status) => Some(status),
            None => return Ok(None),
        }
    } else {
        None
    };
    let status = match status_row.as_ref() {
        Some(row) => Some(load_mail_status(context, &translations, row, true, time_zone).await?),
        None => None,
    };
    let conversation = match status_row
        .as_ref()
        .and_then(|status| status.conversation_id)
    {
        Some(id) => crate::models::conversation::Conversation::find_by_id(context.pool, id)
            .await?
            .map(|conversation| (conversation.id, conversation.created_at)),
        None => None,
    };
    let metadata = crate::app::mailers::notification_mailer::metadata(
        &crate::app::mailers::notification_mailer::Input {
            action: action.name(),
            locale: &locale,
            recipient_email: &recipient.email,
            recipient_username: &recipient_account.username,
            sender_acct: &sender_acct,
            local_domain: context.local_domain,
            unsubscribe_url: &unsubscribe_url,
            functional_user: true,
            target_status_present: status.is_some(),
            conversation,
        },
    );
    let Some(metadata) = metadata else {
        return Ok(None);
    };
    let text_status =
        status.as_ref().map(
            |status| crate::app::mailers::notification_mailer::TextStatus {
                spoiler_text: &status.spoiler_text,
                text: &status.text,
                quoted_text: status.quote.as_ref().map(|quote| quote.text.as_str()),
                url: &status.url,
            },
        );
    let action_url = match action {
        NotificationAction::Follow => Some(routes.web_account_url(&sender_pretty_acct)),
        NotificationAction::FollowRequest => Some(routes.web_follow_requests_url()),
        _ => status.as_ref().map(|status| status.url.clone()),
    };
    let preferences_url = routes.settings_preferences_url();
    let text = crate::app::mailers::notification_mailer::text(
        &translations,
        &crate::app::mailers::notification_mailer::TextInput {
            action: action.name(),
            recipient_name: &recipient_account.username,
            sender_pretty_acct: &sender_pretty_acct,
            status: text_status.as_ref(),
            action_url: action_url.as_deref(),
            preferences_url: &preferences_url,
            unsubscribe_url: &unsubscribe_url,
        },
    );
    let Some(text) = text else {
        return Ok(None);
    };
    let media = status
        .as_ref()
        .map_or_else(Vec::new, |status| media_views(&status.media));
    let quote_media = status
        .as_ref()
        .and_then(|status| status.quote.as_ref())
        .map_or_else(Vec::new, |quote| media_views(&quote.media));
    let html_status =
        status.as_ref().map(
            |status| crate::app::mailers::notification_mailer::HtmlStatus {
                account_name: &status.account_name,
                account_acct: &status.account_acct,
                account_avatar_url: &status.account_avatar_url,
                spoiler_text: &status.spoiler_text,
                content_html: &status.content_html,
                media: &media,
                created_at: &status.created_at,
                url: &status.url,
                quote: status.quote.as_ref().map(|quote| {
                    crate::app::mailers::notification_mailer::NestedHtmlStatus {
                        account_name: &quote.account_name,
                        account_acct: &quote.account_acct,
                        account_avatar_url: &quote.account_avatar_url,
                        spoiler_text: &quote.spoiler_text,
                        content_html: &quote.content_html,
                        media: &quote_media,
                        created_at: &quote.created_at,
                        url: &quote.url,
                    }
                }),
            },
        );
    let account_name = if is_blank(&sender.display_name) {
        sender.username.clone()
    } else {
        sender.display_name.clone()
    };
    let account_acct = crate::app::helpers::accounts_helper::acct(
        sender.is_local(),
        &sender_account.acct(),
        &sender_pretty_acct,
        context.local_domain,
    );
    let account_avatar_url = full_asset_url(
        context,
        &sender.avatar_original_url(&context.renderer.paperclip),
    )?;
    let account_header_url = full_asset_url(
        context,
        &sender.header_original_url(&context.renderer.paperclip),
    )?;
    let account_stat = crate::models::account::account_stat(context.pool, sender.id).await?;
    let statuses_count = friendly_count(account_stat.statuses_count, &locale);
    let following_count = friendly_count(account_stat.following_count, &locale);
    let followers_count = friendly_count(account_stat.followers_count, &locale);
    let statuses_label =
        translations.plural_text(&["accounts", "posts"], account_stat.statuses_count);
    let following_label =
        translations.plural_text(&["accounts", "following"], account_stat.following_count);
    let followers_label =
        translations.plural_text(&["accounts", "followers"], account_stat.followers_count);
    let account =
        (!action.status()).then_some(crate::app::mailers::application_mailer::HtmlAccount {
            name: &account_name,
            acct: &account_acct,
            avatar_url: &account_avatar_url,
            header_url: &account_header_url,
            statuses_count: &statuses_count,
            statuses_label: &statuses_label,
            following_count: &following_count,
            following_label: &following_label,
            followers_count: &followers_count,
            followers_label: &followers_label,
        });
    let footer_logo_url = frontend_asset_url(
        context.vite,
        context.renderer,
        "images/mailer-new/common/logo-footer.png",
    )?;
    let heading_image_url = frontend_asset_url(
        context.vite,
        context.renderer,
        &format!("images/mailer-new/heading/{}", action.heading_image()),
    )?;
    let root_url = routes.root_url();
    let notifications_url = routes.settings_notifications_url();
    let html = crate::app::mailers::notification_mailer::html(
        action.name(),
        &translations,
        &crate::app::mailers::notification_mailer::HtmlContext {
            locale: &locale,
            root_url: &root_url,
            logo_url: context.logo_url,
            footer_logo_url: &footer_logo_url,
            site_hostname: context.local_domain,
            heading_image_url: &heading_image_url,
            preferences_url: &notifications_url,
            unsubscribe_url: &unsubscribe_url,
            sender_pretty_acct: &sender_pretty_acct,
        },
        html_status.as_ref(),
        account.as_ref(),
        action_url.as_deref().unwrap_or_default(),
    );
    let Some(html) = html else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(context.delivery, &metadata, text, Some(html))
            .await?,
    ))
}

fn friendly_count(value: i64, locale: &str) -> String {
    crate::app::helpers::application_helper::friendly_number_to_human(value.max(0), locale)
        .or_else(|| {
            crate::app::helpers::application_helper::friendly_number_to_human(value.max(0), "en")
        })
        .unwrap_or_else(|| value.max(0).to_string())
}

fn notification_time_zone(value: Option<&str>) -> Option<chrono_tz::Tz> {
    value.and_then(|value| {
        crate::app::helpers::settings_helper::time_zone_identifier(value)
            .unwrap_or(value)
            .parse()
            .ok()
    })
}

async fn prepare_email_subscription_notification(
    context: &mut Context<'_>,
    subscription_id: i64,
    status_ids: &[i64],
    locale: &str,
    now: DateTime<Utc>,
) -> crate::error::AppResult<crate::app::mailers::delivery::PreparedMessage> {
    if status_ids.is_empty() {
        return Err(crate::error::AppError::Internal(
            "email subscription notification has no statuses".to_owned(),
        ));
    }
    let subscription =
        crate::models::email_subscription::EmailSubscription::find(context.pool, subscription_id)
            .await?;
    let account = subscription.account(context.pool).await?;
    let locale = if locale.is_empty() { "en" } else { locale };
    let translations = crate::app::mailers::application_mailer::Translations::load_detached(
        context.rails_root,
        locale,
    )
    .await?;
    let signed = crate::vendor::signed_global_id::generate(
        context.secret_key_base,
        "EmailSubscription",
        subscription.id,
        "unsubscribe",
        now,
    );
    let available_sign_up_url = available_sign_up_url(context).await?;
    let routes = &context.renderer.ctx.routes;
    let unsubscribe_url = routes.unsubscribe_url(&signed, None);
    let avatar_path = account.avatar_original_url(&context.renderer.paperclip);
    let account_avatar_url = full_asset_url(context, &avatar_path)?;
    let footer = context
        .settings
        .read(context.pool, context.redis, "email_footer_text")
        .await?;
    let footer = footer.as_str().filter(|value| !is_blank(value));
    let mut statuses = Vec::with_capacity(status_ids.len());
    for row in crate::models::status::StatusRow::find_many(context.pool, status_ids).await? {
        statuses.push(load_mail_status(context, &translations, &row, true, None).await?);
    }
    let text_statuses: Vec<_> = statuses
        .iter()
        .map(
            |status| crate::app::mailers::notification_mailer::TextStatus {
                spoiler_text: &status.spoiler_text,
                text: &status.text,
                quoted_text: status.quote.as_ref().map(|quote| quote.text.as_str()),
                url: &status.url,
            },
        )
        .collect();
    let media: Vec<Vec<_>> = statuses
        .iter()
        .map(|status| media_views(&status.media))
        .collect();
    let quote_media: Vec<Vec<_>> = statuses
        .iter()
        .map(|status| {
            status
                .quote
                .as_ref()
                .map_or_else(Vec::new, |quote| media_views(&quote.media))
        })
        .collect();
    let html_statuses: Vec<_> = statuses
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
        .collect();
    let first = statuses.first().ok_or_else(|| {
        crate::error::AppError::Internal(
            "email subscription notification has no loadable statuses".to_owned(),
        )
    })?;
    let plan = crate::app::mailers::email_subscription_mailer::metadata(
        crate::app::mailers::email_subscription_mailer::Action::Notification {
            status_count: statuses.len(),
            first_status_text: &first.text,
        },
        &translations,
        &subscription.email,
        &account.username,
        &account.display_name,
        context.local_domain,
        &unsubscribe_url,
    );
    let text = crate::app::mailers::email_subscription_mailer::notification_text(
        &translations,
        &account.username,
        &account.display_name,
        &text_statuses,
        &unsubscribe_url,
    );
    let html = crate::app::mailers::email_subscription_mailer::notification_html(
        &translations,
        &crate::app::mailers::email_subscription_mailer::HtmlContext {
            locale,
            root_url: &routes.root_url(),
            logo_url: context.logo_url,
            site_hostname: context.local_domain,
            account_username: &account.username,
            account_display_name: &account.display_name,
            account_avatar_url: &account_avatar_url,
            unsubscribe_url: &unsubscribe_url,
            privacy_policy_url: &routes.privacy_policy_url(),
            available_sign_up_url: &available_sign_up_url,
            email_footer_text: footer,
        },
        &html_statuses,
    );
    crate::app::mailers::delivery::build_message(context.delivery, &plan.metadata, text, Some(html))
        .await
}

fn media_views(
    media: &[MailMedia],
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

pub(super) fn load_mail_status<'a>(
    context: &'a mut Context<'_>,
    translations: &'a crate::app::mailers::application_mailer::Translations,
    row: &'a crate::models::status::StatusRow,
    include_quote: bool,
    time_zone: Option<chrono_tz::Tz>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = crate::error::AppResult<MailStatus>> + Send + 'a>,
> {
    Box::pin(async move {
        let account = crate::models::account::find(context.pool, row.account_id).await?;
        let account_name = if is_blank(&account.display_name) {
            account.username.clone()
        } else {
            account.display_name.clone()
        };
        let account_acct = account.decision(false).pretty_acct();
        let account_avatar_url = full_asset_url(
            context,
            &account.avatar_original_url(&context.renderer.paperclip),
        )?;
        let content_html = crate::app::lib::inline_renderer::format_status_content(
            context.pool,
            context.redis,
            context.renderer,
            row,
        )
        .await?;
        let text = crate::app::helpers::formatting_helper::extract_status_plain_text(
            &row.text,
            row.is_local(),
        );
        let media = load_mail_media(context, row).await?;
        let quote = if include_quote && row.is_local() {
            match crate::models::quote::Quote::find_by_status(context.pool, row.id).await? {
                Some(quote) => match quote.quoted_status_id {
                    Some(status_id) => {
                        match crate::models::status::StatusRow::find_by_id(context.pool, status_id)
                            .await?
                        {
                            Some(quoted) => Some(Box::new(
                                load_mail_status(context, translations, &quoted, false, time_zone)
                                    .await?,
                            )),
                            None => None,
                        }
                    }
                    None => None,
                },
                None => None,
            }
        } else {
            None
        };
        Ok(MailStatus {
            account_name,
            account_acct: account_acct.clone(),
            account_avatar_url,
            spoiler_text: row.spoiler_text.clone(),
            text,
            content_html,
            media,
            created_at: localized_time(translations, row.created_at, time_zone),
            url: context
                .renderer
                .ctx
                .routes
                .web_account_status_url(&account_acct, row.id),
            quote,
        })
    })
}

async fn load_mail_media(
    context: &Context<'_>,
    status: &crate::models::status::StatusRow,
) -> crate::error::AppResult<Vec<MailMedia>> {
    let attachments =
        crate::models::media_attachment::MediaAttachmentRow::for_status(context.pool, status.id)
            .await?;
    let ids: Vec<i64> = attachments.iter().map(|attachment| attachment.id).collect();
    let order = crate::models::status::ordered_media_attachments(
        &ids,
        status.ordered_media_attachment_ids.as_deref(),
    );
    let mut media = Vec::with_capacity(order.len());
    for id in order {
        let Some(attachment) = attachments.iter().find(|attachment| attachment.id == id) else {
            continue;
        };
        let facts = attachment.facts(&context.renderer.paperclip, false);
        let local_url = full_asset_url(context, &facts.file_url_original)?;
        let image = attachment.kind_name() == Some("image") && !attachment.needs_redownload();
        let url = if image || status.is_local() {
            local_url
        } else {
            attachment.remote_url.clone()
        };
        media.push(MailMedia {
            image,
            url,
            description: attachment.description.clone().unwrap_or_default(),
        });
    }
    Ok(media)
}

fn full_asset_url(context: &Context<'_>, path: &str) -> crate::error::AppResult<String> {
    crate::app::helpers::routing_helper::full_asset_url(
        path,
        &context.renderer.ctx.assets,
        &context.renderer.ctx.routes,
    )
    .map_err(|error| crate::error::AppError::Internal(format!("asset URL failed: {error:?}")))
}

/// `frontend_asset_url(source)`: the build's file for `source`, such as
/// `images/mailer-new/common/logo-footer.png`, on the asset host.
pub(super) fn frontend_asset_url(
    vite: &crate::ViteRuntime,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    source: &str,
) -> crate::error::AppResult<String> {
    crate::app::helpers::routing_helper::frontend_asset_url(
        source,
        None,
        &vite.config,
        &vite.manifest,
        &renderer.ctx.assets,
        &renderer.ctx.routes,
    )
    .map_err(|error| crate::error::AppError::Internal(format!("asset URL failed: {error:?}")))
}

pub(super) fn localized_time(
    translations: &crate::app::mailers::application_mailer::Translations,
    value: chrono::NaiveDateTime,
    time_zone: Option<chrono_tz::Tz>,
) -> String {
    localized_time_as(translations, value, time_zone, "with_time_zone")
}

/// `l(value, format:)` with one of the locale's `time.formats`.
pub(super) fn localized_time_as(
    translations: &crate::app::mailers::application_mailer::Translations,
    value: chrono::NaiveDateTime,
    time_zone: Option<chrono_tz::Tz>,
    format: &str,
) -> String {
    use chrono::Datelike;

    let format = translations.text(&["time", "formats", format]);
    let names = crate::vendor::ruby_datetime::locale_data(translations.locale());
    let format = format
        .replace("%b", "__ABBR_MONTH__")
        .replace("%B", "__FULL_MONTH__");
    let (formatted, month0) = match time_zone {
        Some(time_zone) => {
            let local = value.and_utc().with_timezone(&time_zone);
            (local.format(&format).to_string(), local.month0())
        }
        None => {
            let local = value.and_utc();
            (local.format(&format).to_string(), local.month0())
        }
    };
    let abbreviated_name = names.abbr_months[month0 as usize];
    let full_name = names.months[month0 as usize];
    formatted
        .replace("__ABBR_MONTH__", abbreviated_name)
        .replace("__FULL_MONTH__", full_name)
}

async fn available_sign_up_url(context: &mut Context<'_>) -> crate::error::AppResult<String> {
    let registrations_mode = context
        .settings
        .read(context.pool, context.redis, "registrations_mode")
        .await?;
    if registrations_mode.as_str() == Some("none") || context.omniauth_only {
        return Ok("https://joinmastodon.org/".to_owned());
    }
    Ok(context
        .sso_account_sign_up
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| context.renderer.ctx.routes.new_user_registration_url()))
}

pub async fn enqueue(
    redis: &mut redis::aio::ConnectionManager,
    payload: &Payload,
    scheduled_at: Option<DateTime<Utc>>,
) -> crate::error::AppResult<String> {
    let now = Utc::now();
    let job = crate::app::jobs::build(
        ACTIVE_JOB_KIND,
        active_job(payload, now, scheduled_at),
        scheduled_at.unwrap_or(now),
        now,
    );
    Ok(crate::app::jobs::enqueue(redis, NATIVE_QUEUE, &job, now).await?)
}

#[cfg(test)]
mod sidekiq_compatibility_tests {
    use super::*;

    fn global_id(model: &str, id: i64) -> Value {
        serde_json::json!({"_aj_globalid": format!("gid://mastodon/{model}/{id}")})
    }

    fn mail_job(mailer: &str, method: &str, args: Value, params: Option<Value>) -> Value {
        let mut options = serde_json::json!({
            "args": args,
            "_aj_ruby2_keywords": ["args"],
        });
        if let Some(params) = params {
            let options = options.as_object_mut().unwrap();
            options.insert("params".to_owned(), params);
            options.insert(
                "_aj_ruby2_keywords".to_owned(),
                serde_json::json!(["params", "args"]),
            );
        }
        serde_json::json!([{
            "job_class": "ActionMailer::MailDeliveryJob",
            "arguments": [mailer, method, "deliver_now", options],
            "locale": "de",
        }])
    }

    #[test]
    fn sidekiq_compatibility_decodes_action_mailer_envelopes() {
        let admin = mail_job(
            "AdminMailer",
            "new_trends",
            serde_json::json!([
                [global_id("PreviewCard", 11)],
                [global_id("Tag", 12)],
                [global_id("Status", 13)]
            ]),
            Some(serde_json::json!({"recipient": global_id("Account", 10)})),
        );
        assert_eq!(
            parse_active_job_mail("Sidekiq::ActiveJob::Wrapper", &admin).unwrap(),
            ActiveJobMail::Ready(Payload::Admin {
                recipient_account_id: 10,
                action: super::super::admin_mail_delivery::Action::NewTrends {
                    link_ids: vec![11],
                    tag_ids: vec![12],
                    status_ids: vec![13],
                },
                locale: "de".to_owned(),
            })
        );

        let timestamp = "2026-08-15T03:04:05.123456789Z";
        let user = mail_job(
            "UserMailer",
            "suspicious_sign_in",
            serde_json::json!([
                global_id("User", 20),
                "192.0.2.1",
                null,
                {
                    "_aj_serialized": "ActiveJob::Serializers::TimeSerializer",
                    "value": timestamp,
                }
            ]),
            None,
        );
        assert_eq!(
            parse_active_job_mail(
                "ActiveJob::QueueAdapters::SidekiqAdapter::JobWrapper",
                &user,
            )
            .unwrap(),
            ActiveJobMail::Ready(Payload::User {
                user_id: 20,
                action: super::super::user_mail_delivery::Action::SuspiciousSignIn {
                    remote_ip: "192.0.2.1".to_owned(),
                    user_agent: None,
                    timestamp: DateTime::parse_from_rfc3339(timestamp)
                        .unwrap()
                        .with_timezone(&Utc),
                },
                locale: "de".to_owned(),
            })
        );

        let notification = mail_job(
            "NotificationMailer",
            "mention",
            serde_json::json!([]),
            Some(serde_json::json!({
                "recipient": global_id("Account", 30),
                "notification": global_id("Notification", 31),
            })),
        );
        assert_eq!(
            parse_active_job_mail("Sidekiq::ActiveJob::Wrapper", &notification).unwrap(),
            ActiveJobMail::Ready(Payload::Notification {
                recipient_account_id: 30,
                notification_id: 31,
                action: NotificationAction::Mention,
                locale: "de".to_owned(),
            })
        );

        let subscription = mail_job(
            "EmailSubscriptionMailer",
            "notification",
            serde_json::json!([[global_id("Status", 41), global_id("Status", 42)]]),
            Some(serde_json::json!({
                "subscription": global_id("EmailSubscription", 40),
            })),
        );
        assert_eq!(
            parse_active_job_mail("Sidekiq::ActiveJob::Wrapper", &subscription).unwrap(),
            ActiveJobMail::EmailSubscriptionNotification {
                subscription_id: 40,
                status_ids: vec![41, 42],
            }
        );
        assert!(is_active_job_mail(
            "Sidekiq::ActiveJob::Wrapper",
            &subscription
        ));
    }
}

#[cfg(test)]
mod active_job_tests {
    use super::super::{admin_mail_delivery::Action as Admin, user_mail_delivery::Action as User};
    use super::*;

    fn time(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .unwrap()
            .with_timezone(&Utc)
    }

    /// Jobs Mastodon 5.0 enqueued, with the random `job_id` left out.
    const UPSTREAM: &str = r#"
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["AdminMailer","new_software_updates","deliver_now",{"params":{"recipient":{"_aj_globalid":"gid://mastodon/Account/117771077929636339"},"_aj_symbol_keys":["recipient"]},"args":[],"_aj_ruby2_keywords":["params","args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:35.048202658Z","scheduled_at":null}
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["UserMailer","webauthn_credential_added","deliver_now!",{"args":[{"_aj_globalid":"gid://mastodon/User/2"},{"_aj_globalid":"gid://mastodon/WebauthnCredential/5"}],"_aj_ruby2_keywords":["args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:35.006367294Z","scheduled_at":null}
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["UserMailer","sign_in_token","deliver_now!",{"args":[{"_aj_globalid":"gid://mastodon/User/2"},"192.0.2.1","UA","2026-12-12 13:41:34 UTC"],"_aj_ruby2_keywords":["args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:34.970837613Z","scheduled_at":null}
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["UserMailer","suspicious_sign_in","deliver_now!",{"args":[{"_aj_globalid":"gid://mastodon/User/2"},"192.0.2.1","UA",{"_aj_serialized":"ActiveJob::Serializers::TimeSerializer","value":"2026-12-12T13:41:34.970110502Z"}],"_aj_ruby2_keywords":["args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:34.970313525Z","scheduled_at":null}
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["NotificationMailer","mention","deliver_now",{"params":{"recipient":{"_aj_globalid":"gid://mastodon/Account/117771077929636339"},"notification":{"_aj_globalid":"gid://mastodon/Notification/11"},"_aj_symbol_keys":["recipient","notification"]},"args":[],"_aj_ruby2_keywords":["params","args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:35.010555831Z","scheduled_at":"2026-12-12T13:43:35.010087646Z"}
{"job_class":"ActionMailer::MailDeliveryJob","provider_job_id":null,"queue_name":"mailers","priority":null,"arguments":["UserMailer","welcome","deliver_now",{"args":[{"_aj_globalid":"gid://mastodon/User/2"}],"_aj_ruby2_keywords":["args"]}],"executions":0,"exception_executions":{},"locale":"en","timezone":"UTC","enqueued_at":"2026-12-12T13:41:34.961552074Z","scheduled_at":"2026-12-12T14:41:34.960171561Z"}
"#;

    #[test]
    fn queued_mail_is_the_job_upstream_enqueues() {
        let account = 117_771_077_929_636_339;
        let user = |action| Payload::User {
            user_id: 2,
            action,
            locale: "en".to_owned(),
        };
        let ours = [
            (
                Payload::Admin {
                    recipient_account_id: account,
                    action: Admin::NewSoftwareUpdates,
                    locale: "en".to_owned(),
                },
                "2026-12-12T13:41:35.048202658Z",
                None,
            ),
            (
                user(User::WebauthnCredentialAdded { credential_id: 5 }),
                "2026-12-12T13:41:35.006367294Z",
                None,
            ),
            (
                user(User::SignInToken {
                    remote_ip: "192.0.2.1".to_owned(),
                    user_agent: Some("UA".to_owned()),
                    timestamp: time("2026-12-12T13:41:34Z"),
                }),
                "2026-12-12T13:41:34.970837613Z",
                None,
            ),
            (
                user(User::SuspiciousSignIn {
                    remote_ip: "192.0.2.1".to_owned(),
                    user_agent: Some("UA".to_owned()),
                    timestamp: time("2026-12-12T13:41:34.970110502Z"),
                }),
                "2026-12-12T13:41:34.970313525Z",
                None,
            ),
            (
                Payload::Notification {
                    recipient_account_id: account,
                    notification_id: 11,
                    action: NotificationAction::Mention,
                    locale: "en".to_owned(),
                },
                "2026-12-12T13:41:35.010555831Z",
                Some("2026-12-12T13:43:35.010087646Z"),
            ),
            (
                user(User::Welcome),
                "2026-12-12T13:41:34.961552074Z",
                Some("2026-12-12T14:41:34.960171561Z"),
            ),
        ];
        let upstream: Vec<Value> = UPSTREAM
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(upstream.len(), ours.len());
        for ((payload, enqueued_at, scheduled_at), expected) in ours.iter().zip(upstream) {
            let mut job = active_job(payload, time(enqueued_at), scheduled_at.map(time));
            let data = job[0].as_object_mut().unwrap();
            let job_id = data.remove("job_id").unwrap();
            assert_eq!(job_id.as_str().unwrap().len(), 36);
            assert_eq!(job[0], expected);
        }
    }

    #[test]
    fn every_queued_mail_reads_back() {
        let now = time("2026-12-12T13:41:34.5Z");
        let user = |action| Payload::User {
            user_id: 2,
            action,
            locale: "de".to_owned(),
        };
        let admin = |action| Payload::Admin {
            recipient_account_id: 3,
            action,
            locale: "de".to_owned(),
        };
        let token = "token".to_owned();
        let mut payloads = vec![
            user(User::ConfirmationInstructions {
                token: token.clone(),
            }),
            user(User::ResetPasswordInstructions { token }),
            user(User::PasswordChange),
            user(User::EmailChanged),
            user(User::TwoFactorEnabled),
            user(User::TwoFactorDisabled),
            user(User::TwoFactorRecoveryCodesChanged),
            user(User::WebauthnEnabled),
            user(User::WebauthnDisabled),
            user(User::WebauthnCredentialAdded { credential_id: 4 }),
            user(User::WebauthnCredentialDeleted { credential_id: 4 }),
            user(User::Welcome),
            user(User::BackupReady { backup_id: 5 }),
            user(User::Warning { warning_id: 6 }),
            user(User::AppealApproved { appeal_id: 7 }),
            user(User::AppealRejected { appeal_id: 7 }),
            user(User::TermsOfServiceChanged {
                terms_of_service_id: 8,
            }),
            user(User::AnnouncementPublished { announcement_id: 9 }),
            user(User::SuspiciousSignIn {
                remote_ip: "192.0.2.1".to_owned(),
                user_agent: None,
                timestamp: now,
            }),
            user(User::Failed2fa {
                remote_ip: "192.0.2.1".to_owned(),
                user_agent: None,
                timestamp: now,
            }),
            user(User::SignInToken {
                remote_ip: "192.0.2.1".to_owned(),
                user_agent: Some("UA".to_owned()),
                timestamp: time("2026-12-12T13:41:34Z"),
            }),
            admin(Admin::NewReport { report_id: 10 }),
            admin(Admin::NewAppeal { appeal_id: 7 }),
            admin(Admin::NewPendingAccount { user_id: 2 }),
            admin(Admin::NewPendingAccounts {
                account_ids: vec![11, 12],
            }),
            admin(Admin::NewTrends {
                link_ids: vec![13],
                tag_ids: Vec::new(),
                status_ids: vec![14, 15],
            }),
            admin(Admin::NewSoftwareUpdates),
            admin(Admin::NewCriticalSoftwareUpdates),
            admin(Admin::EndOfSupportThreeMonthsWarning),
            admin(Admin::EndOfSupportTwoWeeksWarning),
            admin(Admin::EndOfSupportOutOfSupportWarning),
            admin(Admin::AutoCloseRegistrations),
            admin(Admin::NewModerationSuggestions),
        ];
        for action in [
            NotificationAction::Mention,
            NotificationAction::Quote,
            NotificationAction::Follow,
            NotificationAction::Favourite,
            NotificationAction::Reblog,
            NotificationAction::FollowRequest,
        ] {
            payloads.push(Payload::Notification {
                recipient_account_id: 3,
                notification_id: 16,
                action,
                locale: "de".to_owned(),
            });
        }
        for payload in payloads {
            let job = active_job(&payload, now, None);
            assert_eq!(
                parse_active_job_mail(ACTIVE_JOB_KIND, &job).unwrap(),
                ActiveJobMail::Ready(payload)
            );
        }

        let confirmation = Payload::EmailSubscriptionConfirmation {
            subscription_id: 17,
            locale: "de".to_owned(),
        };
        assert_eq!(
            parse_active_job_mail(ACTIVE_JOB_KIND, &active_job(&confirmation, now, None)).unwrap(),
            ActiveJobMail::EmailSubscriptionConfirmation {
                subscription_id: 17
            }
        );
        let notification = Payload::EmailSubscriptionNotification {
            subscription_id: 17,
            status_ids: vec![14, 15],
            locale: "de".to_owned(),
        };
        assert_eq!(
            parse_active_job_mail(ACTIVE_JOB_KIND, &active_job(&notification, now, None)).unwrap(),
            ActiveJobMail::EmailSubscriptionNotification {
                subscription_id: 17,
                status_ids: vec![14, 15],
            }
        );
    }
}

#[cfg(test)]
mod localized_time_tests {
    use super::localized_time;
    use crate::app::mailers::application_mailer::Translations;

    fn translations(locale: &str) -> Translations {
        let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
        Translations::load(root, locale).expect("locales load")
    }

    #[test]
    fn month_names_come_from_the_generated_locale_table() {
        let value = chrono::NaiveDate::from_ymd_opt(2026, 8, 14)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();

        assert_eq!(
            localized_time(&translations("en"), value, None),
            "Aug 14, 2026, 12:00 UTC"
        );
        assert_eq!(
            localized_time(&translations("de"), value, None),
            "14. Aug 2026, 12:00 Uhr UTC"
        );
    }

    #[test]
    fn the_month_follows_the_time_zone() {
        let value = chrono::NaiveDate::from_ymd_opt(2026, 8, 31)
            .unwrap()
            .and_hms_opt(23, 0, 0)
            .unwrap();

        assert_eq!(
            localized_time(&translations("en"), value, Some(chrono_tz::Europe::Berlin)),
            "Sep 01, 2026, 01:00 CEST"
        );
    }
}
