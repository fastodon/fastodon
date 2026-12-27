use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_hydrate::relation_payload;
use crate::app::serializers::ap_serializer::{self as ap, Ctx};
use crate::app::services::unblock_service::delivers_to;
use crate::app::services::unmute_service::lists_with_list_account;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undone {
    Follow(i64),
    Request(i64),
    Nothing,
}

pub fn lock_name(follower_id: i64, followee_id: i64) -> String {
    let mut pair = [follower_id, followee_id];
    pair.sort_unstable();
    format!("relationship:{}:{}", pair[0], pair[1])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    RejectToFollower,
    UndoToFollowee,
    None,
}

pub fn direction(follower: &AccountRow, followee: &AccountRow) -> Direction {
    if followee.is_local() && !follower.is_local() && delivers_to(follower) {
        Direction::RejectToFollower
    } else if !followee.is_local() && delivers_to(followee) {
        Direction::UndoToFollowee
    } else {
        Direction::None
    }
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    follower: &AccountRow,
    followee: &AccountRow,
    skip_unmerge: bool,
    ctx: &Ctx,
) -> AppResult<Undone> {
    // `serialize_payload(follow, ...)`: the follow (or request) is the relation, the follower
    // its account.
    let payload = |id, uri: &Option<String>, serializer: fn(&Ctx, &ap::Relation) -> ap::Doc| {
        relation_payload(ctx, follower, followee, id, uri.clone(), serializer)
    };
    if let Some(follow) = Follow::find_by_pair(pool, follower.id, followee.id).await? {
        let list_ids = if skip_unmerge {
            Vec::new()
        } else {
            lists_with_list_account(pool, follower.id, followee.id).await?
        };

        follow.destroy(pool, redis).await?;

        match direction(follower, followee) {
            Direction::RejectToFollower => {
                workers::perform_async(
                    redis,
                    workers::activitypub_delivery(),
                    vec![
                        serde_json::json!(payload(follow.id, &follow.uri, ap::reject_follow)),
                        serde_json::json!(follow.target_account_id),
                        serde_json::json!(follower.inbox_url),
                    ],
                )
                .await?;
            }
            Direction::UndoToFollowee => {
                workers::perform_async(
                    redis,
                    workers::activitypub_delivery(),
                    vec![
                        serde_json::json!(payload(follow.id, &follow.uri, ap::undo_follow)),
                        serde_json::json!(follow.account_id),
                        serde_json::json!(followee.inbox_url),
                    ],
                )
                .await?;
            }
            Direction::None => {}
        }

        if !skip_unmerge {
            workers::perform_async(
                redis,
                workers::unmerge(),
                vec![
                    serde_json::json!(followee.id),
                    serde_json::json!(follower.id),
                    serde_json::json!("home"),
                ],
            )
            .await?;
            for list_id in list_ids {
                workers::perform_async(
                    redis,
                    workers::unmerge(),
                    vec![
                        serde_json::json!(followee.id),
                        serde_json::json!(list_id),
                        serde_json::json!("list"),
                    ],
                )
                .await?;
            }
        }

        return Ok(Undone::Follow(follow.id));
    }

    let Some(follow_request) = FollowRequest::find_by_pair(pool, follower.id, followee.id).await?
    else {
        return Ok(Undone::Nothing);
    };

    follow_request.destroy(pool, redis).await?;

    if !followee.is_local() {
        workers::perform_async(
            redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload(
                    follow_request.id,
                    &follow_request.uri,
                    ap::undo_follow
                )),
                serde_json::json!(follow_request.account_id),
                serde_json::json!(followee.inbox_url),
            ],
        )
        .await?;
    }

    Ok(Undone::Request(follow_request.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(local: bool, activitypub: bool) -> AccountRow {
        let mut row = AccountRow::blank();
        row.domain = if local {
            None
        } else {
            Some("remote.example".to_owned())
        };
        row.protocol = if activitypub {
            crate::models::account::PROTOCOL_ACTIVITYPUB
        } else {
            crate::models::account::PROTOCOL_OSTATUS
        };
        row
    }

    #[test]
    fn the_lock_name_is_order_independent() {
        assert_eq!(lock_name(7, 3), "relationship:3:7");
        assert_eq!(lock_name(3, 7), lock_name(7, 3));
    }

    #[test]
    fn a_remote_follower_of_a_local_account_is_rejected_not_undone() {
        assert_eq!(
            direction(&account(false, true), &account(true, true)),
            Direction::RejectToFollower
        );
        assert_eq!(
            direction(&account(true, true), &account(false, true)),
            Direction::UndoToFollowee
        );
        assert_eq!(
            direction(&account(true, true), &account(true, true)),
            Direction::None,
            "a purely local pair federates nothing"
        );
        assert_eq!(
            direction(&account(false, false), &account(true, true)),
            Direction::None,
            "a non-activitypub remote follower is not rejected"
        );
        assert_eq!(
            direction(&account(true, true), &account(false, false)),
            Direction::None,
            "a non-activitypub remote followee gets no undo"
        );
    }
}
