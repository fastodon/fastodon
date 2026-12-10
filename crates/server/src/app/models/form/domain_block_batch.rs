use redis::aio::ConnectionManager;
use serde_json::json;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::domain_block::{self, Severity};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainBlockAttributes {
    pub enabled: bool,
    pub domain: String,
    pub severity: Severity,
    pub reject_media: bool,
    pub reject_reports: bool,
    pub obfuscate: bool,
    pub private_comment: Option<String>,
    pub public_comment: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DomainBlockBatch {
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
    pub domain_blocks_attributes: Vec<DomainBlockAttributes>,
}

impl DomainBlockBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        authorize_create: impl Fn(&DomainBlockAttributes) -> AppResult<()>,
    ) -> AppResult<()> {
        if self.action.as_deref() != Some("save") {
            return Ok(());
        }
        let account_id = self.current_account_id.ok_or(AppError::NotFound)?;
        for attributes in self
            .domain_blocks_attributes
            .iter()
            .filter(|row| row.enabled)
        {
            authorize_create(attributes)?;
            let domain =
                crate::vendor::addressable_host::normalize_domain(Some(&attributes.domain))
                    .map_err(|_| {
                        crate::app::lib::validation_error_formatter::validation(&[
                            crate::app::lib::validation_error_formatter::Entry::new(
                                crate::models::domain_block::MODEL_NAME,
                                "domain",
                                "invalid",
                            ),
                        ])
                    })?
                    .filter(|domain| !domain.is_empty())
                    .ok_or_else(|| {
                        crate::app::lib::validation_error_formatter::validation(&[
                            crate::app::lib::validation_error_formatter::Entry::new(
                                crate::models::domain_block::MODEL_NAME,
                                "domain",
                                "blank",
                            ),
                        ])
                    })?;
            if domain_block::rule_for_db(pool, Some(&domain))
                .await?
                .is_some()
            {
                continue;
            }
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO domain_blocks (domain,severity,reject_media,reject_reports,obfuscate,private_comment,public_comment,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) RETURNING id",
            )
            .bind(&domain)
            .bind(attributes.severity.as_i32())
            .bind(attributes.reject_media)
            .bind(attributes.reject_reports)
            .bind(attributes.obfuscate)
            .bind(attributes.private_comment.as_deref())
            .bind(attributes.public_comment.as_deref())
            .fetch_one(pool)
            .await?;
            crate::app::workers::perform_async(
                redis,
                crate::app::workers::domain_block(),
                vec![json!(id)],
            )
            .await?;
            ActionLog::create(
                pool,
                NewActionLog {
                    account_id,
                    action: "create".to_owned(),
                    target: LogTarget {
                        target_type: Some("DomainBlock".to_owned()),
                        target_id: Some(id),
                        human_identifier: Some(domain),
                        ..LogTarget::default()
                    },
                },
            )
            .await?;
        }
        Ok(())
    }
}
