use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::follow_service::{self, Options};
use crate::config::MastodonConfig;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::follow::{self, Follow};

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    target_account_id: i64,
    root_url: Option<&str>,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let target = account::find(pool, target_account_id).await?;
    if !target.is_activitypub() {
        return Ok(());
    }

    let follows = local_followers(pool, target_account_id).await?;
    let follower_ids: Vec<i64> = follows.iter().map(|follow| follow.account_id).collect();
    let followers = account::find_in_order(pool, &follower_ids).await?;
    for (follow, follower) in follows.into_iter().zip(followers) {
        let Some(follower) = follower else {
            continue;
        };

        follower.unfollow(pool, redis, target.id).await?;

        let outcome = follow_service::call(
            pool,
            redis,
            config,
            &follower,
            Some(&target),
            &Options {
                root_url: root_url.map(str::to_owned),
                reblogs: Some(follow.show_reblogs),
                notify: Some(follow.notify),
                languages: follow.languages.clone(),
                bypass_limit: true,
                ..Options::default()
            },
            &|request| {
                crate::app::serializers::ap_hydrate::relation_payload(
                    ap_ctx,
                    &follower,
                    &target,
                    request.id,
                    request.uri.clone(),
                    crate::app::serializers::ap_serializer::follow,
                )
            },
        )
        .await;

        match outcome {
            Ok(_) => {}
            Err(AppError::NotPermitted) | Err(AppError::NotFound) => continue,
            Err(error) => return Err(error),
        }
    }

    Ok(())
}

async fn local_followers(pool: &PgPool, target_account_id: i64) -> AppResult<Vec<Follow>> {
    Ok(sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {columns} FROM follows \
         INNER JOIN accounts ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
         ORDER BY follows.id ASC",
        columns = follow::COLUMNS
            .split(", ")
            .map(|column| format!("follows.{column}"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
    .bind(target_account_id)
    .fetch_all(pool)
    .await?)
}
