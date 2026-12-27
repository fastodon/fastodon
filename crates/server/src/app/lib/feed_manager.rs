use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};

use crate::error::AppResult;

pub const MAX_ITEMS: isize = 800;
pub const REBLOG_FALLOFF: usize = 80;

pub fn key(timeline_type: &str, id: i64, subtype: Option<&str>) -> String {
    match subtype {
        Some(subtype) => format!("feed:{timeline_type}:{id}:{subtype}"),
        None => format!("feed:{timeline_type}:{id}"),
    }
}

pub async fn timeline_size(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    id: i64,
) -> AppResult<usize> {
    Ok(redis.zcard(key(timeline_type, id, None)).await?)
}

#[derive(Debug, Clone)]
pub struct ReblogFacts {
    pub account_id: i64,
    pub account_domain: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FeedStatus {
    pub id: i64,
    pub account_id: i64,
    pub account_domain: Option<String>,
    pub reply: bool,
    pub in_reply_to_id: Option<i64>,
    pub in_reply_to_account_id: Option<i64>,
    pub is_reblog: bool,
    pub reblog: Option<ReblogFacts>,
    pub reblog_of_id: Option<i64>,
    pub language: Option<String>,
}

impl FeedStatus {
    fn language_present(&self) -> Option<&str> {
        self.language.as_deref().filter(|lang| !lang.is_empty())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Crutches {
    pub active_mentions: HashMap<i64, Vec<i64>>,
    pub following: HashSet<i64>,
    pub languages: HashMap<i64, Vec<String>>,
    pub hiding_reblogs: HashSet<i64>,
    pub blocking: HashSet<i64>,
    pub muting: HashSet<i64>,
    pub domain_blocking: HashSet<String>,
    pub blocked_by: HashSet<i64>,
    pub exclusive_list_users: HashSet<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct ListCrutch {
    pub id: i64,
    pub show_followed: bool,
    pub show_list: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Feed {
    pub owner_account_id: i64,
    pub list: Option<ListCrutch>,
}

impl Feed {
    fn timeline_type(self) -> &'static str {
        if self.list.is_some() {
            "list"
        } else {
            "home"
        }
    }

    fn timeline_id(self) -> i64 {
        self.list.map_or(self.owner_account_id, |list| list.id)
    }
}

impl Crutches {
    fn active_mentions(&self, status_id: Option<i64>) -> &[i64] {
        status_id
            .and_then(|id| self.active_mentions.get(&id))
            .map_or(&[][..], Vec::as_slice)
    }

    fn blocking_or_muting(&self, account_id: i64) -> bool {
        self.blocking.contains(&account_id) || self.muting.contains(&account_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeFilter {
    Keep,
    SkipHome,
    Filter,
}

#[derive(Debug, Clone, Copy)]
pub enum Timeline {
    Home { account_id: i64 },
    List(ListCrutch),
    Mentions { account_id: i64 },
    Tags { account_id: i64 },
}

pub async fn filter(
    pool: &PgPool,
    timeline: Timeline,
    status: &FeedStatus,
) -> AppResult<HomeFilter> {
    match timeline {
        Timeline::Home { account_id } => {
            let crutches =
                build_crutches(pool, account_id, std::slice::from_ref(status), None).await?;
            Ok(filter_from_home(status, account_id, &crutches, false))
        }
        Timeline::List(list) => {
            if filter_from_list(
                pool,
                status,
                list.id,
                list_account_id(pool, list.id).await?,
                list.show_followed,
                list.show_list,
            )
            .await?
            {
                return Ok(HomeFilter::Filter);
            }
            let account_id = list_account_id(pool, list.id).await?;
            let crutches =
                build_crutches(pool, account_id, std::slice::from_ref(status), Some(list)).await?;
            Ok(filter_from_home(status, account_id, &crutches, true))
        }
        Timeline::Mentions { account_id } => Ok(
            if filter_from_mentions(pool, status.id, account_id).await? {
                HomeFilter::Filter
            } else {
                HomeFilter::Keep
            },
        ),
        Timeline::Tags { account_id } => {
            let crutches =
                build_crutches(pool, account_id, std::slice::from_ref(status), None).await?;
            Ok(if filter_from_tags(status, account_id, &crutches) {
                HomeFilter::Filter
            } else {
                HomeFilter::Keep
            })
        }
    }
}

pub async fn is_filtered(
    pool: &PgPool,
    timeline: Timeline,
    status: &FeedStatus,
) -> AppResult<bool> {
    Ok(filter(pool, timeline, status).await? != HomeFilter::Keep)
}

async fn list_account_id(pool: &PgPool, list_id: i64) -> AppResult<i64> {
    Ok(
        sqlx::query_scalar::<_, i64>("SELECT account_id FROM lists WHERE id = $1")
            .bind(list_id)
            .fetch_one(pool)
            .await?,
    )
}

pub fn filter_from_home(
    status: &FeedStatus,
    receiver_id: i64,
    crutches: &Crutches,
    is_list_timeline: bool,
) -> HomeFilter {
    if receiver_id == status.account_id {
        return HomeFilter::Keep;
    }

    if status.reply && (status.in_reply_to_id.is_none() || status.in_reply_to_account_id.is_none())
    {
        return HomeFilter::Filter;
    }

    if !is_list_timeline && crutches.exclusive_list_users.contains(&status.account_id) {
        return HomeFilter::SkipHome;
    }

    if let (Some(langs), Some(lang)) = (
        crutches.languages.get(&status.account_id),
        status.language_present(),
    ) {
        if !langs.is_empty() && !langs.iter().any(|l| l == lang) {
            return HomeFilter::Filter;
        }
    }

    if status.is_reblog && status.reblog.is_none() {
        return HomeFilter::Filter;
    }

    let mut check_for_blocks: Vec<i64> = crutches.active_mentions(Some(status.id)).to_vec();
    check_for_blocks.push(status.account_id);
    if let Some(reblog) = &status.reblog {
        check_for_blocks.push(reblog.account_id);
        check_for_blocks.extend_from_slice(crutches.active_mentions(status.reblog_of_id));
    }
    if check_for_blocks
        .iter()
        .any(|id| crutches.blocking_or_muting(*id))
    {
        return HomeFilter::Filter;
    }
    if crutches.blocked_by.contains(&status.account_id) {
        return HomeFilter::Filter;
    }

    let should_filter = if let (true, Some(irta)) = (status.reply, status.in_reply_to_account_id) {
        !crutches.following.contains(&irta) && receiver_id != irta && status.account_id != irta
    } else if let Some(reblog) = &status.reblog {
        crutches.hiding_reblogs.contains(&status.account_id)
            || crutches.blocked_by.contains(&reblog.account_id)
            || reblog
                .account_domain
                .as_ref()
                .is_some_and(|d| crutches.domain_blocking.contains(d))
    } else {
        false
    };

    if should_filter {
        HomeFilter::Filter
    } else {
        HomeFilter::Keep
    }
}

pub fn filter_from_tags(status: &FeedStatus, receiver_id: i64, crutches: &Crutches) -> bool {
    if receiver_id == status.account_id {
        return true;
    }

    let mut targets: Vec<i64> = crutches.active_mentions(Some(status.id)).to_vec();
    targets.push(status.account_id);
    if targets.iter().any(|id| crutches.blocking_or_muting(*id)) {
        return true;
    }

    if crutches.blocked_by.contains(&status.account_id) {
        return true;
    }

    status
        .account_domain
        .as_ref()
        .is_some_and(|d| crutches.domain_blocking.contains(d))
}

pub async fn add_to_feed(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    account_id: i64,
    status_id: i64,
    reblog_of_id: Option<i64>,
    aggregate_reblogs: Option<bool>,
) -> AppResult<bool> {
    let timeline_key = key(timeline_type, account_id, None);
    let reblog_key = key(timeline_type, account_id, Some("reblogs"));
    if let Some(original_id) = reblog_of_id.filter(|_| aggregate_reblogs.unwrap_or(true)) {
        let rank: Option<usize> = redis.zrevrank(&timeline_key, original_id).await?;
        if rank.is_some_and(|rank| rank < REBLOG_FALLOFF) {
            return Ok(false);
        }
        let added: i64 = redis::cmd("ZADD")
            .arg(&reblog_key)
            .arg("NX")
            .arg(status_id)
            .arg(original_id)
            .query_async(redis)
            .await?;
        if added != 0 {
            let _: usize = redis.zadd(&timeline_key, status_id, status_id).await?;
        } else {
            let _: usize = redis
                .sadd(
                    key(
                        timeline_type,
                        account_id,
                        Some(&format!("reblogs:{original_id}")),
                    ),
                    status_id,
                )
                .await?;
            return Ok(false);
        }
    } else {
        let existing: Option<i64> = redis.zscore(&reblog_key, status_id).await?;
        if existing.is_some() {
            return Ok(false);
        }
        let _: usize = redis.zadd(&timeline_key, status_id, status_id).await?;
    }
    Ok(true)
}

pub async fn remove_from_feed(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    account_id: i64,
    status_id: i64,
    reblog_of_id: Option<i64>,
    aggregate_reblogs: Option<bool>,
) -> AppResult<bool> {
    let timeline_key = key(timeline_type, account_id, None);
    let reblog_key = key(timeline_type, account_id, Some("reblogs"));
    if let Some(original_id) = reblog_of_id.filter(|_| aggregate_reblogs.unwrap_or(true)) {
        let rank: Option<usize> = redis.zrevrank(&timeline_key, status_id).await?;
        if rank.is_none() {
            return Ok(false);
        }
        let set_key = key(
            timeline_type,
            account_id,
            Some(&format!("reblogs:{original_id}")),
        );
        let _: usize = redis.srem(&set_key, status_id).await?;
        let _: usize = redis.zrem(&reblog_key, original_id).await?;
        let others: Vec<i64> = redis.smembers(&set_key).await?;
        if let Some(other) = others.into_iter().min() {
            let _: usize = redis.zadd(&timeline_key, other, other).await?;
            let _: usize = redis.zadd(&reblog_key, original_id, other).await?;
        }
    } else {
        let _: usize = redis
            .del(key(
                timeline_type,
                account_id,
                Some(&format!("reblogs:{status_id}")),
            ))
            .await?;
        let _: usize = redis.zrem(&reblog_key, status_id).await?;
    }
    Ok(redis.zrem(&timeline_key, status_id).await?)
}

pub async fn trim(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    timeline_id: i64,
) -> AppResult<()> {
    let timeline_key = key(timeline_type, timeline_id, None);
    let reblog_key = key(timeline_type, timeline_id, Some("reblogs"));
    let _: usize = redis
        .zremrangebyrank(&timeline_key, 0, -(MAX_ITEMS + 1))
        .await?;
    let falloff: Vec<(i64, i64)> = redis
        .zrevrange_withscores(
            &timeline_key,
            REBLOG_FALLOFF as isize,
            REBLOG_FALLOFF as isize,
        )
        .await?;
    let Some((_, score)) = falloff.first() else {
        return Ok(());
    };
    let originals: Vec<i64> = redis.zrangebyscore(&reblog_key, 0, *score).await?;
    for original_id in originals {
        let _: usize = redis.zrem(&reblog_key, original_id).await?;
        let _: usize = redis
            .del(key(
                timeline_type,
                timeline_id,
                Some(&format!("reblogs:{original_id}")),
            ))
            .await?;
    }
    Ok(())
}

pub async fn clean_feeds(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    ids: &[i64],
) -> AppResult<()> {
    let mut extra_keys = Vec::new();
    for id in ids {
        let reblog_key = key(timeline_type, *id, Some("reblogs"));
        let originals: Vec<i64> = redis.zrange(&reblog_key, 0, -1).await?;
        extra_keys.extend(
            originals
                .into_iter()
                .map(|original| key(timeline_type, *id, Some(&format!("reblogs:{original}")))),
        );
        let _: usize = redis
            .del((key(timeline_type, *id, None), reblog_key))
            .await?;
    }
    if !extra_keys.is_empty() {
        let _: usize = redis.del(extra_keys).await?;
    }
    Ok(())
}

pub async fn filter_from_mentions(
    pool: &PgPool,
    status_id: i64,
    receiver_id: i64,
) -> AppResult<bool> {
    let (author_id, reply, in_reply_to_account_id): (i64, bool, Option<i64>) =
        sqlx::query_as("SELECT account_id,reply,in_reply_to_account_id FROM statuses WHERE id=$1")
            .bind(status_id)
            .fetch_one(pool)
            .await?;
    if receiver_id == author_id {
        return Ok(true);
    }
    let mut account_ids: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM mentions WHERE status_id=$1 AND silent=FALSE")
            .bind(status_id)
            .fetch_all(pool)
            .await?;
    if reply {
        if let Some(id) = in_reply_to_account_id {
            account_ids.push(id);
        }
    }
    blocks_or_mutes(pool, receiver_id, &account_ids, false).await
}

pub async fn filter_from_list(
    pool: &PgPool,
    status: &FeedStatus,
    list_id: i64,
    list_account_id: i64,
    show_followed: bool,
    show_list: bool,
) -> AppResult<bool> {
    if status.reply && status.in_reply_to_account_id != Some(status.account_id) {
        let Some(reply_account_id) = status.in_reply_to_account_id else {
            return Ok(true);
        };
        if reply_account_id != list_account_id && !show_followed {
            if !show_list {
                return Ok(true);
            }
            let listed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM list_accounts WHERE list_id=$1 AND account_id=$2)",
            )
            .bind(list_id)
            .bind(reply_account_id)
            .fetch_one(pool)
            .await?;
            return Ok(!listed);
        }
    }
    Ok(false)
}

async fn blocks_or_mutes(
    pool: &PgPool,
    receiver_id: i64,
    account_ids: &[i64],
    home: bool,
) -> AppResult<bool> {
    if account_ids.is_empty() {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE account_id=$1 AND target_account_id=ANY($2)) \
         OR EXISTS(SELECT 1 FROM mutes WHERE account_id=$1 AND target_account_id=ANY($2) \
           AND ($3 OR hide_notifications=TRUE))",
    )
    .bind(receiver_id)
    .bind(account_ids)
    .bind(home)
    .fetch_one(pool)
    .await?)
}

pub async fn load_statuses(pool: &PgPool, status_ids: &[i64]) -> AppResult<Vec<FeedStatus>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        account_id: i64,
        account_domain: Option<String>,
        reply: bool,
        in_reply_to_id: Option<i64>,
        in_reply_to_account_id: Option<i64>,
        reblog_of_id: Option<i64>,
        language: Option<String>,
        reblog_account_id: Option<i64>,
        reblog_domain: Option<String>,
    }
    let rows = sqlx::query_as::<_, Row>(
        "SELECT statuses.id,statuses.account_id,accounts.domain AS account_domain,\
         statuses.reply,statuses.in_reply_to_id,statuses.in_reply_to_account_id,\
         statuses.reblog_of_id,statuses.language,\
         originals.account_id AS reblog_account_id,\
         original_accounts.domain AS reblog_domain \
         FROM statuses JOIN accounts ON accounts.id=statuses.account_id \
         LEFT JOIN statuses originals ON originals.id=statuses.reblog_of_id \
                                     AND originals.deleted_at IS NULL \
         LEFT JOIN accounts original_accounts ON original_accounts.id=originals.account_id \
         WHERE statuses.id=ANY($1)",
    )
    .bind(status_ids)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| FeedStatus {
            id: row.id,
            account_id: row.account_id,
            account_domain: row.account_domain,
            reply: row.reply || row.in_reply_to_id.is_some(),
            in_reply_to_id: row.in_reply_to_id,
            in_reply_to_account_id: row.in_reply_to_account_id,
            is_reblog: row.reblog_of_id.is_some(),
            reblog: row.reblog_account_id.map(|account_id| ReblogFacts {
                account_id,
                account_domain: row.reblog_domain,
            }),
            reblog_of_id: row.reblog_of_id,
            language: row.language,
        })
        .collect())
}

pub async fn build_crutches(
    pool: &PgPool,
    receiver_id: i64,
    statuses: &[FeedStatus],
    list: Option<ListCrutch>,
) -> AppResult<Crutches> {
    if statuses.is_empty() {
        return Ok(Crutches::default());
    }
    let status_ids = statuses
        .iter()
        .flat_map(|status| [Some(status.id), status.reblog_of_id])
        .flatten()
        .collect::<Vec<_>>();
    let mention_rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT status_id,account_id FROM mentions \
         WHERE status_id=ANY($1) AND silent=FALSE",
    )
    .bind(&status_ids)
    .fetch_all(pool)
    .await?;
    let mut active_mentions: HashMap<i64, Vec<i64>> = HashMap::new();
    for (status_id, account_id) in mention_rows {
        active_mentions
            .entry(status_id)
            .or_default()
            .push(account_id);
    }
    let mut check_for_blocks = Vec::new();
    for status in statuses {
        check_for_blocks.extend(active_mentions.get(&status.id).cloned().unwrap_or_default());
        check_for_blocks.push(status.account_id);
        if let Some(reblog) = &status.reblog {
            check_for_blocks.push(reblog.account_id);
            if let Some(original_id) = status.reblog_of_id {
                check_for_blocks.extend(
                    active_mentions
                        .get(&original_id)
                        .cloned()
                        .unwrap_or_default(),
                );
            }
        }
    }
    let reply_ids = statuses
        .iter()
        .filter_map(|status| status.in_reply_to_account_id)
        .collect::<Vec<_>>();
    let following: HashSet<i64> = match list {
        None
        | Some(ListCrutch {
            show_followed: true,
            ..
        }) => sqlx::query_scalar(
            "SELECT target_account_id FROM follows \
             WHERE account_id=$1 AND target_account_id=ANY($2)",
        )
        .bind(receiver_id)
        .bind(&reply_ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect(),
        Some(ListCrutch {
            id,
            show_list: true,
            ..
        }) => sqlx::query_scalar(
            "SELECT account_id FROM list_accounts WHERE list_id=$1 AND account_id=ANY($2)",
        )
        .bind(id)
        .bind(&reply_ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect(),
        _ => HashSet::new(),
    };
    let author_ids = statuses
        .iter()
        .map(|status| status.account_id)
        .collect::<Vec<_>>();
    let language_rows: Vec<(i64, Option<Vec<String>>)> = sqlx::query_as(
        "SELECT target_account_id,languages FROM follows \
         WHERE account_id=$1 AND target_account_id=ANY($2)",
    )
    .bind(receiver_id)
    .bind(&author_ids)
    .fetch_all(pool)
    .await?;
    let languages = language_rows
        .into_iter()
        .map(|(id, languages)| (id, languages.unwrap_or_default()))
        .collect();
    let rebloggers = statuses
        .iter()
        .filter(|status| status.is_reblog)
        .map(|status| status.account_id)
        .collect::<Vec<_>>();
    let hiding_reblogs = query_id_set(
        pool,
        "SELECT target_account_id FROM follows \
         WHERE account_id=$1 AND target_account_id=ANY($2) AND show_reblogs=FALSE",
        receiver_id,
        &rebloggers,
    )
    .await?;
    let blocking = query_id_set(
        pool,
        "SELECT target_account_id FROM blocks WHERE account_id=$1 AND target_account_id=ANY($2)",
        receiver_id,
        &check_for_blocks,
    )
    .await?;
    let muting = query_id_set(
        pool,
        "SELECT target_account_id FROM mutes WHERE account_id=$1 AND target_account_id=ANY($2)",
        receiver_id,
        &check_for_blocks,
    )
    .await?;
    let domains = statuses
        .iter()
        .flat_map(|status| {
            [
                status.account_domain.as_deref(),
                status
                    .reblog
                    .as_ref()
                    .and_then(|reblog| reblog.account_domain.as_deref()),
            ]
        })
        .flatten()
        .collect::<Vec<_>>();
    let domain_blocking = sqlx::query_scalar(
        "SELECT domain FROM account_domain_blocks WHERE account_id=$1 AND domain=ANY($2)",
    )
    .bind(receiver_id)
    .bind(&domains)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let possible_blockers = statuses
        .iter()
        .flat_map(|status| {
            [
                Some(status.account_id),
                status.reblog.as_ref().map(|reblog| reblog.account_id),
            ]
        })
        .flatten()
        .collect::<Vec<_>>();
    let blocked_by: HashSet<i64> = sqlx::query_scalar(
        "SELECT account_id FROM blocks WHERE target_account_id=$1 AND account_id=ANY($2)",
    )
    .bind(receiver_id)
    .bind(&possible_blockers)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let exclusive_list_users = if list.is_none() {
        sqlx::query_scalar(
            "SELECT list_accounts.account_id FROM list_accounts \
             JOIN lists ON lists.id=list_accounts.list_id \
             WHERE lists.account_id=$1 AND lists.exclusive=TRUE \
               AND list_accounts.account_id=ANY($2)",
        )
        .bind(receiver_id)
        .bind(&author_ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect()
    } else {
        HashSet::new()
    };
    Ok(Crutches {
        active_mentions,
        following,
        languages,
        hiding_reblogs,
        blocking,
        muting,
        domain_blocking,
        blocked_by,
        exclusive_list_users,
    })
}

async fn query_id_set(
    pool: &PgPool,
    sql: &str,
    receiver_id: i64,
    ids: &[i64],
) -> AppResult<HashSet<i64>> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(receiver_id)
        .bind(ids)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect())
}

async fn signed_in_recently(pool: &PgPool, account_id: i64) -> AppResult<bool> {
    let days = crate::models::user::active_duration_days();
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE account_id=$1 \
         AND current_sign_in_at >= now() - make_interval(days => $2::int))",
    )
    .bind(account_id)
    .bind(days as i32)
    .fetch_one(pool)
    .await?)
}

pub async fn active_account_ids(pool: &PgPool) -> AppResult<Vec<i64>> {
    let days = crate::models::user::active_duration_days();
    Ok(sqlx::query_scalar(
        "SELECT accounts.id FROM accounts JOIN users ON users.account_id=accounts.id \
         WHERE users.current_sign_in_at >= now() - make_interval(days => $1::int) \
         ORDER BY accounts.id ASC",
    )
    .bind(days as i32)
    .fetch_all(pool)
    .await?)
}

pub async fn publish_to_active_home_timelines(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    body: &str,
) -> AppResult<()> {
    // The subscription checks of a chunk in one round trip, then its publishes in another.
    for chunk in active_account_ids(pool).await?.chunks(1000) {
        let mut checks = redis::pipe();
        for account_id in chunk {
            checks.exists(format!("subscribed:timeline:{account_id}"));
        }
        let subscribed: Vec<bool> = checks.query_async(redis).await?;
        let mut publishes = redis::pipe();
        let mut any = false;
        for (account_id, _) in chunk
            .iter()
            .zip(subscribed)
            .filter(|(_, subscribed)| *subscribed)
        {
            publishes
                .publish(format!("timeline:{account_id}"), body)
                .ignore();
            any = true;
        }
        if any {
            publishes.query_async::<()>(redis).await?;
        }
    }
    Ok(())
}

pub async fn merge_into_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    into_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    if !signed_in_recently(pool, into_account_id).await? {
        return Ok(());
    }
    merge_account_feed(
        pool,
        redis,
        Feed {
            owner_account_id: into_account_id,
            list: None,
        },
        from_account_id,
        aggregate_reblogs,
    )
    .await
}

/// The own-post settings of `FeedManager#changed_setting_to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnStatuses {
    Posts,
    Boosts,
    Both,
}

impl OwnStatuses {
    /// The `reblog_of_id` condition of the statuses it covers.
    fn reblog_condition(self) -> &'static str {
        match self {
            Self::Posts => " AND reblog_of_id IS NULL",
            Self::Boosts => " AND reblog_of_id IS NOT NULL",
            Self::Both => "",
        }
    }
}

/// `FeedManager#changed_setting_to`: the own-post settings that now read `display` after
/// reading something else. The current settings are `account.user.settings['display_own_posts']`
/// and `['display_own_boosts']`; the old ones are job arguments, so they may hold any JSON value.
pub fn changed_setting_to(
    display: bool,
    post_setting: Option<bool>,
    reblog_setting: Option<bool>,
    old_post_setting: &serde_json::Value,
    old_reblog_setting: &serde_json::Value,
) -> Option<OwnStatuses> {
    let changed = |current: Option<bool>, old: &serde_json::Value| {
        current == Some(display) && *old != serde_json::Value::Bool(display)
    };
    match (
        changed(post_setting, old_post_setting),
        changed(reblog_setting, old_reblog_setting),
    ) {
        (true, true) => Some(OwnStatuses::Both),
        (true, false) => Some(OwnStatuses::Posts),
        (false, true) => Some(OwnStatuses::Boosts),
        (false, false) => None,
    }
}

/// `FeedManager#merge_into_own_home`: fill a home feed with the owner's statuses or boosts
/// once the matching setting turns on.
pub async fn merge_into_own_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    changes: OwnStatuses,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let timeline_key = key("home", account_id, None);
    let mut minimum = None;
    if redis.zcard::<_, usize>(&timeline_key).await? >= (MAX_ITEMS as usize / 4) {
        let oldest: Vec<(i64, i64)> = redis.zrange_withscores(&timeline_key, 0, 0).await?;
        minimum = oldest.first().map(|(_, score)| *score);
    }
    // `account.statuses` under `default_scope { recent.kept }`.
    // The condition is one of `OwnStatuses`'s constant fragments.
    let rows: Vec<(i64, Option<i64>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, reblog_of_id FROM statuses WHERE account_id = $1 AND deleted_at IS NULL{} \
         AND ($2::bigint IS NULL OR id > $2) ORDER BY id DESC LIMIT $3",
        changes.reblog_condition()
    )))
    .bind(account_id)
    .bind(minimum)
    .bind((MAX_ITEMS / 4) as i64)
    .fetch_all(pool)
    .await?;
    for (id, reblog_of_id) in rows {
        add_to_feed(
            redis,
            "home",
            account_id,
            id,
            reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    trim(redis, "home", account_id).await
}

/// `FeedManager#unmerge_from_own_home`: remove the owner's statuses or boosts from their home
/// feed once the matching setting turns off.
pub async fn unmerge_from_own_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    changes: OwnStatuses,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let timeline_ids: Vec<i64> = redis.zrange(key("home", account_id, None), 0, -1).await?;
    // The condition is one of `OwnStatuses`'s constant fragments.
    let rows: Vec<(i64, Option<i64>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, reblog_of_id FROM statuses WHERE account_id = $1 AND deleted_at IS NULL \
         AND id = ANY($2){}",
        changes.reblog_condition()
    )))
    .bind(account_id)
    .bind(&timeline_ids)
    .fetch_all(pool)
    .await?;
    for (id, reblog_of_id) in rows {
        remove_from_feed(
            redis,
            "home",
            account_id,
            id,
            reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    Ok(())
}

pub async fn merge_into_list(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    from_account_id: i64,
    list: ListCrutch,
    list_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    if !signed_in_recently(pool, list_account_id).await? {
        return Ok(());
    }
    merge_account_feed(
        pool,
        redis,
        Feed {
            owner_account_id: list_account_id,
            list: Some(list),
        },
        from_account_id,
        aggregate_reblogs,
    )
    .await
}

async fn merge_account_feed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    feed: Feed,
    from_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let (timeline_type, timeline_id) = (feed.timeline_type(), feed.timeline_id());
    let Feed {
        owner_account_id: receiver_id,
        list,
    } = feed;
    let timeline_key = key(timeline_type, timeline_id, None);
    let mut minimum = None;
    if redis.zcard::<_, usize>(&timeline_key).await? >= (MAX_ITEMS as usize / 4) {
        let oldest: Vec<(i64, i64)> = redis.zrange_withscores(&timeline_key, 0, 0).await?;
        minimum = oldest.first().map(|(_, score)| *score);
    }
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE account_id=$1 AND deleted_at IS NULL \
         AND visibility=ANY(ARRAY[0,1,2]) AND ($2::bigint IS NULL OR id>$2) \
         ORDER BY id DESC LIMIT 200",
    )
    .bind(from_account_id)
    .bind(minimum)
    .fetch_all(pool)
    .await?;
    let statuses = load_statuses(pool, &ids).await?;
    let crutches = build_crutches(pool, receiver_id, &statuses, list).await?;
    for status in statuses {
        if filter_from_home(&status, receiver_id, &crutches, list.is_some()) != HomeFilter::Keep {
            continue;
        }
        add_to_feed(
            redis,
            timeline_type,
            timeline_id,
            status.id,
            status.reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    trim(redis, timeline_type, timeline_id).await
}

pub async fn unmerge_from_feed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    timeline_type: &str,
    timeline_id: i64,
    from_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let timeline_ids: Vec<i64> = redis
        .zrange(key(timeline_type, timeline_id, None), 0, -1)
        .await?;
    let rows: Vec<(i64, Option<i64>)> =
        // `from_account.statuses` under `default_scope { recent.kept }`.
        sqlx::query_as(
            "SELECT id,reblog_of_id FROM statuses WHERE account_id=$1 AND deleted_at IS NULL \
             AND id=ANY($2)",
        )
            .bind(from_account_id)
            .bind(&timeline_ids)
            .fetch_all(pool)
            .await?;
    for (id, reblog_of_id) in rows {
        remove_from_feed(
            redis,
            timeline_type,
            timeline_id,
            id,
            reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    Ok(())
}

pub async fn clear_from_feed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    timeline_type: &str,
    timeline_id: i64,
    target_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let timeline_ids: Vec<i64> = redis
        .zrange(key(timeline_type, timeline_id, None), 0, -1)
        .await?;
    let rows: Vec<(i64, Option<i64>, i64)> =
        sqlx::query_as("SELECT id,reblog_of_id,account_id FROM statuses WHERE id=ANY($1)")
            .bind(&timeline_ids)
            .fetch_all(pool)
            .await?;
    let candidate_ids = rows
        .iter()
        .flat_map(|(id, reblog, _)| [Some(*id), *reblog])
        .flatten()
        .collect::<Vec<_>>();
    let related: HashSet<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE id=ANY($1) AND account_id=$2 \
         UNION SELECT status_id FROM mentions WHERE status_id=ANY($1) \
           AND account_id=$2 AND silent=FALSE",
    )
    .bind(&candidate_ids)
    .bind(target_account_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    for (id, reblog_of_id, account_id) in rows {
        if account_id == target_account_id
            || related.contains(&id)
            || reblog_of_id.is_some_and(|original| related.contains(&original))
        {
            remove_from_feed(
                redis,
                timeline_type,
                timeline_id,
                id,
                reblog_of_id,
                aggregate_reblogs,
            )
            .await?;
        }
    }
    Ok(())
}

pub async fn populate_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let own_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses WHERE account_id=$1 AND deleted_at IS NULL \
         ORDER BY id DESC LIMIT 400",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    for status in load_statuses(pool, &own_ids).await? {
        add_to_feed(
            redis,
            "home",
            account_id,
            status.id,
            status.reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    let following: Vec<(i64, Option<chrono::NaiveDateTime>)> = sqlx::query_as(
        "SELECT f.target_account_id, s.last_status_at FROM follows f \
         LEFT JOIN account_stats s ON s.account_id = f.target_account_id \
         WHERE f.account_id = $1",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    populate_feed(
        pool,
        redis,
        Feed {
            owner_account_id: account_id,
            list: None,
        },
        following,
        aggregate_reblogs,
    )
    .await
}

/// The loop `populate_home` and `populate_list` share: each account's latest statuses, skipping
/// an account once the feed is full and it has posted nothing newer than the feed's oldest.
async fn populate_feed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    feed: Feed,
    accounts: Vec<(i64, Option<chrono::NaiveDateTime>)>,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let limit = MAX_ITEMS as i64 / 2;
    let (timeline_type, timeline_id) = (feed.timeline_type(), feed.timeline_id());
    let timeline_key = key(timeline_type, timeline_id, None);
    let mut over_limit = false;
    for (target_account_id, last_status_at) in accounts {
        over_limit = over_limit || redis.zcard::<_, i64>(&timeline_key).await? >= limit;
        let mut oldest_home_score = None;
        if over_limit {
            let oldest: Vec<(i64, i64)> = redis.zrange_withscores(&timeline_key, 0, 0).await?;
            let oldest = oldest.first().map_or(0, |(_, score)| *score);
            let last_status_score = crate::support::snowflake::id_at_seconds(
                last_status_at.map_or(0, |at| at.and_utc().timestamp()),
            );
            if last_status_score < oldest {
                continue;
            }
            oldest_home_score = Some(oldest);
        }
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM statuses WHERE account_id = $1 AND deleted_at IS NULL \
             AND visibility = ANY(ARRAY[0,1,2]) AND ($2::bigint IS NULL OR id >= $2) \
             ORDER BY id DESC LIMIT $3",
        )
        .bind(target_account_id)
        .bind(oldest_home_score)
        .bind(limit)
        .fetch_all(pool)
        .await?;
        if ids.is_empty() {
            continue;
        }
        let statuses = load_statuses(pool, &ids).await?;
        let crutches = build_crutches(pool, feed.owner_account_id, &statuses, feed.list).await?;
        for status in statuses {
            if filter_from_home(
                &status,
                feed.owner_account_id,
                &crutches,
                feed.list.is_some(),
            ) != HomeFilter::Keep
            {
                continue;
            }
            add_to_feed(
                redis,
                timeline_type,
                timeline_id,
                status.id,
                status.reblog_of_id,
                aggregate_reblogs,
            )
            .await?;
        }
        trim(redis, timeline_type, timeline_id).await?;
    }
    Ok(())
}

pub async fn populate_list(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    list: ListCrutch,
    list_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    // `list.active_accounts`.
    let accounts: Vec<(i64, Option<chrono::NaiveDateTime>)> = sqlx::query_as(
        "SELECT la.account_id, s.last_status_at FROM list_accounts la \
         LEFT JOIN account_stats s ON s.account_id = la.account_id \
         WHERE la.list_id = $1 AND la.follow_id IS NOT NULL",
    )
    .bind(list.id)
    .fetch_all(pool)
    .await?;
    populate_feed(
        pool,
        redis,
        Feed {
            owner_account_id: list_account_id,
            list: Some(list),
        },
        accounts,
        aggregate_reblogs,
    )
    .await
}

pub async fn push_update_required(
    redis: &mut ConnectionManager,
    timeline: &str,
) -> AppResult<bool> {
    Ok(redis.exists(format!("subscribed:{timeline}")).await?)
}

pub async fn push_to_feed(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    feed: Feed,
    status: &FeedStatus,
    aggregate_reblogs: Option<bool>,
    update: bool,
) -> AppResult<bool> {
    let (timeline_type, timeline_id) = (feed.timeline_type(), feed.timeline_id());
    let Feed {
        owner_account_id,
        list,
    } = feed;
    let status_id = status.id;
    let reblog_of_id = status.reblog_of_id;

    if let Some(list) = list {
        if filter_from_list(
            pool,
            status,
            list.id,
            owner_account_id,
            list.show_followed,
            list.show_list,
        )
        .await?
        {
            return Ok(false);
        }
    }

    if !signed_in_recently(pool, owner_account_id).await? {
        return Ok(false);
    }
    if timeline_type == "home" && owner_account_id == status.account_id {
        let setting = if reblog_of_id.is_some() {
            "display_own_boosts"
        } else {
            "display_own_posts"
        };
        let visible =
            crate::models::user_settings::UserSettings::load_for_account(pool, owner_account_id)
                .await?
                .and_then(|settings| settings.get(setting).ok())
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
        if !visible {
            return Ok(false);
        }
    }
    if !add_to_feed(
        redis,
        timeline_type,
        timeline_id,
        status_id,
        reblog_of_id,
        aggregate_reblogs,
    )
    .await?
    {
        return Ok(false);
    }
    trim(redis, timeline_type, timeline_id).await?;
    let channel = if timeline_type == "list" {
        format!("timeline:list:{timeline_id}")
    } else {
        format!("timeline:{timeline_id}")
    };
    if push_update_required(redis, &channel).await? {
        match crate::app::lib::status_cache_hydrator::hydrate(
            pool,
            redis,
            renderer,
            status_id,
            owner_account_id,
            false,
            chrono::Utc::now(),
        )
        .await
        {
            Ok(payload) => {
                let message = push_update_message(&payload, update);
                let _: usize = redis.publish(channel, message).await?;
            }
            Err(crate::error::AppError::NotFound)
            | Err(crate::error::AppError::Db(sqlx::Error::RowNotFound)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

pub fn push_update_message(payload: &serde_json::Value, update: bool) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": if update { "status.update" } else { "update" },
        "payload": payload,
    }))
}

pub async fn unpush_from_feed(
    redis: &mut ConnectionManager,
    timeline_type: &str,
    timeline_id: i64,
    status_id: i64,
    reblog_of_id: Option<i64>,
    aggregate_reblogs: Option<bool>,
    update: bool,
) -> AppResult<bool> {
    if !remove_from_feed(
        redis,
        timeline_type,
        timeline_id,
        status_id,
        reblog_of_id,
        aggregate_reblogs,
    )
    .await?
    {
        return Ok(false);
    }
    if !update {
        let channel = if timeline_type == "list" {
            format!("timeline:list:{timeline_id}")
        } else {
            format!("timeline:{timeline_id}")
        };
        let message = crate::vendor::active_support_json::encode(&serde_json::json!({
            "event": "delete",
            "payload": status_id.to_string(),
        }));
        let _: usize = redis.publish(channel, message).await?;
    }
    Ok(true)
}

pub async fn clear_from_lists(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account_id: i64,
    target_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let list_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM lists WHERE account_id=$1")
        .bind(account_id)
        .fetch_all(pool)
        .await?;
    for list_id in list_ids {
        clear_from_feed(
            pool,
            redis,
            "list",
            list_id,
            target_account_id,
            aggregate_reblogs,
        )
        .await?;
    }
    Ok(())
}

pub async fn unmerge_tag_from_home(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag_id: i64,
    into_account_id: i64,
    aggregate_reblogs: Option<bool>,
) -> AppResult<()> {
    let timeline_ids: Vec<i64> = redis
        .zrange(key("home", into_account_id, None), 0, -1)
        .await?;
    let rows: Vec<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT statuses.id,statuses.reblog_of_id FROM statuses \
         JOIN statuses_tags ON statuses_tags.status_id=statuses.id \
         WHERE statuses_tags.tag_id=$1 AND statuses.id=ANY($2) \
           AND statuses.account_id<>$3 \
           AND NOT EXISTS(SELECT 1 FROM follows WHERE account_id=$3 \
                          AND target_account_id=statuses.account_id) \
           AND NOT EXISTS(
             SELECT 1 FROM statuses_tags other_tags \
             JOIN tag_follows ON tag_follows.tag_id=other_tags.tag_id \
             WHERE other_tags.status_id=statuses.id \
               AND tag_follows.account_id=$3 AND other_tags.tag_id<>$1)",
    )
    .bind(tag_id)
    .bind(&timeline_ids)
    .bind(into_account_id)
    .fetch_all(pool)
    .await?;
    for (status_id, reblog_of_id) in rows {
        remove_from_feed(
            redis,
            "home",
            into_account_id,
            status_id,
            reblog_of_id,
            aggregate_reblogs,
        )
        .await?;
    }
    Ok(())
}
