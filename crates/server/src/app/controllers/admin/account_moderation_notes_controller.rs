use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::views::account_card;
use crate::app::views::admin::account_warnings::account_warning as warning_view;
use crate::app::views::admin::accounts::buttons;
use crate::app::views::admin::accounts::counters;
use crate::app::views::admin::accounts::field;
use crate::app::views::admin::accounts::local_account;
use crate::app::views::admin::accounts::remote_account;
use crate::app::views::admin::accounts::show as show_view;
use crate::app::views::admin::accounts::user_ip;
use crate::app::views::admin::report_notes::report_note;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::error::AppError;
use crate::models::account_moderation_note::AccountModerationNote;
use crate::models::user_role::UserRoleRow;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PATH: &str = "/admin/account_moderation_notes";

#[derive(sqlx::FromRow)]
struct AccountUser {
    id: i64,
    email: String,
    unconfirmed_email: Option<String>,
    confirmed: bool,
    approved: bool,
    disabled: bool,
    current_sign_in_at: Option<chrono::NaiveDateTime>,
    locale: Option<String>,
    invite_id: Option<i64>,
    otp_required_for_login: bool,
    has_webauthn_credentials: bool,
    encrypted_password: String,
}

pub fn routes() -> Router<AppState> {
    Router::new().route(PATH, post(create)).route(
        "/admin/account_moderation_notes/{id}",
        axum::routing::delete(destroy),
    )
}

fn actor(
    web: &crate::app::controllers::application_controller::Web,
) -> Result<crate::policies::Actor<'_>, AppError> {
    Ok(current_user(web)?.actor())
}

fn flash(web: &mut crate::app::controllers::application_controller::Web, message: String) {
    web.flash.set("notice", Value::String(message));
}

async fn account_bio(
    state: &AppState,
    locale: &str,
    account: &crate::models::account::AccountRow,
    autoplay: bool,
) -> crate::error::AppResult<String> {
    let fields = account.fields();
    if fields.is_empty() && is_blank(&account.note) {
        return Ok(String::new());
    }
    let emojis =
        crate::app::helpers::accounts_helper::account_custom_emojis(state, account).await?;
    let mut redis = state.redis.clone();
    let mut field_rows = String::new();
    for account_field in &fields {
        let formatted_name = crate::app::helpers::application_helper::prerender_custom_emojis(
            &crate::app::lib::text_formatter::SafeHtml::from(
                crate::vendor::action_view::escape_once_html(&account_field.name),
            ),
            &emojis,
            crate::app::lib::emoji_formatter::Options::default(),
            autoplay,
        )
        .into_string();
        let facts = crate::app::helpers::formatting_helper::Field {
            value: account_field.value.clone(),
            verified: account_field.is_verified(),
            account_local: account_field.local,
            value_for_verification: account_field.value_for_verification().unwrap_or_default(),
        };
        let formatted_value = crate::app::lib::inline_renderer::with_resolved_mentions(
            state.reading(),
            &mut redis,
            &state.runtime.renderer,
            move |context| {
                crate::app::helpers::formatting_helper::account_field_value_format(
                    &facts, false, context,
                )
                .into_string()
            },
        )
        .await?;
        let formatted_value = crate::app::helpers::application_helper::prerender_custom_emojis(
            &crate::app::lib::text_formatter::SafeHtml::from(formatted_value),
            &emojis,
            crate::app::lib::emoji_formatter::Options::default(),
            autoplay,
        )
        .into_string();
        let verified_title = account_field
            .verified_at
            .map(|date| {
                let date = crate::vendor::ruby_datetime::localized_date(date.date(), locale);
                crate::app::views::views_i18n::t_with(
                    locale,
                    "accounts.link_verified_on",
                    &[("date", &date)],
                )
            })
            .unwrap_or_default();
        field_rows.push_str(&field::render(&field::Field {
            name: &account_field.name,
            formatted_name: &formatted_name,
            value: &account_field.value,
            verified: account_field.is_verified(),
            verified_title: &verified_title,
            assets: &state.web.assets,
            formatted_value: &formatted_value,
        }));
    }
    let mut out = String::from("<div class=\"admin-account-bio\">\n");
    if !field_rows.is_empty() {
        out.push_str("<div>\n<dl class=\"admin-account-bio__fields\">\n");
        out.push_str(&field_rows);
        out.push_str("</dl>\n</div>\n");
    }
    if !is_blank(&account.note) {
        let formatted = crate::app::helpers::accounts_helper::account_bio_html(
            state, account, &emojis, autoplay,
        )
        .await?;
        out.push_str("<div>\n<div class=\"admin-account-bio__content emojify\">\n");
        out.push_str(&formatted);
        out.push_str("\n</div>\n</div>\n");
    }
    out.push_str("</div>");
    Ok(out)
}

async fn account_warnings(
    state: &AppState,
    locale: &str,
    account: &crate::models::account::AccountRow,
    custom_only: bool,
) -> crate::error::AppResult<(String, i64)> {
    let warnings = if custom_only {
        crate::models::account_warning::AccountWarning::custom(state.reading(), account.id).await?
    } else {
        crate::models::account_warning::AccountWarning::latest(state.reading(), account.id).await?
    };
    let previous_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM account_warnings WHERE target_account_id = $1 AND overruled_at IS NULL",
    )
    .bind(account.id)
    .fetch_one(state.reading())
    .await?;
    let mut out = String::new();
    for warning in &warnings {
        let author = match warning.account_id {
            Some(id) => Some(crate::models::account::find(state.reading(), id).await?),
            None => None,
        };
        let appeal: Option<(Option<chrono::NaiveDateTime>, Option<chrono::NaiveDateTime>)> =
            sqlx::query_as(
                "SELECT approved_at, rejected_at FROM appeals WHERE account_warning_id = $1",
            )
            .bind(warning.id)
            .fetch_optional(state.reading())
            .await?;
        let appeal_status = appeal.and_then(|(approved, rejected)| {
            if approved.is_some() {
                None
            } else if rejected.is_some() {
                Some(warning_view::AppealStatus::Rejected)
            } else {
                Some(warning_view::AppealStatus::Pending)
            }
        });
        out.push_str(&warning_view::render(&warning_view::AccountWarning {
            locale,
            id: warning.id,
            action: warning
                .action()
                .map(crate::models::account_warning::Action::name)
                .unwrap_or_default(),
            author: author.as_ref().map(|account| account.username.as_str()),
            target: &account.pretty_acct(),
            overruled: warning.is_overruled(),
            report_id: warning.report_id,
            appeal_status,
            created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(
                warning.created_at,
            ),
            created_at_label: &crate::vendor::ruby_datetime::localized_datetime(
                warning.created_at,
                locale,
            ),
            assets: &state.web.assets,
        }));
    }
    Ok((out, previous_count))
}

async fn moderation_notes(
    state: &AppState,
    locale: &str,
    actor: &crate::policies::Actor<'_>,
    target_account_id: i64,
) -> crate::error::AppResult<String> {
    let notes = AccountModerationNote::chronological(state.reading(), target_account_id).await?;
    let mut out = String::new();
    let author_ids: Vec<i64> = notes.iter().map(|note| note.account_id).collect();
    let authors = crate::models::account::find_many(state.reading(), &author_ids).await?;
    for (note, author) in notes.iter().zip(authors) {
        let role_row = UserRoleRow::for_account(state.reading(), note.account_id).await?;
        let role = role_row.as_ref().map(UserRoleRow::as_role);
        let can_destroy = crate::policies::account_moderation_note::destroy(
            actor,
            &crate::policies::Record {
                account_id: Some(note.account_id),
                account_role: role.as_ref(),
                ..Default::default()
            },
        );
        let delete_link = if can_destroy {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "delete",
                crate::app::views::views_i18n::t(locale, "admin.reports.notes.delete"),
                &format!("/admin/account_moderation_notes/{}", note.id),
                &[("method", "delete")],
            )
        } else {
            String::new()
        };
        let content = crate::app::lib::inline_renderer::linkify_text(
            state.reading(),
            &mut state.redis.clone(),
            &state.runtime.renderer,
            &note.content,
        )
        .await?;
        out.push_str(&report_note::render(&report_note::ReportNote {
            dom_id: &report_note::dom_id(report_note::Kind::AccountModerationNote, note.id),
            avatar_url: &author.avatar_original_url(&state.runtime.renderer.paperclip),
            account_username: &author.username,
            account_path: &crate::config::Routes::admin_account_path(note.account_id),
            created_at_iso8601: &crate::vendor::ruby_datetime::naive_time_iso8601(note.created_at),
            created_at_title: &note.created_at.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            created_at_date: &crate::vendor::ruby_datetime::localized_date(
                note.created_at.date(),
                locale,
            ),
            content_html: &content,
            delete_link: &delete_link,
        }));
    }
    Ok(out)
}

pub(crate) struct NoteForm<'a> {
    pub errors: &'a [String],
    pub content: Option<&'a str>,
    pub autofocus: bool,
}

pub(crate) async fn render_show(
    state: &AppState,
    web: &mut crate::app::controllers::application_controller::Web,
    account: &crate::models::account::AccountRow,
    note_form: &NoteForm<'_>,
    custom_warnings: bool,
    autoplay_param: Option<&str>,
) -> crate::error::AppResult<page::Rendered> {
    let locale = web.locale();
    let csrf_token = web.csrf_token();
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        &locale,
        autoplay_param,
    )
    .await?
    .preferred;
    let card = account_card::render(state, account.id, false, autoplay).await?;
    let bio = account_bio(state, &locale, account, autoplay).await?;
    let stats = crate::models::account::account_stat(state.reading(), account.id).await?;
    let media_size: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(file_file_size), 0)::bigint FROM media_attachments WHERE account_id = $1",
    )
    .bind(account.id)
    .fetch_one(state.reading())
    .await?;
    let reports_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM reports WHERE account_id = $1")
            .bind(account.id)
            .fetch_one(state.reading())
            .await?;
    let targeted_reports_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM reports WHERE target_account_id = $1")
            .bind(account.id)
            .fetch_one(state.reading())
            .await?;
    let account_user: Option<AccountUser> = sqlx::query_as(
        "SELECT u.id, u.email, u.unconfirmed_email, u.confirmed_at IS NOT NULL AS confirmed, \
                u.approved, u.disabled, u.current_sign_in_at, u.locale, u.invite_id, \
                u.otp_required_for_login, \
                EXISTS(SELECT 1 FROM webauthn_credentials w WHERE w.user_id = u.id) \
                  AS has_webauthn_credentials, \
                u.encrypted_password \
         FROM users u WHERE u.account_id = $1",
    )
    .bind(account.id)
    .fetch_optional(state.reading())
    .await?;
    let deleted = account.requested_deletion_at.is_some() && !account.is_instance_actor();
    let login_status_key = counters::login_status_key(&counters::LoginState {
        suspended: account.suspended_at.is_some(),
        deleted,
        local: account.is_local(),
        memorial: account.memorial,
        silenced: account.silenced_at.is_some(),
        sensitized: account.sensitized_at.is_some(),
        user: account_user
            .as_ref()
            .map(|user| (user.approved, user.disabled, user.confirmed)),
    });
    let counters = counters::render(&counters::Counters {
        locale: &locale,
        account_id: account.id,
        statuses_count: &crate::vendor::number_helper::number_with_delimiter_for_locale(
            stats.statuses_count,
            &locale,
        )
        .unwrap_or_default(),
        media_size: &crate::vendor::number_helper::number_to_human_size_for_locale(
            media_size, &locale,
        )
        .unwrap_or_default(),
        followers_count: &crate::vendor::number_helper::number_with_delimiter_for_locale(
            stats.followers_count,
            &locale,
        )
        .unwrap_or_default(),
        reports_count: &crate::vendor::number_helper::number_with_delimiter_for_locale(
            reports_count,
            &locale,
        )
        .unwrap_or_default(),
        targeted_reports_count: &crate::vendor::number_helper::number_with_delimiter_for_locale(
            targeted_reports_count,
            &locale,
        )
        .unwrap_or_default(),
        login_status: crate::app::views::views_i18n::t(&locale, login_status_key),
        local: account.is_local(),
    });
    let deletion_request =
        crate::models::account_deletion_request::AccountDeletionRequest::find_by_account(
            state.reading(),
            account.id,
        )
        .await?;
    let deletion_date = deletion_request
        .as_ref()
        .and_then(|request| request.due_at())
        .map(|date| crate::vendor::ruby_datetime::localized_date(date.date(), &locale));
    let target_role = UserRoleRow::for_account(state.reading(), account.id)
        .await?
        .map(|row| row.as_role());
    let account_record = crate::policies::Record {
        role: target_role.as_ref(),
        instance_actor: account.is_instance_actor(),
        suspended_temporarily: account.suspended_at.is_some() && deletion_request.is_some(),
        suspension_origin_local: account.suspension_origin == Some(0),
        ..Default::default()
    };
    let user_record = crate::policies::Record {
        role: target_role.as_ref(),
        confirmed: account_user.as_ref().is_some_and(|user| user.confirmed),
        approved: account_user.as_ref().is_some_and(|user| user.approved),
        ..Default::default()
    };
    let current = current_user(web)?;
    let actor = current.actor();
    let buttons = if account.is_local() && account_user.is_none() {
        String::new()
    } else {
        buttons::render(&buttons::Buttons {
            locale: &locale,
            account_id: account.id,
            local: account.is_local(),
            suspended: account.suspended_at.is_some(),
            deleted,
            suspension_origin_remote: account.suspension_origin == Some(1),
            deletion_date: deletion_date.as_deref(),
            user_approved: account_user.as_ref().is_some_and(|user| user.approved),
            user_disabled: account_user.as_ref().is_some_and(|user| user.disabled),
            user_pending: account_user.as_ref().is_some_and(|user| !user.approved),
            user_confirmed: account_user.as_ref().is_some_and(|user| user.confirmed),
            sensitized: account.sensitized_at.is_some(),
            silenced: account.silenced_at.is_some(),
            memorial: account.memorial,
            can_unsuspend: crate::policies::account::unsuspend(&actor, &account_record),
            can_redownload: crate::policies::account::redownload(&actor),
            can_destroy: crate::policies::account::destroy(&actor, &account_record),
            can_warn: crate::policies::account::warn(&actor, &account_record),
            can_enable: crate::policies::user::enable(&actor),
            can_disable: crate::policies::user::disable(&actor, &user_record),
            can_unsensitive: crate::policies::account::unsensitive(&actor),
            can_sensitive: crate::policies::account::sensitive(&actor, &account_record),
            can_unsilence: crate::policies::account::unsilence(&actor),
            can_silence: crate::policies::account::silence(&actor, &account_record),
            can_approve: crate::policies::user::approve(&actor, &user_record),
            can_reject: crate::policies::user::reject(&actor, &user_record),
            can_confirm: crate::policies::user::confirm(&actor, &user_record),
            can_suspend: crate::policies::account::suspend(&actor, &account_record),
            can_memorialize: crate::policies::account::memorialize(&actor, &account_record),
        })
    };
    let details = if let Some(domain) = account.domain.as_deref() {
        let domain_block =
            crate::models::domain_block::rule_for_db(state.reading(), Some(domain)).await?;
        let inbox_host = crate::vendor::addressable_host::normalized_host(&account.inbox_url).ok();
        let shared_host =
            crate::vendor::addressable_host::normalized_host(&account.shared_inbox_url).ok();
        let inbox_available = match inbox_host {
            Some(host) => {
                crate::app::lib::delivery_failure_tracker::available(state.reading(), &host)
                    .await
                    .map_err(|error| AppError::Internal(format!("{error:?}")))?
            }
            None => true,
        };
        let shared_available = match shared_host {
            Some(host) => {
                crate::app::lib::delivery_failure_tracker::available(state.reading(), &host)
                    .await
                    .map_err(|error| AppError::Internal(format!("{error:?}")))?
            }
            None => true,
        };
        let domain_label = if domain_block.is_some() {
            crate::app::views::views_i18n::t(&locale, "admin.domain_blocks.view")
        } else {
            crate::app::views::views_i18n::t(&locale, "admin.accounts.view_domain")
        };
        let domain_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "search",
            domain_label,
            &format!("/admin/instances/{domain}"),
            &[],
        );
        let add_link = if domain_block.is_none() {
            Some(
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "hide_source",
                    crate::app::views::views_i18n::t(&locale, "admin.domain_blocks.add_new"),
                    &format!("/admin/domain_blocks/new?_domain={domain}"),
                    &[],
                ),
            )
        } else {
            None
        };
        remote_account::render(&remote_account::RemoteAccount {
            locale: &locale,
            inbox_url: &account.inbox_url,
            shared_inbox_url: &account.shared_inbox_url,
            inbox_available,
            shared_inbox_available: shared_available,
            assets: &state.web.assets,
            domain_link: &domain_link,
            add_domain_block_link: add_link.as_deref(),
        })
    } else if let Some(user) = account_user.as_ref() {
        let sure = crate::app::views::views_i18n::t(&locale, "admin.accounts.are_you_sure");
        let avatar_link = account.avatar_file_name.is_some().then(|| {
            if crate::policies::account::remove_avatar(&actor, &account_record) {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "delete",
                    crate::app::views::views_i18n::t(&locale, "admin.accounts.remove_avatar"),
                    &format!("/admin/accounts/{}/remove_avatar", account.id),
                    &[("method", "post"), ("data-confirm", sure)],
                )
            } else {
                String::new()
            }
        });
        let header_link = account.header_file_name.is_some().then(|| {
            if crate::policies::account::remove_header(&actor, &account_record) {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "delete",
                    crate::app::views::views_i18n::t(&locale, "admin.accounts.remove_header"),
                    &format!("/admin/accounts/{}/remove_header", account.id),
                    &[("method", "post"), ("data-confirm", sure)],
                )
            } else {
                String::new()
            }
        });
        let change_role_link = if crate::policies::user::change_role(&actor, &user_record) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "contact_mail",
                crate::app::views::views_i18n::t(&locale, "admin.accounts.change_role.label"),
                &format!("/admin/users/{}/role", user.id),
                &[],
            )
        } else {
            String::new()
        };
        let change_email_link = if crate::policies::user::change_email(&actor, &user_record) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "edit",
                crate::app::views::views_i18n::t(&locale, "admin.accounts.change_email.label"),
                &format!("/admin/accounts/{}/change_email", account.id),
                &[],
            )
        } else {
            String::new()
        };
        let email_domain = user.email.rsplit_once('@').map_or("", |(_, domain)| domain);
        let encoded_email = crate::vendor::action_view::url_encode(&format!("%@{email_domain}"));
        let same_email_domain_link =
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "search",
                crate::app::views::views_i18n::t(
                    &locale,
                    "admin.accounts.search_same_email_domain",
                ),
                &format!("/admin/accounts?email={encoded_email}"),
                &[],
            );
        let can_block_email_domain = crate::policies::email_domain_block::create(&actor);
        let add_email_domain_block_link = can_block_email_domain.then(|| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "hide_source",
                crate::app::views::views_i18n::t(&locale, "admin.accounts.add_email_domain_block"),
                &format!("/admin/email_domain_blocks/new?_domain={email_domain}"),
                &[],
            )
        });
        let resend_confirmation_link = if crate::policies::user::confirm(&actor, &user_record) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "refresh",
                crate::app::views::views_i18n::t(
                    &locale,
                    "admin.accounts.resend_confirmation.send",
                ),
                &format!("/admin/accounts/{}/confirmation/resend", account.id),
                &[("method", "post")],
            )
        } else {
            String::new()
        };
        let two_factor_enabled = user.otp_required_for_login || user.has_webauthn_credentials;
        let table_link = |icon: &str, key: &str, path: &str, options: &[(&str, &str)]| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                icon,
                crate::app::views::views_i18n::t(&locale, key),
                path,
                options,
            )
        };
        let sign_in_token_path = format!("/admin/users/{}/sign_in_token_authentication", user.id);
        let mut redis = state.redis.clone();
        let sign_in_token_disabled =
            crate::models::concerns::user::sign_in_token::disabled(&mut redis, user.id).await?;
        let security_link =
            if two_factor_enabled && crate::policies::user::disable_2fa(&actor, &user_record) {
                Some(table_link(
                    "lock_open",
                    "admin.accounts.disable_two_factor_authentication",
                    &format!("/admin/users/{}/two_factor_authentication", user.id),
                    &[("method", "delete")],
                ))
            } else if crate::models::concerns::user::sign_in_token::suspicious_inactive_sign_in(
                sign_in_token_disabled,
                two_factor_enabled,
                &user.encrypted_password,
                user.current_sign_in_at,
                chrono::Utc::now(),
            ) && crate::policies::user::disable_sign_in_token(&actor, &user_record)
            {
                Some(table_link(
                    "lock_open",
                    "admin.accounts.disable_sign_in_token",
                    &sign_in_token_path,
                    &[("method", "delete"), ("data-confirm", sure)],
                ))
            } else if sign_in_token_disabled
                && crate::policies::user::enable_sign_in_token(&actor, &user_record)
            {
                Some(table_link(
                    "lock",
                    "admin.accounts.enable_sign_in_token",
                    &sign_in_token_path,
                    &[("method", "post"), ("data-confirm", sure)],
                ))
            } else {
                None
            };
        let can_reset_password = crate::policies::user::reset_password(&actor, &user_record);
        let reset_password_link = can_reset_password.then(|| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "key",
                crate::app::views::views_i18n::t(&locale, "admin.accounts.reset_password"),
                &format!("/admin/accounts/{}/reset", account.id),
                &[("method", "post"), ("data-confirm", sure)],
            )
        });
        let ips =
            crate::models::user_ip::UserIp::for_user_by_latest(state.reading(), user.id).await?;
        let ip_rows = ips
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let ip = row.ip.as_deref().unwrap_or_default();
                let search_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "search",
                    crate::app::views::views_i18n::t(&locale, "admin.accounts.search_same_ip"),
                    &format!(
                        "/admin/accounts?ip={}",
                        crate::vendor::action_view::url_encode(ip)
                    ),
                    &[],
                );
                user_ip::render(&user_ip::UserIp {
                    locale: &locale,
                    ip,
                    first: index == 0,
                    size: ips.len(),
                    search_link: &search_link,
                })
            })
            .collect::<String>();
        let invited_by_link = match user.invite_id {
            Some(invite_id) => {
                let inviter_account_id: Option<i64> = sqlx::query_scalar(
                    "SELECT inviter.account_id FROM invites i \
                     JOIN users inviter ON inviter.id = i.user_id WHERE i.id = $1",
                )
                .bind(invite_id)
                .fetch_optional(state.reading())
                .await?;
                let inviter = match inviter_account_id {
                    Some(id) => Some(crate::models::account::find(state.reading(), id).await?),
                    None => None,
                };
                crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
                    state.reading(),
                    inviter.as_ref(),
                    None,
                    &state.runtime.renderer.paperclip,
                )
                .await?
            }
            None => None,
        };
        let role_name = target_role
            .as_ref()
            .filter(|role| !role.is_everyone())
            .map(|role| role.name.as_str())
            .unwrap_or_else(|| {
                crate::app::views::views_i18n::t(&locale, "admin.accounts.no_role_assigned")
            });
        let locale_name = crate::app::helpers::languages_helper::standard_locale_name(
            user.locale.as_deref(),
            crate::app::views::views_i18n::t(&locale, "generic.none"),
        );
        let joined_iso8601 = crate::vendor::ruby_datetime::naive_time_iso8601(account.created_at);
        let joined_label =
            crate::vendor::ruby_datetime::localized_datetime(account.created_at, &locale);
        let activity_iso8601 = user
            .current_sign_in_at
            .map(crate::vendor::ruby_datetime::naive_time_iso8601);
        let activity_label = user
            .current_sign_in_at
            .map(|at| crate::vendor::ruby_datetime::localized_datetime(at, &locale));
        let activity = activity_iso8601.as_deref().zip(activity_label.as_deref());
        local_account::render(&local_account::LocalAccount {
            locale: &locale,
            avatar_link: avatar_link.as_deref(),
            header_link: header_link.as_deref(),
            role_name,
            change_role_link: &change_role_link,
            email_rowspan: if can_block_email_domain { 3 } else { 2 },
            email: &user.email,
            change_email_link: &change_email_link,
            same_email_domain_link: &same_email_domain_link,
            add_email_domain_block_link: add_email_domain_block_link.as_deref(),
            unconfirmed_email: user.unconfirmed_email.as_deref(),
            confirmed: user.confirmed,
            resend_confirmation_link: &resend_confirmation_link,
            security_rowspan: if can_reset_password { 2 } else { 1 },
            two_factor_enabled,
            security_link: security_link.as_deref(),
            reset_password_link: reset_password_link.as_deref(),
            locale_name: &locale_name,
            joined_iso8601: &joined_iso8601,
            joined_label: &joined_label,
            ip_rows: &ip_rows,
            activity,
            invited_by_link: invited_by_link.as_deref(),
        })
    } else {
        String::new()
    };
    let deleted_local = account.is_local() && account_user.is_none();
    let deleted_unblock_link = if deleted_local {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM canonical_email_blocks WHERE reference_account_id = $1)",
        )
        .bind(account.id)
        .fetch_one(state.reading())
        .await?;
        Some(
            if blocked && crate::policies::account::unblock_email(&actor) {
                crate::vendor::action_view::link_to(
                    Some(&crate::vendor::action_view::Content::text(
                        crate::app::views::views_i18n::t(&locale, "admin.accounts.unblock_email"),
                    )),
                    &format!("/admin/accounts/{}/unblock_email", account.id),
                    &[
                        (
                            "class".to_owned(),
                            crate::vendor::action_view::AttrValue::str("button"),
                        ),
                        (
                            "method".to_owned(),
                            crate::vendor::action_view::AttrValue::str("post"),
                        ),
                    ],
                )
            } else {
                String::new()
            },
        )
    } else {
        None
    };
    let (warnings_html, previous_strikes_count) = if deleted_local {
        (String::new(), 0)
    } else {
        account_warnings(state, &locale, account, custom_warnings).await?
    };
    let notes_html = if deleted_local {
        String::new()
    } else {
        moderation_notes(state, &locale, &actor, account.id).await?
    };
    let invite_request = match account_user.as_ref() {
        Some(user) => crate::models::user_invite_request::UserInviteRequest::find_by_user(
            state.reading(),
            user.id,
        )
        .await?
        .and_then(|request| request.text)
        .filter(|text| !is_blank(text)),
        None => None,
    };
    let account_link = if invite_request.is_some() {
        crate::app::helpers::admin_helpers::account_moderation_notes_helper::admin_account_link_to(
            state.reading(),
            Some(account),
            None,
            &state.runtime.renderer.paperclip,
        )
        .await?
        .unwrap_or_default()
    } else {
        String::new()
    };
    let errors_html = error_messages::render(&locale, note_form.errors.len(), note_form.errors);
    let content_errors = note_form
        .errors
        .iter()
        .map(|error| error.strip_prefix("Content ").unwrap_or(error).to_owned())
        .collect::<Vec<_>>();
    let registration_app: Option<String> = match account_user.as_ref() {
        Some(user) => {
            sqlx::query_scalar(
                "SELECT a.name FROM users u \
                 JOIN oauth_applications a ON a.id = u.created_by_application_id \
                 WHERE u.id = $1",
            )
            .bind(user.id)
            .fetch_optional(state.reading())
            .await?
        }
        None => None,
    };
    let mut redis = state.redis.clone();
    let trendable = account.is_trendable(
        state
            .runtime
            .settings
            .read_bool(state.reading(), &mut redis, "trendable_by_default")
            .await?,
    );
    let follow_recommendation_suppressed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM follow_recommendation_suppressions WHERE account_id = $1)",
    )
    .bind(account.id)
    .fetch_one(state.reading())
    .await?;
    let sure = crate::app::views::views_i18n::t(&locale, "admin.accounts.are_you_sure");
    let table_link = |icon: &str, key: &str, path: &str, method: &str| {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            icon,
            crate::app::views::views_i18n::t(&locale, key),
            path,
            &[("method", method), ("data-confirm", sure)],
        )
    };
    let trends_path = format!("/admin/accounts/{}/trends/approval", account.id);
    let trends_link = crate::policies::account::review(&actor).then(|| {
        if trendable {
            table_link(
                "close",
                "admin.accounts.trends.disallow",
                &trends_path,
                "delete",
            )
        } else {
            table_link("check", "admin.accounts.trends.allow", &trends_path, "post")
        }
    });
    let suppression_path = format!(
        "/admin/accounts/{}/follow_recommendations/suppression",
        account.id
    );
    let follow_recommendation_link = if crate::policies::follow_recommendation::unsuppress(&actor)
        && follow_recommendation_suppressed
    {
        Some(table_link(
            "check",
            "admin.accounts.follow_recommendations.unsuppress",
            &suppression_path,
            "delete",
        ))
    } else if crate::policies::follow_recommendation::suppress(&actor) {
        Some(table_link(
            "close",
            "admin.accounts.follow_recommendations.suppress",
            &suppression_path,
            "post",
        ))
    } else {
        None
    };
    let account_name = account.pretty_acct();
    let body = show_view::render(&show_view::Show {
        locale: &locale,
        account_card: &card,
        bio: &bio,
        counters: &counters,
        details: &details,
        buttons: &buttons,
        account: &account_name,
        instance_actor: account.is_instance_actor(),
        deleted_unblock_link: deleted_unblock_link.as_deref(),
        warnings: &warnings_html,
        previous_strikes_count,
        notes: &notes_html,
        error_messages: &errors_html,
        content_errors: &content_errors,
        authenticity_token: Some(&csrf_token),
        target_account_id: account.id,
        content: note_form.content.unwrap_or_default(),
        autofocus: note_form.autofocus,
        invite_request: invite_request.as_deref(),
        account_link: &account_link,
        registration_app: registration_app.as_deref(),
        discoverable: account.discoverable.unwrap_or(false),
        trendable,
        trends_link: trends_link.as_deref(),
        follow_recommendation_suppressed,
        follow_recommendation_link: follow_recommendation_link.as_deref(),
    });
    let title = show_view::page_title(&account_name);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: crate::config::Routes::admin_account_path(account.id),
        },
    )
    .await
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let current = current_user(&web)?.user.account_id;
        let current_actor = actor(&web)?;
        let params = Parameters::from_request(request).await?;
        if !crate::policies::account_moderation_note::create(&current_actor) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        params.require("account_moderation_note")?;
        let field = |name: &str| {
            params
                .dig(&["account_moderation_note", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let target_account_id = field("target_account_id")
            .map(|value| crate::vendor::ruby_coerce::to_i(&value))
            .unwrap_or_default();
        crate::models::account::find(state.reading(), target_account_id).await?;
        let content = field("content").unwrap_or_default();
        Ok(
            match AccountModerationNote::create(
                state.writing(),
                current,
                target_account_id,
                &content,
            )
            .await
            {
                Ok(_) => {
                    let locale = web.locale();
                    flash(
                        &mut web,
                        crate::app::views::views_i18n::t(
                            &locale,
                            "admin.account_moderation_notes.created_msg",
                        )
                        .to_owned(),
                    );
                    finish_redirect(
                        &mut web,
                        &crate::config::Routes::admin_account_path(target_account_id),
                    )
                }
                Err(AppError::Validation(message)) => {
                    let account =
                        crate::models::account::find(state.reading(), target_account_id).await?;
                    let errors = vec![message];
                    let autoplay = params.string("autoplay");
                    let rendered = render_show(
                        &state,
                        &mut web,
                        &account,
                        &NoteForm {
                            errors: &errors,
                            content: Some(&content),
                            autofocus: true,
                        },
                        true,
                        autoplay.as_deref(),
                    )
                    .await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = AccountModerationNote::find(state.reading(), id).await?;
        let account_role = UserRoleRow::for_account(state.reading(), record.account_id).await?;
        let allowed = crate::policies::account_moderation_note::destroy(
            &actor(&web)?,
            &crate::policies::Record {
                account_id: Some(record.account_id),
                account_role: account_role.as_ref().map(|role| role.as_role()).as_ref(),
                ..Default::default()
            },
        );
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }
        record.destroy(state.writing()).await?;
        let locale = web.locale();
        flash(
            &mut web,
            crate::app::views::views_i18n::t(
                &locale,
                "admin.account_moderation_notes.destroyed_msg",
            )
            .to_owned(),
        );
        Ok(finish_redirect(
            &mut web,
            &crate::config::Routes::admin_account_path(record.target_account_id),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
