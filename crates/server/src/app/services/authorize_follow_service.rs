use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::{self, Ctx, Relation};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::follow_request::FollowRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub skip_follow_request: bool,
    pub follow_request_uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedFollow {
    pub request_id: Option<i64>,
    pub follow_id: Option<i64>,
    pub account_id: i64,
    pub target_account_id: i64,
    pub uri: Option<String>,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target: &AccountRow,
    options: &Options,
    context: &Ctx,
) -> AppResult<AuthorizedFollow> {
    let (request_id, follow_id, uri) = if options.skip_follow_request {
        (None, None, options.follow_request_uri.clone())
    } else {
        let request = FollowRequest::find_by_pair(pool, source.id, target.id)
            .await?
            .ok_or(AppError::NotFound)?;
        let request_id = request.id;
        let uri = request.uri.clone();
        let (follow, deliveries) = request
            .authorize(pool, redis, source.is_local(), Some(&context.routes.base()))
            .await?;
        if let Some((target_account_id, account_id)) = deliveries.merge_home {
            workers::perform_async(
                redis,
                workers::merge(),
                vec![
                    serde_json::json!(target_account_id),
                    serde_json::json!(account_id),
                    serde_json::json!("home"),
                ],
            )
            .await?;
        }
        let args = deliveries
            .merge_lists
            .into_iter()
            .map(|list_id| {
                vec![
                    serde_json::json!(target.id),
                    serde_json::json!(list_id),
                    serde_json::json!("list"),
                ]
            })
            .collect();
        workers::perform_bulk(redis, workers::merge(), args).await?;
        (Some(request_id), Some(follow.id), uri)
    };

    if !source.is_local() && source.is_activitypub() {
        let relation = Relation {
            uri: uri.clone(),
            id: request_id.unwrap_or(0),
            account: crate::app::lib::inline_renderer::account_ref(source),
            target_account: crate::app::lib::inline_renderer::account_ref(target),
        };
        let doc = ap_serializer::accept_follow_with_id(context, &relation, request_id);
        let payload = crate::vendor::active_support_json::encode(&ap_serializer::render(&doc));
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload),
                serde_json::json!(target.id),
                serde_json::json!(source.inbox_url),
            ],
        )
        .await?;
    }

    Ok(AuthorizedFollow {
        request_id,
        follow_id,
        account_id: source.id,
        target_account_id: target.id,
        uri,
    })
}
