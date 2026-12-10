use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::mail_delivery_job;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    NewReport {
        report_id: i64,
    },
    NewAppeal {
        appeal_id: i64,
    },
    NewPendingAccount {
        user_id: i64,
    },
    NewPendingAccounts {
        account_ids: Vec<i64>,
    },
    NewTrends {
        link_ids: Vec<i64>,
        tag_ids: Vec<i64>,
        status_ids: Vec<i64>,
    },
    NewSoftwareUpdates,
    NewCriticalSoftwareUpdates,
    EndOfSupportThreeMonthsWarning,
    EndOfSupportTwoWeeksWarning,
    EndOfSupportOutOfSupportWarning,
    AutoCloseRegistrations,
    NewModerationSuggestions,
}

#[derive(sqlx::FromRow)]
struct Recipient {
    email: String,
    locale: Option<String>,
}

pub async fn enqueue(
    redis: &mut redis::aio::ConnectionManager,
    recipient_account_id: i64,
    action: Action,
    locale: &str,
) -> crate::error::AppResult<String> {
    mail_delivery_job::enqueue_native(
        redis,
        &mail_delivery_job::Payload::Admin {
            recipient_account_id,
            action,
            locale: locale.to_owned(),
        },
        None,
    )
    .await
}

pub async fn prepare(
    context: &mut mail_delivery_job::Context<'_>,
    recipient_account_id: i64,
    action: &Action,
    fallback_locale: &str,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<crate::app::mailers::delivery::PreparedMessage>> {
    let recipient_account =
        match crate::models::account::find(context.pool, recipient_account_id).await {
            Ok(account) => account,
            Err(crate::error::AppError::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
    let recipient = sqlx::query_as::<_, Recipient>(
        "SELECT email,locale FROM users WHERE account_id=$1 ORDER BY id ASC LIMIT 1",
    )
    .bind(recipient_account_id)
    .fetch_optional(context.pool)
    .await?;
    let Some(recipient) = recipient else {
        return Ok(None);
    };
    let locale = crate::models::user::normalize_locale(recipient.locale.as_deref())
        .or_else(|| crate::models::user::normalize_locale(Some(fallback_locale)))
        .unwrap_or_else(|| "en".to_owned());
    let translations = crate::app::mailers::application_mailer::Translations::load_detached(
        context.rails_root,
        &locale,
    )
    .await?;
    let recipient_name = if is_blank(&recipient_account.display_name) {
        recipient_account.username.as_str()
    } else {
        recipient_account.display_name.as_str()
    };
    let prepared = match action {
        Action::NewReport { report_id } => {
            prepare_report(
                context,
                &translations,
                &recipient,
                recipient_name,
                *report_id,
            )
            .await?
        }
        Action::NewAppeal { appeal_id } => {
            prepare_appeal(
                context,
                &translations,
                &recipient,
                recipient_name,
                *appeal_id,
            )
            .await?
        }
        Action::NewPendingAccount { user_id } => {
            prepare_pending_account(context, &translations, &recipient, recipient_name, *user_id)
                .await?
        }
        Action::NewPendingAccounts { account_ids } => {
            prepare_pending_accounts(
                context,
                &translations,
                &recipient,
                recipient_name,
                account_ids,
            )
            .await?
        }
        Action::NewTrends {
            link_ids,
            tag_ids,
            status_ids,
        } => {
            prepare_trends(
                context,
                &translations,
                &recipient,
                recipient_name,
                Trends {
                    link_ids,
                    tag_ids,
                    status_ids,
                },
                now,
            )
            .await?
        }
        Action::NewSoftwareUpdates => {
            prepare_software_updates(context, &translations, &recipient, recipient_name, false)
                .await?
        }
        Action::NewCriticalSoftwareUpdates => {
            prepare_software_updates(context, &translations, &recipient, recipient_name, true)
                .await?
        }
        Action::EndOfSupportThreeMonthsWarning => {
            prepare_end_of_support(
                context,
                &translations,
                &recipient,
                recipient_name,
                "end_of_support_three_months_warning",
                crate::app::mailers::admin_mailer::Action::EndOfSupportThreeMonthsWarning,
            )
            .await?
        }
        Action::EndOfSupportTwoWeeksWarning => {
            prepare_end_of_support(
                context,
                &translations,
                &recipient,
                recipient_name,
                "end_of_support_two_weeks_warning",
                crate::app::mailers::admin_mailer::Action::EndOfSupportTwoWeeksWarning,
            )
            .await?
        }
        Action::EndOfSupportOutOfSupportWarning => {
            prepare_end_of_support(
                context,
                &translations,
                &recipient,
                recipient_name,
                "end_of_support_out_of_support_warning",
                crate::app::mailers::admin_mailer::Action::EndOfSupportOutOfSupportWarning,
            )
            .await?
        }
        Action::AutoCloseRegistrations => {
            let metadata = crate::app::mailers::admin_mailer::metadata(
                crate::app::mailers::admin_mailer::Action::AutoCloseRegistrations,
                &translations,
                &recipient.email,
                context.local_domain,
            );
            metadata.map(|metadata| {
                let text = crate::app::mailers::admin_mailer::auto_close_registrations_text(
                    &translations,
                    recipient_name,
                    context.local_domain,
                    &context.renderer.ctx.routes,
                );
                (metadata, text)
            })
        }
        Action::NewModerationSuggestions => {
            let metadata = crate::app::mailers::admin_mailer::metadata(
                crate::app::mailers::admin_mailer::Action::NewModerationSuggestions,
                &translations,
                &recipient.email,
                context.local_domain,
            );
            metadata.map(|metadata| {
                let text = crate::app::mailers::admin_mailer::moderation_suggestions_text(
                    &translations,
                    recipient_name,
                    &context
                        .renderer
                        .ctx
                        .routes
                        .admin_moderation_suggestions_url(),
                );
                (metadata, text)
            })
        }
    };
    let Some((metadata, text)) = prepared else {
        return Ok(None);
    };
    Ok(Some(
        crate::app::mailers::delivery::build_message(context.delivery, &metadata, text, None)
            .await?,
    ))
}

async fn prepare_report(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    report_id: i64,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let report = match crate::models::report::Report::find(context.pool, report_id).await {
        Ok(report) => report,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let reporter = match crate::models::account::find(context.pool, report.account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let target = match crate::models::account::find(context.pool, report.target_account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let reporter_account = reporter.decision(false);
    let target_account = target.decision(false);
    let local = reporter.is_local();
    let reporter_name = if local {
        reporter_account.pretty_acct()
    } else {
        reporter.domain.clone().unwrap_or_default()
    };
    let target_name = if local {
        target_account.pretty_acct()
    } else {
        target_account.acct()
    };
    let metadata = crate::app::mailers::admin_mailer::metadata(
        crate::app::mailers::admin_mailer::Action::NewReport { id: report.id },
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let text = crate::app::mailers::admin_mailer::report_text(
            local,
            translations,
            recipient_name,
            &target_name,
            &reporter_name,
            &context.renderer.ctx.routes.admin_report_url(report.id),
        );
        (metadata, text)
    }))
}

async fn prepare_appeal(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    appeal_id: i64,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let Some(appeal) = crate::models::appeal::Appeal::find(context.pool, appeal_id).await? else {
        return Ok(None);
    };
    let Some(strike) = crate::models::account_warning::AccountWarning::find(
        context.pool,
        appeal.account_warning_id,
    )
    .await?
    else {
        return Ok(None);
    };
    let target = match crate::models::account::find(context.pool, appeal.account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(moderator_id) = strike.account_id else {
        return Ok(None);
    };
    let moderator = match crate::models::account::find(context.pool, moderator_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(action) = strike.action() else {
        return Ok(None);
    };
    let action_text = translations.text(&["admin_mailer", "new_appeal", "actions", action.name()]);
    let date = mail_delivery_job::localized_time(translations, strike.created_at, None);
    let metadata = crate::app::mailers::admin_mailer::metadata(
        crate::app::mailers::admin_mailer::Action::NewAppeal {
            username: &target.username,
        },
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let text = crate::app::mailers::admin_mailer::appeal_text(
            translations,
            recipient_name,
            &crate::app::mailers::admin_mailer::Appeal {
                target: &target.username,
                action_taken_by: &moderator.username,
                date: &date,
                action: &action_text,
                text: &appeal.text,
                strike_url: &context.renderer.ctx.routes.disputes_strike_url(strike.id),
            },
        );
        (metadata, text)
    }))
}

async fn prepare_pending_account(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    user_id: i64,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let pending: Option<(i64, String, Option<String>)> =
        sqlx::query_as("SELECT account_id,email,host(sign_up_ip) FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_optional(context.pool)
            .await?;
    let Some((account_id, email, sign_up_ip)) = pending else {
        return Ok(None);
    };
    let account = match crate::models::account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(crate::error::AppError::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let invite_text =
        crate::models::user_invite_request::UserInviteRequest::find_by_user(context.pool, user_id)
            .await?
            .and_then(|request| request.text);
    let metadata = crate::app::mailers::admin_mailer::metadata(
        crate::app::mailers::admin_mailer::Action::NewPendingAccount {
            username: &account.username,
        },
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let text = crate::app::mailers::admin_mailer::pending_account_text(
            translations,
            recipient_name,
            &email,
            &account.username,
            sign_up_ip.as_deref().unwrap_or_default(),
            invite_text.as_deref(),
            &context.renderer.ctx.routes.admin_account_url(account.id),
        );
        (metadata, text)
    }))
}

/// `new_pending_accounts(accounts)`. A missing account fails the job's deserialization, so no
/// mail goes out.
async fn prepare_pending_accounts(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    account_ids: &[i64],
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT a.id, a.username, u.email, host(u.sign_up_ip), r.text FROM accounts a \
             LEFT JOIN users u ON u.account_id = a.id \
             LEFT JOIN user_invite_requests r ON r.user_id = u.id WHERE a.id = ANY($1)",
    )
    .bind(account_ids)
    .fetch_all(context.pool)
    .await?;
    let mut accounts = Vec::with_capacity(account_ids.len());
    for id in account_ids {
        let Some(row) = rows.iter().find(|row| row.0 == *id) else {
            return Ok(None);
        };
        accounts.push((row, context.renderer.ctx.routes.admin_account_url(*id)));
    }
    let metadata = crate::app::mailers::admin_mailer::metadata(
        crate::app::mailers::admin_mailer::Action::NewPendingAccounts,
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let views = accounts
            .iter()
            .map(
                |((_, username, email, sign_up_ip, invite_text), account_url)| {
                    crate::app::mailers::admin_mailer::PendingAccount {
                        email: email.as_deref().unwrap_or_default(),
                        username,
                        sign_up_ip: sign_up_ip.as_deref().unwrap_or_default(),
                        invite_text: invite_text.as_deref(),
                        account_url,
                    }
                },
            )
            .collect::<Vec<_>>();
        let text = crate::app::mailers::admin_mailer::pending_accounts_text(
            translations,
            recipient_name,
            context.local_domain,
            &views,
        );
        (metadata, text)
    }))
}

async fn prepare_software_updates(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    critical: bool,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let updates = crate::models::software_update::SoftwareUpdate::by_version(context.pool)
        .await?
        .into_iter()
        .filter(|update| !critical || update.urgent)
        .collect::<Vec<_>>();
    let views = updates
        .iter()
        .map(|update| crate::app::mailers::admin_mailer::SoftwareUpdate {
            version: &update.version,
            release_notes: &update.release_notes,
        })
        .collect::<Vec<_>>();
    let action = if critical {
        crate::app::mailers::admin_mailer::Action::NewCriticalSoftwareUpdates
    } else {
        crate::app::mailers::admin_mailer::Action::NewSoftwareUpdates
    };
    let metadata = crate::app::mailers::admin_mailer::metadata(
        action,
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let text = crate::app::mailers::admin_mailer::software_updates_text(
            critical,
            translations,
            recipient_name,
            &views,
            &context.renderer.ctx.routes,
        );
        (metadata, text)
    }))
}

async fn prepare_end_of_support(
    context: &mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    action_name: &str,
    action: crate::app::mailers::admin_mailer::Action<'_>,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let updates = crate::models::software_update::SoftwareUpdate::by_version(context.pool).await?;
    let views = updates
        .iter()
        .map(|update| crate::app::mailers::admin_mailer::SoftwareUpdate {
            version: &update.version,
            release_notes: &update.release_notes,
        })
        .collect::<Vec<_>>();
    let metadata = crate::app::mailers::admin_mailer::metadata(
        action,
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| {
        let text = crate::app::mailers::admin_mailer::end_of_support_text(
            action_name,
            translations,
            recipient_name,
            &views,
            &context.renderer.ctx.routes,
        );
        (metadata, text)
    }))
}

struct Trends<'a> {
    link_ids: &'a [i64],
    tag_ids: &'a [i64],
    status_ids: &'a [i64],
}

async fn prepare_trends(
    context: &mut mail_delivery_job::Context<'_>,
    translations: &crate::app::mailers::application_mailer::Translations,
    recipient: &Recipient,
    recipient_name: &str,
    trends: Trends<'_>,
    now: DateTime<Utc>,
) -> crate::error::AppResult<Option<(crate::app::mailers::application_mailer::Metadata, String)>> {
    let Trends {
        link_ids,
        tag_ids,
        status_ids,
    } = trends;
    let mut links = Vec::new();
    for id in link_ids {
        let card = match crate::models::preview_card::PreviewCard::find(context.pool, *id).await {
            Ok(card) => card,
            Err(crate::error::AppError::NotFound) => continue,
            Err(error) => return Err(error),
        };
        let Some(trend) = card.trend(context.pool).await? else {
            continue;
        };
        let today = card
            .history()
            .get(now)
            .accounts(context.redis)
            .await?
            .max(0) as u64;
        let yesterday = card
            .history()
            .get(now - Duration::days(1))
            .accounts(context.redis)
            .await?
            .max(0) as u64;
        links.push((card, trend, today, yesterday));
    }
    let mut tags = Vec::new();
    for tag in crate::models::tag::TagRow::find_by_ids(context.pool, tag_ids).await? {
        let Some(trend) = tag.trend(context.pool).await? else {
            continue;
        };
        let today = tag.history().get(now).accounts(context.redis).await?.max(0) as u64;
        let yesterday = tag
            .history()
            .get(now - Duration::days(1))
            .accounts(context.redis)
            .await?
            .max(0) as u64;
        tags.push((tag, trend, today, yesterday));
    }
    let mut statuses = Vec::new();
    for status in crate::models::status::StatusRow::find_by_ids(context.pool, status_ids).await? {
        let Some(trend) =
            crate::models::status_trend::StatusTrend::find_by_status(context.pool, status.id)
                .await?
        else {
            continue;
        };
        let account = match crate::models::account::find(context.pool, status.account_id).await {
            Ok(account) => account,
            Err(crate::error::AppError::NotFound) => continue,
            Err(error) => return Err(error),
        };
        let url = if status.is_local() {
            context
                .renderer
                .ctx
                .routes
                .short_account_status_url(&account.username, status.id)
                .unwrap_or_default()
        } else {
            status
                .url
                .clone()
                .or(status.uri.clone())
                .unwrap_or_default()
        };
        statuses.push((status, trend, url));
    }
    let generic_none = translations.text(&["generic", "none"]);
    let link_scores = links
        .iter()
        .map(|(_, trend, _, _)| rounded_score(trend.score))
        .collect::<Vec<_>>();
    let tag_scores = tags
        .iter()
        .map(|(_, trend, _, _)| rounded_score(trend.score))
        .collect::<Vec<_>>();
    let status_scores = statuses
        .iter()
        .map(|(_, trend, _)| rounded_score(trend.score))
        .collect::<Vec<_>>();
    let link_languages = links
        .iter()
        .map(|(card, _, _, _)| {
            crate::app::helpers::languages_helper::standard_locale_name(
                card.language.as_deref(),
                &generic_none,
            )
        })
        .collect::<Vec<_>>();
    let status_languages = statuses
        .iter()
        .map(|(status, _, _)| {
            crate::app::helpers::languages_helper::standard_locale_name(
                status.language.as_deref(),
                &generic_none,
            )
        })
        .collect::<Vec<_>>();
    let link_views = links
        .iter()
        .enumerate()
        .map(|(index, (card, _, today, yesterday))| {
            crate::app::mailers::admin_mailer::TrendingLink {
                title: &card.title,
                url: &card.url,
                language: &link_languages[index],
                today: *today,
                yesterday: *yesterday,
                score: &link_scores[index],
            }
        })
        .collect::<Vec<_>>();
    let tag_views = tags
        .iter()
        .enumerate()
        .map(
            |(index, (tag, _, today, yesterday))| crate::app::mailers::admin_mailer::TrendingTag {
                display_name: tag.display_name(),
                today: *today,
                yesterday: *yesterday,
                score: &tag_scores[index],
            },
        )
        .collect::<Vec<_>>();
    let status_views = statuses
        .iter()
        .enumerate()
        .map(
            |(index, (_, _, url))| crate::app::mailers::admin_mailer::TrendingStatus {
                url,
                language: &status_languages[index],
                score: &status_scores[index],
            },
        )
        .collect::<Vec<_>>();
    let text = crate::app::mailers::admin_mailer::trends_text(
        translations,
        recipient_name,
        &link_views,
        &tag_views,
        &status_views,
        &context.renderer.ctx.routes,
    );
    let Some(text) = text else {
        return Ok(None);
    };
    let metadata = crate::app::mailers::admin_mailer::metadata(
        crate::app::mailers::admin_mailer::Action::NewTrends { any_present: true },
        translations,
        &recipient.email,
        context.local_domain,
    );
    Ok(metadata.map(|metadata| (metadata, text)))
}

fn rounded_score(score: f64) -> String {
    ((score * 100.0).round() / 100.0).to_string()
}
