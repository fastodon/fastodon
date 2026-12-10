use serde_json::Value;

use crate::app::presenters::annual_reports_presenter::AnnualReportsPresenter;
use crate::app::serializers::ap_serializer;
use crate::error::AppResult;
use crate::models::generated_annual_report::GeneratedAnnualReport;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::{app::serializers::rest_serializer, AppState};

pub async fn render_wrapstodon_share_data(
    state: &AppState,
    report: GeneratedAnnualReport,
    current_account_id: Option<i64>,
    local_domain: &str,
) -> AppResult<String> {
    let presenter = AnnualReportsPresenter::load(state.reading(), vec![report]).await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let annual_reports = presenter
        .annual_reports
        .iter()
        .map(|report| presenter.report_doc(&renderer.ctx.routes, report))
        .collect();
    let mut redis = state.redis.clone();
    let mut accounts = Vec::with_capacity(presenter.accounts.len());
    for account in &presenter.accounts {
        accounts.push(
            crate::app::lib::inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                renderer,
                account,
                None,
            )
            .await?,
        );
    }
    let now = chrono::Utc::now();
    let mut statuses = Vec::with_capacity(presenter.statuses.len());
    for status in &presenter.statuses {
        statuses.push(
            crate::app::lib::inline_renderer::status_doc_for(
                state.reading(),
                &mut redis,
                renderer,
                status,
                false,
                None,
                now,
            )
            .await?,
        );
    }
    let mut payload = ap_serializer::render_rest(&rest_serializer::annual_reports(
        &rest_serializer::AnnualReports {
            annual_reports,
            accounts,
            statuses,
        },
    ));
    let object = payload
        .as_object_mut()
        .expect("annual reports serializer returns an object");
    if let Some(account_id) = current_account_id {
        object.insert("me".to_owned(), Value::String(account_id.to_string()));
    }
    object.insert(
        "domain".to_owned(),
        Value::String(crate::vendor::idna2003::to_unicode(local_domain)),
    );
    Ok(render_payload(&payload))
}

fn render_payload(payload: &Value) -> String {
    let json = crate::vendor::active_support_json::escape_generated(&payload.to_string());
    action_view::content_tag(
        "script",
        Some(&Content::safe(json)),
        &[
            ("type".to_owned(), AttrValue::str("application/json")),
            ("id".to_owned(), AttrValue::str("wrapstodon-data")),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapstodon_payload_matches_rails_json_escape_and_tag_shape() {
        let payload = serde_json::json!({
            "annual_reports": [],
            "accounts": [],
            "statuses": [],
            "domain": "例え.test",
            "text": "</script>&\u{2028}\u{2029}"
        });
        assert_eq!(
            render_payload(&payload),
            "<script type=\"application/json\" id=\"wrapstodon-data\">{\"annual_reports\":[],\"accounts\":[],\"statuses\":[],\"domain\":\"例え.test\",\"text\":\"\\u003c/script\\u003e\\u0026\\u2028\\u2029\"}</script>"
        );
    }
}
