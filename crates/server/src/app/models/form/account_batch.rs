use redis::aio::ConnectionManager;
use serde_json::json;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub account_ids: Vec<i64>,
    pub select_all_matching: Option<String>,
    pub query_ids: Vec<i64>,
}

impl AccountBatch {
    pub fn select_all_matching(&self) -> bool {
        self.select_all_matching.as_deref() == Some("1")
    }

    pub fn target_ids(&self) -> Vec<i64> {
        if self.select_all_matching() {
            self.query_ids.clone()
        } else {
            self.account_ids.clone()
        }
    }
}

pub struct Authorizer<'a> {
    pub suppress_follow_recommendation: &'a (dyn Fn() -> AppResult<()> + Send + Sync),
    pub unsuppress_follow_recommendation: &'a (dyn Fn() -> AppResult<()> + Send + Sync),
    pub approve_user: &'a (dyn Fn(&AccountRow) -> AppResult<()> + Send + Sync),
    pub reject_user: &'a (dyn Fn(&AccountRow) -> AppResult<()> + Send + Sync),
    pub suspend_account: &'a (dyn Fn(&AccountRow) -> AppResult<()> + Send + Sync),
    pub update_report: &'a (dyn Fn(i64) -> AppResult<()> + Send + Sync),
}

pub struct Services<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub config: &'a crate::config::MastodonConfig,
    pub renderer: &'a crate::app::lib::inline_renderer::Renderer,
}

pub async fn save(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    authorizer: &Authorizer<'_>,
) -> AppResult<()> {
    let Some(action) = batch.action.as_deref() else {
        return Ok(());
    };
    let ids = batch.target_ids();

    match action {
        "follow" => follow(services, batch, &ids).await,
        "unfollow" => unfollow(services, batch, &ids).await,
        "remove_from_followers" => remove_from_followers(services, batch, &ids).await,
        "remove_domains_from_followers" => {
            remove_domains_from_followers(services, batch, &ids).await
        }
        "approve" => approve(services, batch, &ids, authorizer).await,
        "reject" => reject(services, batch, &ids, authorizer).await,
        "suppress_follow_recommendation" => {
            (authorizer.suppress_follow_recommendation)()?;
            for account in targets(services, &ids).await? {
                crate::models::follow_recommendation_suppression::FollowRecommendationSuppression::create(
                    services.pool,
                    account.id,
                )
                .await?;
            }
            Ok(())
        }
        "unsuppress_follow_recommendation" => {
            (authorizer.unsuppress_follow_recommendation)()?;
            sqlx::query(
                "DELETE FROM follow_recommendation_suppressions WHERE account_id = ANY($1)",
            )
            .bind(&batch.account_ids)
            .execute(services.pool)
            .await?;
            Ok(())
        }
        "suspend" => suspend(services, batch, &ids, authorizer).await,
        _ => Ok(()),
    }
}

async fn current_account(services: &Services<'_>, batch: &AccountBatch) -> AppResult<AccountRow> {
    let id = batch.current_account_id.ok_or(AppError::NotFound)?;
    crate::models::account::find(services.pool, id).await
}

async fn targets(services: &Services<'_>, ids: &[i64]) -> AppResult<Vec<AccountRow>> {
    crate::models::account::find_by_ids(services.pool, ids).await
}

async fn follow(services: &mut Services<'_>, batch: &AccountBatch, ids: &[i64]) -> AppResult<()> {
    let source = current_account(services, batch).await?;
    let rows = targets(services, ids).await?;
    let mut first_error: Option<AppError> = None;

    for target in rows {
        let renderer = services.renderer;
        let source_ref = &source;
        let target_ref = &target;
        let outcome = crate::app::services::follow_service::call(
            services.pool,
            services.redis,
            services.config,
            source_ref,
            Some(target_ref),
            &crate::app::services::follow_service::Options::default(),
            &|request| {
                crate::app::serializers::ap_serializer::render(
                    &crate::app::serializers::ap_serializer::follow(
                        &renderer.ctx,
                        &crate::app::serializers::ap_serializer::Relation {
                            uri: request.uri.clone(),
                            id: request.id,
                            account: crate::app::lib::inline_renderer::account_ref(source_ref),
                            target_account: crate::app::lib::inline_renderer::account_ref(
                                target_ref,
                            ),
                        },
                    ),
                )
                .to_string()
            },
        )
        .await;

        if let Err(error) = outcome {
            match error {
                AppError::NotPermitted | AppError::Forbidden(_) | AppError::NotFound => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
                other => return Err(other),
            }
        }
    }

    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

async fn unfollow(services: &mut Services<'_>, batch: &AccountBatch, ids: &[i64]) -> AppResult<()> {
    let source = current_account(services, batch).await?;
    let rows = targets(services, ids).await?;

    for target in rows {
        let renderer = services.renderer;
        let source_ref = &source;
        let target_ref = &target;
        crate::app::services::unfollow_service::call(
            services.pool,
            services.redis,
            source_ref,
            target_ref,
            false,
            |follow_id| {
                relation_payload(
                    renderer,
                    source_ref,
                    target_ref,
                    follow_id,
                    crate::app::serializers::ap_serializer::undo_follow,
                )
            },
            |request_id| {
                relation_payload(
                    renderer,
                    target_ref,
                    source_ref,
                    request_id,
                    crate::app::serializers::ap_serializer::reject_follow,
                )
            },
        )
        .await?;
    }
    Ok(())
}

fn relation_payload(
    renderer: &crate::app::lib::inline_renderer::Renderer,
    account: &AccountRow,
    target_account: &AccountRow,
    id: i64,
    build: impl Fn(
        &crate::app::serializers::ap_serializer::Ctx,
        &crate::app::serializers::ap_serializer::Relation,
    ) -> crate::app::serializers::ap_serializer::Doc,
) -> String {
    crate::app::serializers::ap_serializer::render(&build(
        &renderer.ctx,
        &crate::app::serializers::ap_serializer::Relation {
            uri: None,
            id,
            account: crate::app::lib::inline_renderer::account_ref(account),
            target_account: crate::app::lib::inline_renderer::account_ref(target_account),
        },
    ))
    .to_string()
}

async fn remove_from_followers(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    ids: &[i64],
) -> AppResult<()> {
    let source = current_account(services, batch).await?;
    let context = services.renderer.ctx.clone();
    crate::app::services::remove_from_followers_service::call(
        services.pool,
        services.redis,
        &source,
        ids,
        &context,
    )
    .await
}

async fn remove_domains_from_followers(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    ids: &[i64],
) -> AppResult<()> {
    let source = current_account(services, batch).await?;
    let domains: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT domain FROM accounts WHERE id = ANY($1) AND domain IS NOT NULL",
    )
    .bind(ids)
    .fetch_all(services.pool)
    .await?;
    let context = services.renderer.ctx.clone();
    crate::app::services::remove_domains_from_followers_service::call(
        services.pool,
        services.redis,
        &source,
        &domains,
        &context,
    )
    .await
}

async fn user_for(services: &Services<'_>, account_id: i64) -> AppResult<Option<(i64, String)>> {
    Ok(sqlx::query_as::<_, (i64, String)>(
        "SELECT users.id, accounts.username FROM users \
         JOIN accounts ON accounts.id = users.account_id WHERE users.account_id = $1",
    )
    .bind(account_id)
    .fetch_optional(services.pool)
    .await?)
}

async fn approve(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    ids: &[i64],
    authorizer: &Authorizer<'_>,
) -> AppResult<()> {
    let acting = batch.current_account_id.ok_or(AppError::NotFound)?;
    for account in targets(services, ids).await? {
        (authorizer.approve_user)(&account)?;
        let Some((user_id, username)) = user_for(services, account.id).await? else {
            continue;
        };
        log(
            services.pool,
            acting,
            "approve",
            user_id,
            &username,
            account.id,
        )
        .await?;
        let mut user = crate::models::user::PersistedUser::find(services.pool, user_id).await?;
        user.approve(services.pool, services.redis, chrono::Utc::now())
            .await?;
    }
    Ok(())
}

async fn reject(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    ids: &[i64],
    authorizer: &Authorizer<'_>,
) -> AppResult<()> {
    for account in targets(services, ids).await? {
        (authorizer.reject_user)(&account)?;
        reject_account(services, batch, account).await?;
    }
    Ok(())
}

async fn reject_account(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    mut account: AccountRow,
) -> AppResult<()> {
    let acting = batch.current_account_id.ok_or(AppError::NotFound)?;
    let Some((user_id, username)) = user_for(services, account.id).await? else {
        return Ok(());
    };
    log(
        services.pool,
        acting,
        "reject",
        user_id,
        &username,
        account.id,
    )
    .await?;
    account
        .suspend(
            services.pool,
            services.redis,
            chrono::Utc::now().naive_utc(),
            crate::models::account::SuspensionOrigin::Local,
            false,
        )
        .await?;
    crate::app::workers::perform_async(
        services.redis,
        crate::app::workers::account_deletion(),
        vec![json!(account.id), json!({ "reserve_username": false })],
    )
    .await?;
    Ok(())
}

async fn suspend(
    services: &mut Services<'_>,
    batch: &AccountBatch,
    ids: &[i64],
    authorizer: &Authorizer<'_>,
) -> AppResult<()> {
    let acting = batch.current_account_id.ok_or(AppError::NotFound)?;
    for mut account in targets(services, ids).await? {
        let pending: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE account_id = $1 AND approved = FALSE)",
        )
        .bind(account.id)
        .fetch_one(services.pool)
        .await?;

        if pending {
            (authorizer.reject_user)(&account)?;
            reject_account(services, batch, account).await?;
            continue;
        }

        (authorizer.suspend_account)(&account)?;
        log_account(services.pool, acting, "suspend", &account).await?;
        account
            .suspend(
                services.pool,
                services.redis,
                chrono::Utc::now().naive_utc(),
                crate::models::account::SuspensionOrigin::Local,
                false,
            )
            .await?;
        crate::models::account_warning::AccountWarning::create(
            services.pool,
            Some(acting),
            account.id,
            crate::models::account_warning::Action::Suspend,
            None,
            &[],
            None,
            true,
        )
        .await?;
        crate::app::workers::perform_async(
            services.redis,
            crate::app::workers::admin_suspension(),
            vec![json!(account.id)],
        )
        .await?;

        let report_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM reports WHERE target_account_id = $1 AND action_taken_at IS NULL \
             ORDER BY id ASC",
        )
        .bind(account.id)
        .fetch_all(services.pool)
        .await?;
        for report_id in report_ids {
            if (authorizer.update_report)(report_id).is_err() {
                continue;
            }
            let report = crate::models::report::Report::find(services.pool, report_id).await?;
            log_report(services.pool, acting, report_id, &report).await?;
            report.resolve(services.pool, acting).await?;
        }
    }
    Ok(())
}

async fn log(
    pool: &PgPool,
    acting: i64,
    action: &str,
    user_id: i64,
    username: &str,
    account_id: i64,
) -> AppResult<()> {
    ActionLog::create(
        pool,
        NewActionLog {
            account_id: acting,
            action: action.to_owned(),
            target: LogTarget {
                target_type: Some("User".to_owned()),
                target_id: Some(user_id),
                human_identifier: Some(username.to_owned()),
                route_param: Some(account_id.to_string()),
                permalink: None,
            },
        },
    )
    .await?;
    Ok(())
}

async fn log_account(
    pool: &PgPool,
    acting: i64,
    action: &str,
    account: &AccountRow,
) -> AppResult<()> {
    ActionLog::create(
        pool,
        NewActionLog {
            account_id: acting,
            action: action.to_owned(),
            target: LogTarget {
                target_type: Some("Account".to_owned()),
                target_id: Some(account.id),
                human_identifier: Some(account.acct()),
                route_param: None,
                permalink: None,
            },
        },
    )
    .await?;
    Ok(())
}

async fn log_report(
    pool: &PgPool,
    acting: i64,
    report_id: i64,
    report: &crate::models::report::Report,
) -> AppResult<()> {
    ActionLog::create(
        pool,
        NewActionLog {
            account_id: acting,
            action: "resolve".to_owned(),
            target: LogTarget {
                target_type: Some("Report".to_owned()),
                target_id: Some(report_id),
                human_identifier: Some(report.id.to_string()),
                route_param: None,
                permalink: None,
            },
        },
    )
    .await?;
    Ok(())
}
