use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::AppResult;

pub const COMMENT_SIZE_LIMIT: usize = 1_000;

pub const OBJECT_TYPE: &str = "flag";

async fn trigger_webhooks(
    redis: &mut redis::aio::ConnectionManager,
    id: i64,
    event: &str,
) -> AppResult<()> {
    crate::app::workers::perform_async(
        redis,
        crate::app::workers::trigger_webhook(),
        vec![
            serde_json::Value::String(event.to_owned()),
            serde_json::Value::String(OBJECT_TYPE_CLASS.to_owned()),
            serde_json::Value::from(id),
        ],
    )
    .await?;
    Ok(())
}

pub const OBJECT_TYPE_CLASS: &str = "Report";

pub fn generate_uri_for(root_url: &str) -> String {
    format!("{root_url}{}", crate::vendor::secure_random::uuid())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Other,
    Spam,
    Legal,
    Violation,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::Other,
        Category::Spam,
        Category::Legal,
        Category::Violation,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Category::Other => "other",
            Category::Spam => "spam",
            Category::Legal => "legal",
            Category::Violation => "violation",
        }
    }

    pub fn value(self) -> i64 {
        match self {
            Category::Other => 0,
            Category::Spam => 1_000,
            Category::Legal => 1_500,
            Category::Violation => 2_000,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.name() == name)
    }

    pub fn from_value(value: i64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.value() == value)
    }
}

impl std::fmt::Display for Category {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

pub fn action_taken<T>(action_taken_at: Option<T>) -> bool {
    action_taken_at.is_some()
}

pub fn unresolved<T>(action_taken_at: Option<T>) -> bool {
    !action_taken(action_taken_at)
}

pub fn media_attachments_count(
    statuses: &[(i64, Option<Vec<i64>>)],
    fallback_media_count: i64,
) -> i64 {
    let mut count: i64 = 0;

    for (_id, ordered_ids) in statuses {
        match ordered_ids {
            None => {}
            Some(ids) => count += ids.len() as i64,
        }
    }

    count += fallback_media_count;
    count
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleIdsError {
    MustBeBlank,
    MustReferenceValidRules,
}

pub const MODEL_NAME: &str = "report";

impl crate::app::lib::validation_error_formatter::ToEntry for RuleIdsError {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        use crate::app::lib::validation_error_formatter::Entry;

        match self {
            Self::MustBeBlank => Entry::new(MODEL_NAME, "rule_ids", "present"),
            Self::MustReferenceValidRules => {
                Entry::key(MODEL_NAME, "rule_ids", "reports.errors.invalid_rules")
            }
        }
    }
}

pub fn rule_ids_touched_on_create(category: Category, rule_ids: Option<&[i64]>) -> bool {
    category != Category::Other || rule_ids.is_some()
}

pub fn rule_ids_error(
    category: Category,
    rule_ids: Option<&[i64]>,
    touched: bool,
    matching_rules_count: i64,
) -> Option<RuleIdsError> {
    if !touched {
        return None;
    }

    if category == Category::Violation {
        match rule_ids {
            None => Some(RuleIdsError::MustReferenceValidRules),
            Some(ids) => (matching_rules_count != ids.len() as i64)
                .then_some(RuleIdsError::MustReferenceValidRules),
        }
    } else {
        match rule_ids {
            None => None,
            Some([]) => None,
            Some(_) => Some(RuleIdsError::MustBeBlank),
        }
    }
}

pub fn comment_too_long(comment: &str, is_local: bool) -> bool {
    is_local && comment.chars().count() > COMMENT_SIZE_LIMIT
}

pub fn create_validation_errors(
    category: Category,
    comment: &str,
    is_local: bool,
    rule_ids: Option<&[i64]>,
    matching_rules_count: i64,
) -> Vec<crate::app::lib::validation_error_formatter::Entry> {
    use crate::app::lib::validation_error_formatter::Entry;

    let mut errors = Vec::new();

    if comment_too_long(comment, is_local) {
        errors.push(
            Entry::new(MODEL_NAME, "comment", "too_long").counting(COMMENT_SIZE_LIMIT as i64),
        );
    }

    let touched = rule_ids_touched_on_create(category, rule_ids);
    if let Some(error) = rule_ids_error(category, rule_ids, touched, matching_rules_count) {
        errors.push(error.entry());
    }

    errors
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Report {
    pub id: i64,
    pub account_id: i64,
    pub action_taken_at: Option<NaiveDateTime>,
    pub action_taken_by_account_id: Option<i64>,
    pub application_id: Option<i64>,
    pub assigned_account_id: Option<i64>,
    pub category: i32,
    pub comment: String,
    pub created_at: NaiveDateTime,
    pub forwarded: Option<bool>,
    pub rule_ids: Option<Vec<i64>>,
    pub status_ids: Vec<i64>,
    pub target_account_id: i64,
    pub updated_at: NaiveDateTime,
    pub uri: Option<String>,
}

pub const COLUMNS: &str = "id, account_id, action_taken_at, action_taken_by_account_id, \
     application_id, assigned_account_id, category, comment, created_at, forwarded, \
     rule_ids, status_ids, target_account_id, updated_at, uri";

#[derive(Debug, Clone)]
pub struct NewReport {
    pub account_id: i64,
    pub target_account_id: i64,
    pub application_id: Option<i64>,
    pub category: Category,
    pub comment: String,
    pub is_local: bool,
    pub rule_ids: Option<Vec<i64>>,
    pub status_ids: Vec<i64>,
    pub forwarded: Option<bool>,
    pub uri: Option<String>,
}

impl Report {
    pub fn category(&self) -> Option<Category> {
        Category::from_value(self.category as i64)
    }

    pub fn is_action_taken(&self) -> bool {
        action_taken(self.action_taken_at)
    }

    pub fn is_unresolved(&self) -> bool {
        unresolved(self.action_taken_at)
    }

    pub fn object_type(&self) -> &'static str {
        OBJECT_TYPE
    }

    pub fn to_log_human_identifier(&self) -> i64 {
        self.id
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Report> {
        crate::models::application_record::find(pool, "reports", COLUMNS, id).await
    }

    async fn matching_rules_count(pool: &PgPool, rule_ids: &[i64]) -> AppResult<i64> {
        if rule_ids.is_empty() {
            return Ok(0);
        }
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM rules WHERE id = ANY($1)")
            .bind(rule_ids)
            .fetch_one(pool)
            .await?;
        Ok(count)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        mut new_report: NewReport,
        root_url: &str,
    ) -> AppResult<Report> {
        if new_report.uri.is_none() && new_report.is_local {
            new_report.uri = Some(generate_uri_for(root_url));
        }

        let touched =
            rule_ids_touched_on_create(new_report.category, new_report.rule_ids.as_deref());
        let matching_rules_count = if touched && new_report.category == Category::Violation {
            Self::matching_rules_count(pool, new_report.rule_ids.as_deref().unwrap_or_default())
                .await?
        } else {
            0
        };

        let errors = create_validation_errors(
            new_report.category,
            &new_report.comment,
            new_report.is_local,
            new_report.rule_ids.as_deref(),
            matching_rules_count,
        );
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let row = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO reports \
                (account_id, target_account_id, application_id, category, comment, \
                 rule_ids, status_ids, forwarded, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now(), now()) \
             RETURNING {COLUMNS}"
        )))
        .bind(new_report.account_id)
        .bind(new_report.target_account_id)
        .bind(new_report.application_id)
        .bind(new_report.category.value() as i32)
        .bind(&new_report.comment)
        .bind(&new_report.rule_ids)
        .bind(&new_report.status_ids)
        .bind(new_report.forwarded)
        .bind(&new_report.uri)
        .fetch_one(pool)
        .await?;
        row.trigger_webhooks(redis, "report.created").await?;
        Ok(row)
    }

    async fn trigger_webhooks(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        event: &str,
    ) -> AppResult<()> {
        trigger_webhooks(redis, self.id, event).await
    }

    /// `after_update_commit :trigger_update_webhooks`, for reports saved or touched (a note's
    /// `belongs_to :report, touch: true`) outside the methods above.
    pub async fn updated(
        redis: &mut redis::aio::ConnectionManager,
        report_ids: &[i64],
    ) -> AppResult<()> {
        for &id in report_ids {
            trigger_webhooks(redis, id, "report.updated").await?;
        }
        Ok(())
    }

    pub async fn update_category(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        category: Option<&str>,
        rule_ids: Option<Vec<i64>>,
    ) -> AppResult<Report> {
        let next_category = match category {
            Some(name) => Category::from_name(name).ok_or_else(|| {
                crate::app::lib::validation_error_formatter::error(
                    MODEL_NAME,
                    "category",
                    "inclusion",
                )
            })?,
            None => Category::from_value(i64::from(self.category)).unwrap_or(Category::Other),
        };
        let next_rule_ids = match &rule_ids {
            Some(ids) => Some(ids.clone()),
            None => self.rule_ids.clone(),
        };

        let touched = category.is_some() || rule_ids.is_some();
        let matching_rules_count: i64 = match &next_rule_ids {
            Some(ids) if !ids.is_empty() => {
                sqlx::query_scalar("SELECT COUNT(*) FROM rules WHERE id = ANY($1)")
                    .bind(ids)
                    .fetch_one(pool)
                    .await?
            }
            _ => 0,
        };

        if let Some(error) = rule_ids_error(
            next_category,
            next_rule_ids.as_deref(),
            touched,
            matching_rules_count,
        ) {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }

        let stored_rule_ids = match next_category {
            Category::Violation => next_rule_ids,
            _ => None,
        };

        let report = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "UPDATE reports SET category = $2, rule_ids = $3, updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(next_category.value() as i32)
        .bind(stored_rule_ids)
        .fetch_one(pool)
        .await?;
        report.trigger_webhooks(redis, "report.updated").await?;
        Ok(report)
    }

    pub async fn assign_to_self(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        current_account_id: i64,
    ) -> AppResult<Report> {
        let report = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "UPDATE reports SET assigned_account_id = $2, updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(current_account_id)
        .fetch_one(pool)
        .await?;
        report.trigger_webhooks(redis, "report.updated").await?;
        Ok(report)
    }

    pub async fn unassign(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Report> {
        let report = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "UPDATE reports SET assigned_account_id = NULL, updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        report.trigger_webhooks(redis, "report.updated").await?;
        Ok(report)
    }

    pub async fn resolve(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        acting_account_id: i64,
    ) -> AppResult<Report> {
        let report = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "UPDATE reports SET action_taken_at = now(), action_taken_by_account_id = $2, \
                 updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(acting_account_id)
        .fetch_one(pool)
        .await?;
        report.trigger_webhooks(redis, "report.updated").await?;
        Ok(report)
    }

    pub async fn unresolve(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Report> {
        let report = sqlx::query_as::<_, Report>(sqlx::AssertSqlSafe(format!(
            "UPDATE reports SET action_taken_at = NULL, action_taken_by_account_id = NULL, \
                 updated_at = now() \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .fetch_one(pool)
        .await?;
        report.trigger_webhooks(redis, "report.updated").await?;
        Ok(report)
    }

    pub async fn unresolved_siblings(&self, pool: &PgPool) -> AppResult<bool> {
        let (exists,): (bool,) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM reports \
             WHERE id != $1 AND target_account_id = $2 AND action_taken_at IS NULL)",
        )
        .bind(self.id)
        .bind(self.target_account_id)
        .fetch_one(pool)
        .await?;
        Ok(exists)
    }

    async fn statuses_pluck(
        pool: &PgPool,
        status_ids: &[i64],
    ) -> AppResult<Vec<(i64, Option<Vec<i64>>)>> {
        if status_ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<(i64, Option<Vec<i64>>)> = sqlx::query_as(
            "SELECT id, ordered_media_attachment_ids FROM statuses WHERE id = ANY($1)",
        )
        .bind(status_ids)
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    async fn media_attachment_fallback_count(
        pool: &PgPool,
        statuses_to_query: &[i64],
    ) -> AppResult<i64> {
        if statuses_to_query.is_empty() {
            return Ok(0);
        }
        let (count,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM media_attachments WHERE status_id = ANY($1)")
                .bind(statuses_to_query)
                .fetch_one(pool)
                .await?;
        Ok(count)
    }

    pub async fn media_attachments_count(&self, pool: &PgPool) -> AppResult<i64> {
        let plucked = Self::statuses_pluck(pool, &self.status_ids).await?;

        let statuses_to_query: Vec<i64> = plucked
            .iter()
            .filter(|(_, ordered_ids)| ordered_ids.is_none())
            .map(|(id, _)| *id)
            .collect();
        let fallback = Self::media_attachment_fallback_count(pool, &statuses_to_query).await?;

        Ok(media_attachments_count(&plucked, fallback))
    }
}

/// `log_action(action, target)`: the target's class, id and `to_log_human_identifier`.
impl From<&Report> for crate::models::admin_action_log::LogTarget {
    fn from(record: &Report) -> Self {
        Self::new(
            OBJECT_TYPE_CLASS,
            record.id,
            record.to_log_human_identifier().to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_round_trips_name_and_value() {
        for category in Category::ALL {
            assert_eq!(Category::from_name(category.name()), Some(category));
            assert_eq!(Category::from_value(category.value()), Some(category));
        }
    }

    #[test]
    fn category_rejects_unknown_names_and_values() {
        assert_eq!(Category::from_name("bogus"), None);
        assert_eq!(Category::from_name("Other"), None);
        assert_eq!(Category::from_value(1), None);
        assert_eq!(Category::from_value(-1), None);
    }

    #[test]
    fn object_type_is_flag() {
        assert_eq!(OBJECT_TYPE, "flag");
    }

    #[test]
    fn action_taken_and_unresolved_are_negations_of_presence() {
        assert!(!action_taken(None::<i64>));
        assert!(unresolved(None::<i64>));

        assert!(action_taken(Some(1_753_142_400)));
        assert!(!unresolved(Some(1_753_142_400)));
    }

    #[test]
    fn media_attachments_count_sums_present_ids_and_adds_the_fallback_once() {
        assert_eq!(media_attachments_count(&[], 0), 0);

        assert_eq!(
            media_attachments_count(&[(1, Some(vec![10, 11])), (2, Some(vec![12]))], 0),
            3
        );

        assert_eq!(media_attachments_count(&[(1, None), (2, None)], 5), 5);

        assert_eq!(
            media_attachments_count(&[(1, Some(vec![10, 11, 12])), (2, None), (3, None)], 4),
            7
        );

        assert_eq!(
            media_attachments_count(&[(1, None), (2, None), (3, None)], 1),
            1
        );
    }

    #[test]
    fn touched_on_create_compares_to_the_schema_default() {
        assert!(!rule_ids_touched_on_create(Category::Other, None));
        assert!(rule_ids_touched_on_create(Category::Spam, None));
        assert!(rule_ids_touched_on_create(Category::Other, Some(&[])));
        assert!(!rule_ids_touched_on_create(Category::Other, None));
    }

    #[test]
    fn non_violation_requires_blank_rule_ids() {
        assert_eq!(
            rule_ids_error(Category::Spam, Some(&[1]), true, 0),
            Some(RuleIdsError::MustBeBlank)
        );
        assert_eq!(rule_ids_error(Category::Spam, Some(&[]), true, 0), None);
        assert_eq!(rule_ids_error(Category::Spam, None, true, 0), None);
        assert_eq!(rule_ids_error(Category::Spam, Some(&[1]), false, 0), None);
    }

    #[test]
    fn violation_requires_rule_ids_to_match_real_rules_exactly() {
        assert_eq!(
            rule_ids_error(Category::Violation, None, true, 0),
            Some(RuleIdsError::MustReferenceValidRules)
        );
        assert_eq!(
            rule_ids_error(Category::Violation, Some(&[]), true, 0),
            None
        );
        assert_eq!(
            rule_ids_error(Category::Violation, Some(&[10, 11]), true, 2),
            None
        );
        assert_eq!(
            rule_ids_error(Category::Violation, Some(&[10, 10]), true, 1),
            Some(RuleIdsError::MustReferenceValidRules)
        );
    }

    #[test]
    fn comment_length_is_codepoints_and_exempt_for_remote_reporters() {
        assert!(!comment_too_long(&"a".repeat(1000), true));
        assert!(comment_too_long(&"a".repeat(1001), true));
        assert!(!comment_too_long(&"a".repeat(1001), false));

        let family_emoji = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        let comment = family_emoji.repeat(37);
        assert_eq!(comment.chars().count(), 259);
        assert!(!comment_too_long(&comment, true));
    }

    #[test]
    fn create_validation_errors_orders_comment_before_rule_ids() {
        let messages = |errors: Vec<crate::app::lib::validation_error_formatter::Entry>| {
            errors
                .iter()
                .map(|entry| entry.full_message("en"))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            messages(create_validation_errors(
                Category::Violation,
                &"a".repeat(1001),
                true,
                None,
                0
            )),
            vec![
                "Comment is too long (maximum is 1000 characters)",
                "Rule ids does not reference valid rules"
            ]
        );

        assert_eq!(
            messages(create_validation_errors(
                Category::Spam,
                &"a".repeat(1001),
                true,
                Some(&[1]),
                0
            )),
            vec![
                "Comment is too long (maximum is 1000 characters)",
                "Rule ids must be blank"
            ]
        );

        assert!(create_validation_errors(Category::Spam, "fine", true, None, 0).is_empty());
    }

    #[test]
    fn a_generated_uri_drops_the_payloads_segment_like_uri_join() {
        let uri = generate_uri_for("https://host.example/");
        assert!(uri.starts_with("https://host.example/"), "{uri}");
        assert!(!uri.contains("payloads"), "{uri}");
        assert_eq!(uri.len(), "https://host.example/".len() + 36);
    }
}
