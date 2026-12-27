use std::collections::{HashMap, HashSet};

use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::generated_annual_report::GeneratedAnnualReport;

#[derive(Debug, Clone)]
pub struct AnnualReportsPresenter {
    pub annual_reports: Vec<GeneratedAnnualReport>,
    pub accounts: Vec<crate::models::account::AccountRow>,
    pub statuses: Vec<crate::models::status::StatusRow>,
    owner_usernames: HashMap<i64, String>,
}

impl AnnualReportsPresenter {
    pub async fn load(
        pool: &PgPool,
        annual_reports: Vec<GeneratedAnnualReport>,
    ) -> AppResult<Self> {
        let account_ids: Vec<i64> = annual_reports
            .iter()
            .filter_map(GeneratedAnnualReport::account_ids)
            .flatten()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let status_ids: Vec<i64> = annual_reports
            .iter()
            .flat_map(GeneratedAnnualReport::status_ids)
            .map(|value| match value {
                serde_json::Value::Number(number) => number.as_i64().unwrap_or(0),
                serde_json::Value::String(value) => crate::vendor::ruby_coerce::to_i(&value),
                _ => 0,
            })
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let owner_ids: Vec<i64> = annual_reports
            .iter()
            .map(|report| report.account_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let accounts = if account_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, crate::models::account::AccountRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM accounts WHERE id = ANY($1)",
                crate::models::account::COLUMNS
            )))
            .bind(&account_ids)
            .fetch_all(pool)
            .await?
        };
        let statuses = if status_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, crate::models::status::StatusRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM statuses WHERE deleted_at IS NULL AND id = ANY($1) ORDER BY id DESC",
                crate::models::status::COLUMNS
            )))
            .bind(&status_ids)
            .fetch_all(pool)
            .await?
        };
        let owner_usernames = if owner_ids.is_empty() {
            HashMap::new()
        } else {
            sqlx::query_as::<_, (i64, String)>(
                "SELECT id, username FROM accounts WHERE id = ANY($1)",
            )
            .bind(&owner_ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect()
        };
        Ok(Self {
            annual_reports,
            accounts,
            statuses,
            owner_usernames,
        })
    }

    pub fn report_doc(
        &self,
        routes: &crate::config::routes::Routes,
        report: &GeneratedAnnualReport,
    ) -> crate::app::serializers::ap_serializer::Doc {
        let share_url = report.share_key.as_deref().and_then(|share_key| {
            routes.public_wrapstodon_url(
                self.owner_usernames.get(&report.account_id)?,
                report.year,
                share_key,
            )
        });
        crate::app::serializers::rest_serializer::annual_report(
            &crate::app::serializers::rest_serializer::AnnualReport {
                year: i64::from(report.year),
                data: report.data.clone(),
                schema_version: i64::from(report.schema_version),
                share_url,
                account_id: report.account_id,
            },
        )
    }
}

/// `REST::AnnualReportsSerializer` over `AnnualReportsPresenter.new(reports)`, with
/// `current_user` the viewer.
pub async fn render(
    state: &crate::AppState,
    reports: Vec<GeneratedAnnualReport>,
    viewer_account_id: Option<i64>,
) -> AppResult<serde_json::Value> {
    use crate::app::lib::inline_renderer;
    use crate::app::serializers::{ap_serializer, rest_serializer};

    let presenter = AnnualReportsPresenter::load(state.reading(), reports).await?;
    let renderer = inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let annual_reports = presenter
        .annual_reports
        .iter()
        .map(|report| presenter.report_doc(&renderer.ctx.routes, report))
        .collect();
    let mut accounts = Vec::with_capacity(presenter.accounts.len());
    for account in &presenter.accounts {
        accounts.push(
            inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                renderer,
                account,
                viewer_account_id,
            )
            .await?,
        );
    }
    let now = chrono::Utc::now();
    let viewer = viewer_account_id.map(|id| inline_renderer::Viewer::new(id, now, &redis));
    let mut statuses = Vec::with_capacity(presenter.statuses.len());
    for status in &presenter.statuses {
        statuses.push(
            inline_renderer::status_doc_for(
                state.reading(),
                &mut redis,
                renderer,
                status,
                false,
                viewer.as_ref(),
                now,
            )
            .await?,
        );
    }
    Ok(ap_serializer::render_rest(
        &rest_serializer::annual_reports(&rest_serializer::AnnualReports {
            annual_reports,
            accounts,
            statuses,
        }),
    ))
}
