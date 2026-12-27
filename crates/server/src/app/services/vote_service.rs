use std::time::Duration;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::poll::{PollChanges, PollRow};
use crate::models::poll_vote::{self, PollVote};

const LOCK_AUTORELEASE: Duration = Duration::from_secs(15 * 60);

const DISTRIBUTE_DELAY: f64 = 3.0 * 60.0;

const FINAL_CHECK_DELAY: i64 = 5 * 60;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    poll: &PollRow,
    choices: &[String],
    ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<Vec<PollVote>> {
    if choices.is_empty() {
        return Ok(Vec::new());
    }

    if !crate::policies::status_policy::poll_vote_db(pool, poll.id, account.id).await? {
        return Err(AppError::NotPermitted);
    }

    let mut parsed = Vec::with_capacity(choices.len());
    for choice in choices {
        match crate::vendor::ruby_coerce::kernel_integer(choice) {
            Ok(value) => parsed.push(i32::try_from(value).unwrap_or(-1)),
            Err(_) => {
                return Err(AppError::Validation(
                    poll_vote::ValidationError::InvalidChoice
                        .message()
                        .to_owned(),
                ));
            }
        }
    }

    let now = chrono::Utc::now().naive_utc();
    let mut locked_redis = redis.clone();
    let lock_name = format!("vote:{}:{}", poll.id, account.id);

    let locked = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &lock_name,
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || async {
            let already_voted: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM poll_votes WHERE poll_id=$1 AND account_id=$2)",
            )
            .bind(poll.id)
            .bind(account.id)
            .fetch_one(pool)
            .await?;
            let votes =
                poll_vote::create_all(pool, &mut redis.clone(), account.id, poll.id, &parsed, now)
                    .await?;
            Ok::<_, AppError>((already_voted, votes))
        },
    )
    .await?;

    let (already_voted, votes) = locked.transpose()?.unwrap_or((true, Vec::new()));

    if !already_voted {
        increment_voters_count(pool, redis, poll.id).await?;
    }

    crate::app::lib::activity_tracker::increment(redis, "activity:interactions").await?;

    let author = crate::models::account::find(pool, poll.account_id).await?;

    if author.is_local() {
        if !poll.hide_totals {
            workers::perform_in(
                redis,
                workers::activitypub_distribute_poll_update(),
                DISTRIBUTE_DELAY,
                vec![serde_json::json!(poll.status_id)],
            )
            .await?;
        }
        return Ok(votes);
    }

    let status = crate::models::status::StatusRow::find(pool, poll.status_id).await?;
    for vote in &votes {
        // `serialize_payload(vote, ActivityPub::VoteSerializer).to_json`.
        let record = crate::app::serializers::ap_serializer::Vote {
            uri: vote.uri.clone(),
            id: vote.id,
            account: crate::app::lib::inline_renderer::account_ref(account),
            choice: vote.choice.to_string(),
            poll_options: poll.options.clone(),
            poll_status: crate::app::lib::inline_renderer::status_ref(&status, &author, None),
            poll_account: crate::app::lib::inline_renderer::account_ref(&author),
        };
        let payload = crate::vendor::active_support_json::encode(
            &crate::app::serializers::ap_serializer::render(
                &crate::app::serializers::ap_serializer::vote(ctx, &record),
            ),
        );
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload),
                serde_json::json!(account.id),
                serde_json::json!(author.inbox_url),
            ],
        )
        .await?;
    }

    if let Some(expires_at) = poll.expires_at {
        workers::perform_in(
            redis,
            workers::poll_expiration_notify(),
            (expires_at.and_utc().timestamp() + FINAL_CHECK_DELAY) as f64,
            vec![serde_json::json!(poll.id)],
        )
        .await?;
    }

    Ok(votes)
}

async fn increment_voters_count(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    poll_id: i64,
) -> AppResult<()> {
    loop {
        let poll = PollRow::find(pool, poll_id).await?;
        let Some(voters_count) = poll.voters_count else {
            return Ok(());
        };

        let outcome = poll
            .update(
                pool,
                redis,
                PollChanges {
                    voters_count: Some(Some(voters_count + 1)),
                    ..PollChanges::default()
                },
            )
            .await;

        // `rescue ActiveRecord::StaleObjectError`: another vote moved the counter; retry.
        if outcome?.is_ok() {
            return Ok(());
        }
    }
}
