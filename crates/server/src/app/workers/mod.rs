pub mod account_deletion_worker;
pub mod account_merging_worker;
pub mod account_refresh_worker;
pub mod add_to_public_statuses_index_worker;
pub mod admin_mail_delivery;
pub mod after_account_domain_block_worker;
pub mod after_unallow_domain_worker;
pub mod authorize_follow_worker;
pub mod backup_worker;
pub mod block_worker;
pub mod bootstrap_timeline_worker;
pub mod bulk_import_worker;
pub mod cache_buster_worker;
pub mod delete_mute_worker;
pub mod distribution_worker;
pub mod domain_block_worker;
pub mod domain_clear_media_worker;
pub mod email_distribution_worker;
pub mod feed_insert_worker;
pub mod fetch_reply_worker;
pub mod filtered_notification_cleanup_worker;
pub mod generate_annual_report_worker;
pub mod link_crawl_worker;
pub mod local_notification_worker;
pub mod mail_delivery_job;
pub mod mention_resolve_worker;
pub mod merge_worker;
pub mod move_worker;
pub mod multi_merge_into_own_home_worker;
pub mod mute_worker;
pub mod native_worker;
pub mod poll_expiration_notify_worker;
pub mod post_process_media_worker;
pub mod publish_announcement_reaction_worker;
pub mod publish_scheduled_announcement_worker;
pub mod publish_scheduled_status_worker;
pub mod purge_custom_emoji_worker;
pub mod push_conversation_worker;
pub mod push_update_worker;
pub mod redownload_avatar_worker;
pub mod redownload_media_worker;
pub mod refollow_worker;
pub mod regeneration_worker;
pub mod remote_account_refresh_worker;
pub mod removal_worker;
pub mod remove_featured_tag_worker;
pub mod remove_from_public_statuses_index_worker;
pub mod resolve_account_worker;
pub mod tag_unmerge_worker;
pub mod tagged_collection_resolve_worker;
pub mod thread_resolve_worker;
pub mod trigger_webhook_worker;
pub mod unfavourite_worker;
pub mod unfilter_notifications_worker;
pub mod unfollow_follow_worker;
pub mod unmerge_worker;
pub mod unpublish_announcement_worker;
pub mod update_link_card_attribution_worker;
pub mod user_mail_delivery;
pub mod verify_account_links_worker;
pub mod web_push_notification_worker;
pub mod webhooks;
pub mod worker_data;

pub mod admin {
    pub mod account_deletion_worker;
    pub mod distribute_announcement_notification_worker;
    pub mod distribute_terms_of_service_notification_worker;
    pub mod domain_purge_worker;
    pub mod email_subscriptions_purge_worker;
    pub mod suspension_worker;
    pub mod unsuspension_worker;
}

pub mod concerns {
    pub mod bulk_mailing_concern;
}

pub mod import {
    pub mod row_worker;
}

pub mod fasp {
    pub mod account_search_worker;
    pub mod announce_account_lifecycle_event_worker;
    pub mod announce_trend_worker;
    pub mod backfill_worker;
    pub mod base_worker;
    pub mod follow_recommendation_worker;
}

pub mod scheduler {
    pub mod accounts_statuses_cleanup_scheduler;
    pub mod auto_close_registrations_scheduler;
    pub mod collection_item_cleanup_scheduler;
    pub mod fasp_follow_recommendation_cleanup_scheduler;
    pub mod follow_recommendations_scheduler;
    pub mod indexing_scheduler;
    pub mod instance_refresh_scheduler;
    pub mod ip_cleanup_scheduler;
    pub mod moderation_list_synchronization_scheduler;
    pub mod pending_accounts_notification_scheduler;
    pub mod pghero_scheduler;
    pub mod repair_remote_collections_scheduler;
    pub mod scheduled_statuses_scheduler;
    pub mod self_destruct_scheduler;
    pub mod server_checks_scheduler;
    pub mod software_update_check_scheduler;
    pub mod suspended_user_cleanup_scheduler;
    pub mod trends_refresh_scheduler;
    pub mod trends_review_notifications_scheduler;
    pub mod user_cleanup_scheduler;
    pub mod vacuum_scheduler;
}

pub use worker_data::Value as WorkerOption;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worker {
    pub class: &'static str,
    pub options: &'static [(&'static str, WorkerOption)],
}

impl Worker {
    pub fn queue(self) -> &'static str {
        self.options
            .iter()
            .find_map(|(key, value)| {
                (*key == "queue")
                    .then(|| match value {
                        WorkerOption::String(value) => Some(value.as_ref()),
                        _ => None,
                    })
                    .flatten()
            })
            .unwrap_or("default")
    }

    pub fn lock(self) -> Option<&'static str> {
        self.options.iter().find_map(|(key, value)| {
            (*key == "lock")
                .then(|| match value {
                    WorkerOption::String(value) => Some(value.as_ref()),
                    _ => None,
                })
                .flatten()
        })
    }

    pub fn lock_ttl(self) -> u64 {
        self.options
            .iter()
            .find_map(|(key, value)| {
                (*key == "lock_ttl")
                    .then(|| match value {
                        WorkerOption::Int(value) => u64::try_from(*value).ok(),
                        _ => None,
                    })
                    .flatten()
            })
            .unwrap_or(50 * 24 * 60 * 60)
    }

    /// `lock_args_method`, which `gen_worker_data.rb` records as the number of leading
    /// arguments it keeps.
    pub fn lock_args_prefix(self) -> Option<usize> {
        self.options.iter().find_map(|(key, value)| {
            (*key == "lock_args_method")
                .then(|| match value {
                    WorkerOption::Int(value) => usize::try_from(*value).ok(),
                    _ => None,
                })
                .flatten()
        })
    }
}

pub(crate) fn unique_jobs_enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        !crate::config::RailsEnv::from_env(crate::config::env::process()).is_test()
    });
    *ENABLED
}

pub fn worker(class: &str) -> Option<Worker> {
    worker_data::WORKERS
        .binary_search_by_key(&class, |(name, _)| name)
        .ok()
        .map(|index| {
            let (class, options) = worker_data::WORKERS[index];
            Worker { class, options }
        })
}

fn known(class: &'static str) -> Worker {
    worker(class).unwrap_or_else(|| panic!("{class} is not in the generated worker table"))
}

macro_rules! workers {
    ($($ident:ident => $class:literal),* $(,)?) => {
        $(
            pub fn $ident() -> Worker {
                known($class)
            }
        )*
    };
}

workers! {
    account_deletion => "AccountDeletionWorker",
    account_refresh => "AccountRefreshWorker",
    authorize_follow => "AuthorizeFollowWorker",
    activitypub_account_raw_distribution => "ActivityPub::AccountRawDistributionWorker",
    activitypub_delivery => "ActivityPub::DeliveryWorker",
    activitypub_distribution => "ActivityPub::DistributionWorker",
    activitypub_collection_raw_distribution => "ActivityPub::CollectionRawDistributionWorker",
    activitypub_feature_request => "ActivityPub::FeatureRequestWorker",
    activitypub_quote_refresh => "ActivityPub::QuoteRefreshWorker",
    activitypub_quote_request => "ActivityPub::QuoteRequestWorker",
    activitypub_processing => "ActivityPub::ProcessingWorker",
    activitypub_fetch_all_replies => "ActivityPub::FetchAllRepliesWorker",
    resolve_account => "ResolveAccountWorker",
    add_to_public_statuses_index => "AddToPublicStatusesIndexWorker",
    backup => "BackupWorker",
    bulk_import => "BulkImportWorker",
    block => "BlockWorker",
    bootstrap_timeline => "BootstrapTimelineWorker",
    delete_mute => "DeleteMuteWorker",
    mute => "MuteWorker",
    cache_buster => "CacheBusterWorker",
    distribution => "DistributionWorker",
    activitypub_status_update_distribution => "ActivityPub::StatusUpdateDistributionWorker",
    activitypub_update_distribution => "ActivityPub::UpdateDistributionWorker",
    activitypub_move_distribution => "ActivityPub::MoveDistributionWorker",
    activitypub_migrated_follow_delivery => "ActivityPub::MigratedFollowDeliveryWorker",
    remote_account_refresh => "RemoteAccountRefreshWorker",
    domain_block => "DomainBlockWorker",
    domain_clear_media => "DomainClearMediaWorker",
    email_distribution => "EmailDistributionWorker",
    purge_custom_emoji => "PurgeCustomEmojiWorker",
    move_worker => "MoveWorker",
    poll_expiration_notify => "PollExpirationNotifyWorker",
    post_process_media => "PostProcessMediaWorker",
    redownload_media => "RedownloadMediaWorker",
    activitypub_distribute_poll_update => "ActivityPub::DistributePollUpdateWorker",
    thread_resolve => "ThreadResolveWorker",
    mention_resolve => "MentionResolveWorker",
    tagged_collection_resolve => "TaggedCollectionResolveWorker",
    activitypub_fetch_replies => "ActivityPub::FetchRepliesWorker",
    fetch_reply => "FetchReplyWorker",
    activitypub_followers_synchronization => "ActivityPub::FollowersSynchronizationWorker",
    import_row => "Import::RowWorker",
    after_account_domain_block => "AfterAccountDomainBlockWorker",
    link_crawl => "LinkCrawlWorker",
    activitypub_raw_distribution => "ActivityPub::RawDistributionWorker",
    activitypub_low_priority_delivery => "ActivityPub::LowPriorityDeliveryWorker",
    activitypub_process_featured_item => "ActivityPub::ProcessFeaturedItemWorker",
    activitypub_verify_featured_item => "ActivityPub::VerifyFeaturedItemWorker",
    activitypub_post_upgrade => "ActivityPub::PostUpgradeWorker",
    refollow => "RefollowWorker",
    admin_unsuspension => "Admin::UnsuspensionWorker",
    admin_domain_purge => "Admin::DomainPurgeWorker",
    admin_email_subscriptions_purge => "Admin::EmailSubscriptionsPurgeWorker",
    activitypub_synchronize_featured_collection => "ActivityPub::SynchronizeFeaturedCollectionWorker",
    activitypub_synchronize_featured_tags_collection => "ActivityPub::SynchronizeFeaturedTagsCollectionWorker",
    activitypub_synchronize_featured_collections_collection => "ActivityPub::SynchronizeFeaturedCollectionsCollectionWorker",
    update_account_reach => "UpdateAccountReachWorker",
    update_link_card_attribution => "UpdateLinkCardAttributionWorker",
    verify_account_links => "VerifyAccountLinksWorker",
    account_merging => "AccountMergingWorker",
    redownload_avatar => "RedownloadAvatarWorker",
    redownload_header => "RedownloadHeaderWorker",
    feed_insert => "FeedInsertWorker",
    filtered_notification_cleanup => "FilteredNotificationCleanupWorker",
    generate_annual_report => "GenerateAnnualReportWorker",
    push_update => "PushUpdateWorker",
    fasp_announce_account_lifecycle_event => "Fasp::AnnounceAccountLifecycleEventWorker",
    fasp_account_search => "Fasp::AccountSearchWorker",
    fasp_announce_trend => "Fasp::AnnounceTrendWorker",
    admin_account_deletion => "Admin::AccountDeletionWorker",
    admin_suspension => "Admin::SuspensionWorker",
    after_unallow_domain => "AfterUnallowDomainWorker",
    fasp_backfill => "Fasp::BackfillWorker",
    local_notification => "LocalNotificationWorker",
    merge => "MergeWorker",
    multi_merge_into_own_home => "MultiMergeIntoOwnHomeWorker",
    publish_announcement_reaction => "PublishAnnouncementReactionWorker",
    publish_scheduled_announcement => "PublishScheduledAnnouncementWorker",
    unpublish_announcement => "UnpublishAnnouncementWorker",
    admin_distribute_announcement_notification => "Admin::DistributeAnnouncementNotificationWorker",
    admin_distribute_terms_of_service_notification => "Admin::DistributeTermsOfServiceNotificationWorker",
    publish_scheduled_status => "PublishScheduledStatusWorker",
    push_conversation => "PushConversationWorker",
    regeneration => "RegenerationWorker",
    removal => "RemovalWorker",
    remove_from_public_statuses_index => "RemoveFromPublicStatusesIndexWorker",
    trigger_webhook => "TriggerWebhookWorker",
    unfilter_notifications => "UnfilterNotificationsWorker",
    unfollow_follow => "UnfollowFollowWorker",
    fasp_follow_recommendation => "Fasp::FollowRecommendationWorker",
    tag_unmerge => "TagUnmergeWorker",
    unfavourite => "UnfavouriteWorker",
    unmerge => "UnmergeWorker",
    web_push_notification => "Web::PushNotificationWorker",
    webhooks_delivery => "Webhooks::DeliveryWorker",
    instance_refresh_scheduler => "Scheduler::InstanceRefreshScheduler",
}

pub async fn perform_async(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    args: Vec<Value>,
) -> Result<Option<String>, redis::RedisError> {
    enqueue_at(redis, worker, args, Utc::now()).await
}

pub async fn perform_bulk(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    args: Vec<Vec<Value>>,
) -> Result<Vec<Option<String>>, redis::RedisError> {
    perform_bulk_in_batches(redis, worker, args, 10_000).await
}

/// `perform_bulk` with `batch_size:` argument lists per batch.
pub async fn perform_bulk_in_batches(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    mut args: Vec<Vec<Value>>,
    batch_size: usize,
) -> Result<Vec<Option<String>>, redis::RedisError> {
    let mut results = Vec::with_capacity(args.len());
    while !args.is_empty() {
        let rest = args.split_off(args.len().min(batch_size));
        results.extend(perform_bulk_unlimited(redis, worker, args).await?);
        args = rest;
    }
    Ok(results)
}

/// `perform_bulk` with every argument list in one batch (`batch_size:` past its length).
pub async fn perform_bulk_unlimited(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    args: Vec<Vec<Value>>,
) -> Result<Vec<Option<String>>, redis::RedisError> {
    let now = Utc::now();
    if unique_jobs_enabled() && worker.lock().is_some() {
        let mut results = Vec::with_capacity(args.len());
        for args in args {
            results.push(enqueue_at(redis, worker, args, now).await?);
        }
        return Ok(results);
    }
    let jobs: Vec<crate::app::jobs::Job> = args
        .into_iter()
        .map(|args| crate::app::jobs::build(worker.class, Value::Array(args), now, now))
        .collect();
    let ids: Vec<String> = jobs.iter().map(|job| job.id.clone()).collect();
    crate::support::mastodon::worker_batch_middleware::record_all(redis, &ids).await?;
    let mut queue_redis = crate::config::redis::sidekiq_connection(redis).await?;
    crate::app::jobs::enqueue_bulk(&mut queue_redis, worker.queue(), &jobs)
        .await
        .map_err(enqueue_error)?;
    Ok(ids.into_iter().map(Some).collect())
}

fn enqueue_error(error: crate::app::jobs::Error) -> redis::RedisError {
    match error {
        crate::app::jobs::Error::Redis(error) => error,
        error => redis::RedisError::from((
            redis::ErrorKind::Client,
            "native job serialization failed",
            error.to_string(),
        )),
    }
}

pub async fn perform_in(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    interval_seconds: f64,
    args: Vec<Value>,
) -> Result<Option<String>, redis::RedisError> {
    let now = Utc::now();
    let run_at = if interval_seconds < 1_000_000_000.0 {
        now + Duration::milliseconds((interval_seconds * 1_000.0) as i64)
    } else {
        DateTime::from_timestamp_millis((interval_seconds * 1_000.0) as i64).unwrap_or(now)
    };
    enqueue_at(redis, worker, args, run_at.max(now)).await
}

async fn enqueue_at(
    redis: &mut redis::aio::ConnectionManager,
    worker: Worker,
    args: Vec<Value>,
    run_at: DateTime<Utc>,
) -> Result<Option<String>, redis::RedisError> {
    let now = Utc::now();
    let unique = unique_jobs_enabled() && worker.lock().is_some();
    let job = crate::app::jobs::build(worker.class, Value::Array(args), run_at, now);
    let mut queue_redis = crate::config::redis::sidekiq_connection(redis).await?;
    if unique {
        let schedule_delay = (run_at - now).num_seconds().max(0) as u64;
        if !crate::app::jobs::acquire_unique(
            &mut queue_redis,
            worker.queue(),
            &job,
            worker.lock_ttl().saturating_add(schedule_delay),
        )
        .await?
        {
            return Ok(None);
        }
    }
    crate::support::mastodon::worker_batch_middleware::record(redis, &job.id).await?;
    match crate::app::jobs::enqueue(&mut queue_redis, worker.queue(), &job, now).await {
        Ok(id) => Ok(Some(id)),
        Err(error) => {
            if unique {
                let _ =
                    crate::app::jobs::release_unique(&mut queue_redis, worker.queue(), &job).await;
            }
            Err(enqueue_error(error))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generated_table_is_sorted_and_unique() {
        let names: Vec<&str> = worker_data::WORKERS.iter().map(|(name, _)| *name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            names, sorted,
            "worker_data::WORKERS must be sorted + unique"
        );
    }

    #[test]
    fn every_named_worker_is_in_the_table() {
        for resolve in [
            account_refresh as fn() -> Worker,
            add_to_public_statuses_index,
            bootstrap_timeline,
            cache_buster,
            fasp_announce_account_lifecycle_event,
            fasp_announce_trend,
            admin_suspension,
            fasp_backfill,
            filtered_notification_cleanup,
            local_notification,
            merge,
            publish_announcement_reaction,
            push_conversation,
            regeneration,
            remove_from_public_statuses_index,
            trigger_webhook,
            unfilter_notifications,
            web_push_notification,
            webhooks_delivery,
        ] {
            let worker = resolve();
            assert!(
                !worker.options.is_empty(),
                "{} has no options",
                worker.class
            );
        }
    }

    #[test]
    fn the_queues_and_locks_are_the_measured_ones() {
        let refresh = account_refresh();
        assert_eq!(
            refresh.options,
            &[
                ("retry", WorkerOption::Int(3)),
                (
                    "queue",
                    WorkerOption::String(std::borrow::Cow::Borrowed("pull"))
                ),
                ("dead", WorkerOption::Bool(false)),
                (
                    "lock",
                    WorkerOption::String(std::borrow::Cow::Borrowed("until_executed"))
                ),
                ("lock_ttl", WorkerOption::Int(86_400)),
            ]
        );

        let push = web_push_notification();
        assert_eq!(
            push.options,
            &[
                ("retry", WorkerOption::Int(5)),
                (
                    "queue",
                    WorkerOption::String(std::borrow::Cow::Borrowed("push"))
                ),
            ]
        );

        let webhook = trigger_webhook();
        assert_eq!(
            webhook.options,
            &[
                ("retry", WorkerOption::Bool(true)),
                (
                    "queue",
                    WorkerOption::String(std::borrow::Cow::Borrowed("default"))
                ),
            ]
        );
    }

    #[test]
    fn an_unknown_class_resolves_to_nothing() {
        assert!(worker("NoSuchWorker").is_none());
    }
}

pub mod activitypub {
    pub mod account_raw_distribution_worker;
    pub mod collection_raw_distribution_worker;
    pub mod delivery_worker;
    pub mod distribute_poll_update_worker;
    pub mod distribution_worker;
    pub mod feature_request_worker;
    pub mod fetch_all_replies_worker;
    pub mod fetch_replies_worker;
    pub mod followers_synchronization_worker;
    pub mod migrated_follow_delivery_worker;
    pub mod move_distribution_worker;
    pub mod post_upgrade_worker;
    pub mod process_featured_item_worker;
    pub mod processing_worker;
    pub mod quote_refresh_worker;
    pub mod quote_request_worker;
    pub mod raw_distribution_worker;
    pub mod refetch_and_verify_quote_worker;
    pub mod status_update_distribution_worker;
    pub mod synchronize_featured_collection_worker;
    pub mod synchronize_featured_collections_collection_worker;
    pub mod synchronize_featured_tags_collection_worker;
    pub mod update_distribution_worker;
    pub mod verify_featured_item_worker;
}
