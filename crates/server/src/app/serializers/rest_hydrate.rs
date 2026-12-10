use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::serializers::rest_serializer as rest;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::report::{Category, Report};
use crate::models::status::StatusRow;

#[derive(sqlx::FromRow)]
struct AdminUserRow {
    id: i64,
    email: Option<String>,
    confirmed_at: Option<chrono::NaiveDateTime>,
    disabled: bool,
    approved: bool,
    locale: Option<String>,
    created_by_application_id: Option<i64>,
    invite_id: Option<i64>,
    role_id: Option<i64>,
}

pub async fn admin_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &AccountRow,
) -> AppResult<crate::app::serializers::ap_serializer::Doc> {
    let user: Option<AdminUserRow> = sqlx::query_as(
        "SELECT id, email, confirmed_at, disabled, approved, locale, created_by_application_id, \
                invite_id, role_id \
         FROM users WHERE account_id = $1 ORDER BY id ASC LIMIT 1",
    )
    .bind(row.id)
    .fetch_optional(pool)
    .await?;

    let (ips, invite_request) = match &user {
        Some(user) => (
            Some(user_ips(pool, user.id).await?),
            sqlx::query_scalar("SELECT text FROM user_invite_requests WHERE user_id = $1")
                .bind(user.id)
                .fetch_optional(pool)
                .await?
                .flatten(),
        ),
        None => (None, None),
    };

    let invite_id = user.as_ref().and_then(|user| user.invite_id);
    let invited_by_account_id: Option<i64> = match invite_id {
        Some(invite_id) => {
            sqlx::query_scalar(
                "SELECT users.account_id FROM invites \
             JOIN users ON users.id = invites.user_id WHERE invites.id = $1",
            )
            .bind(invite_id)
            .fetch_optional(pool)
            .await?
        }
        None => None,
    };

    let decision = row.decision(false);

    Ok(rest::admin_account(&rest::AdminAccount {
        id: row.id,
        username: row.username.clone(),
        domain: row.domain.clone(),
        created_at: row.created_at.and_utc(),
        email: user.as_ref().and_then(|user| user.email.clone()),
        ip: ips
            .as_ref()
            .and_then(|ips| ips.first().cloned())
            .and_then(|first| first.ip),
        confirmed: user.as_ref().map(|user| user.confirmed_at.is_some()),
        suspended: decision.is_suspended(),
        silenced: row.silenced_at.is_some(),
        sensitized: row.sensitized_at.is_some(),
        disabled: user.as_ref().map(|user| user.disabled),
        approved: user.as_ref().map(|user| user.approved),
        locale: user.as_ref().and_then(|user| user.locale.clone()),
        invite_request,
        created_by_application_id: user
            .as_ref()
            .and_then(|user| user.created_by_application_id)
            .map(|id| id.to_string()),
        invited: invite_id.is_some(),
        invited_by_account_id: invited_by_account_id.map(|id| id.to_string()),
        ips: ips.map(|ips| ips.into_iter().map(|ip| rest::admin_ip(&ip)).collect()),
        account: inline_renderer::account_doc(pool, redis, renderer, row, None).await?,
        role: role_doc(pool, user.as_ref().and_then(|user| user.role_id)).await?,
    }))
}

async fn user_ips(pool: &PgPool, user_id: i64) -> AppResult<Vec<rest::AdminIp>> {
    let rows: Vec<(Option<String>, Option<chrono::NaiveDateTime>)> = sqlx::query_as(
        "SELECT host(ip), used_at FROM user_ips WHERE user_id = $1 ORDER BY used_at DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(ip, used_at)| rest::AdminIp {
            ip,
            used_at: used_at.map(|at| at.and_utc()),
        })
        .collect())
}

async fn role_doc(
    pool: &PgPool,
    role_id: Option<i64>,
) -> AppResult<Option<crate::app::serializers::ap_serializer::Doc>> {
    let Some(role_id) = role_id else {
        return Ok(None);
    };
    let row: Option<crate::models::user_role::UserRoleRow> = sqlx::query_as(
        "SELECT id, collection_limit, color, created_at, highlighted, name, permissions, \
                position, require_2fa, updated_at FROM user_roles WHERE id = $1",
    )
    .bind(role_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(rest::role(&rest::Role {
        id: row.id,
        name: Some(row.name.clone()),
        permissions: row.permissions.to_string(),
        color: Some(row.color.clone()),
        highlighted: row.highlighted,
        collection_limit: i64::from(row.collection_limit),
    })))
}

pub async fn admin_report(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    report: &Report,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<crate::app::serializers::ap_serializer::Doc> {
    let account = account_doc_for(pool, redis, renderer, Some(report.account_id)).await?;
    let target_account =
        account_doc_for(pool, redis, renderer, Some(report.target_account_id)).await?;
    let assigned_account =
        account_doc_for(pool, redis, renderer, report.assigned_account_id).await?;
    let action_taken_by_account =
        account_doc_for(pool, redis, renderer, report.action_taken_by_account_id).await?;

    let mut statuses = Vec::new();
    for row in StatusRow::find_by_ids(pool, &report.status_ids).await? {
        statuses.push(inline_renderer::status_doc(pool, redis, renderer, &row, false, now).await?);
    }

    let mut rules = Vec::new();
    for rule_id in report.rule_ids.clone().unwrap_or_default() {
        let text: Option<String> = sqlx::query_scalar("SELECT text FROM rules WHERE id = $1")
            .bind(rule_id)
            .fetch_optional(pool)
            .await?;
        if let Some(text) = text {
            rules.push(rest::rule(&rest::Rule {
                id: rule_id,
                text: Some(text),
                hint: None,
                translations: Vec::new(),
            }));
        }
    }

    Ok(rest::admin_report(&rest::AdminReport {
        id: report.id,
        action_taken: report.action_taken_at.is_some(),
        action_taken_at: report.action_taken_at.map(|at| at.and_utc()),
        category: Category::from_value(i64::from(report.category))
            .map(|value| value.name().to_owned()),
        comment: Some(report.comment.clone()),
        forwarded: report.forwarded,
        created_at: report.created_at.and_utc(),
        updated_at: report.updated_at.and_utc(),
        account,
        target_account,
        assigned_account,
        action_taken_by_account,
        statuses,
        rules,
    }))
}

pub async fn report(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    record: &Report,
) -> AppResult<crate::app::serializers::ap_serializer::Doc> {
    let target_account =
        account_doc_for(pool, redis, renderer, Some(record.target_account_id)).await?;

    let collection_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT collection_id FROM collection_reports WHERE report_id = $1 ORDER BY id ASC",
    )
    .bind(record.id)
    .fetch_all(pool)
    .await?;

    Ok(rest::report(&rest::Report {
        id: record.id,
        action_taken: record.action_taken_at.is_some(),
        action_taken_at: record.action_taken_at.map(|at| at.and_utc()),
        category: Category::from_value(i64::from(record.category))
            .map(|value| value.name().to_owned()),
        comment: Some(record.comment.clone()),
        forwarded: record.forwarded,
        created_at: record.created_at.and_utc(),
        status_ids: Some(
            record
                .status_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>(),
        ),
        rule_ids: record
            .rule_ids
            .as_ref()
            .map(|ids| ids.iter().map(|id| id.to_string()).collect()),
        collection_ids: collection_ids.iter().map(|id| id.to_string()).collect(),
        target_account,
    }))
}

async fn account_doc_for(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    account_id: Option<i64>,
) -> AppResult<Option<crate::app::serializers::ap_serializer::Doc>> {
    let Some(account_id) = account_id else {
        return Ok(None);
    };
    let Some(row) = account::find_by_id(pool, account_id).await? else {
        return Ok(None);
    };
    Ok(Some(
        inline_renderer::account_doc(pool, redis, renderer, &row, None).await?,
    ))
}
