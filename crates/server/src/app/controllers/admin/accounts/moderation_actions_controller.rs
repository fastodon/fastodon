//! `Admin::Accounts::ModerationActionsController`: moderation actions on an account, from its
//! admin page or from a report (`report_id`). Account actions (`Admin::AccountAction`) and
//! report actions on posts (`Admin::ModerationAction`) share the form.

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::{
    authorize, begin_page, current_user, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::accounts::moderation_actions::new::{self as new_view, New, Preset};
use crate::app::views::admin::accounts::moderation_actions::preview::{
    self as preview_view, Preview,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::account_warning_preset::AccountWarningPreset;
use crate::models::admin_account_action;
use crate::models::admin_moderation_action as moderation_action;
use crate::models::report::Report;
use crate::vendor::action_controller::{self, Parameters};
use crate::vendor::ruby_string::is_blank;
use crate::AppState;

pub const OBJECT_NAME: &str = "admin_account_action";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/admin/accounts/{account_id}/moderation_action/new",
            get(new),
        )
        .route(
            "/admin/accounts/{account_id}/moderation_action",
            post(create),
        )
        .route(
            "/admin/accounts/{account_id}/moderation_action/preview",
            post(preview),
        )
        // Upstream keeps the 4.x `action` routes on this controller until after 5.0.0.
        .route("/admin/accounts/{account_id}/action/new", get(new))
        .route("/admin/accounts/{account_id}/action", post(create))
}

/// `get_param`: an attribute of `admin_account_action` when the form sent one, else the
/// top-level parameter.
fn get_param(params: &Parameters, name: &str) -> AppResult<Option<String>> {
    match params.get(OBJECT_NAME) {
        None | Some(Value::Null | Value::Bool(false)) => Ok(params
            .get(name)
            .and_then(action_controller::to_param_string)),
        Some(Value::Object(attributes)) => Ok(attributes
            .get(name)
            .and_then(action_controller::to_param_string)),
        // `String#[](name)`: the name itself when the string contains it.
        Some(Value::String(text)) => Ok(text.contains(name).then(|| name.to_owned())),
        Some(_) => Err(AppError::Internal(
            "TypeError: no implicit conversion of String into Integer".to_owned(),
        )),
    }
}

/// `params[:admin_account_action][:type]`, only from a nested form.
fn action_from_params(params: &Parameters) -> Option<String> {
    params
        .dig(&[OBJECT_NAME, "type"])
        .and_then(action_controller::to_param_string)
}

/// `params[name]` when present (`.present?`).
fn present_param(params: &Parameters, name: &str) -> Option<String> {
    params
        .get(name)
        .and_then(action_controller::to_param_string)
        .filter(|value| !is_blank(value))
}

/// An ActiveModel boolean attribute assigned a parameter: blank is nil.
fn boolean(value: Option<&str>) -> bool {
    crate::vendor::active_model::truthy(value)
}

fn find_id(raw: &str) -> AppResult<i64> {
    crate::vendor::active_model::id_lookup_value(raw).ok_or(AppError::NotFound)
}

/// The before actions: `set_report` (from `get_param('report_id')`), then `set_account`.
async fn load(
    state: &AppState,
    params: &Parameters,
    account_id: &str,
) -> AppResult<(Option<Report>, AccountRow)> {
    let report = match get_param(params, "report_id")?.filter(|value| !is_blank(value)) {
        Some(report_id) => Some(Report::find(state.reading(), find_id(&report_id)?).await?),
        None => None,
    };
    let account = crate::models::account::find(state.reading(), find_id(account_id)?).await?;
    Ok((report, account))
}

fn authorize_report(web: &Web) -> AppResult<()> {
    authorize(web, crate::policies::report::show).map(|_| ())
}

/// The values of `@account_action` the form shows.
#[derive(Debug, Clone, Default)]
struct ActionForm {
    action_type: Option<String>,
    report_id: Option<String>,
    send_email_notification: bool,
    include_statuses: bool,
    include_rule_violations: bool,
    warning_preset_id: Option<String>,
    text: Option<String>,
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let (report, account) = load(&state, &params, &account_id).await?;
        authorize(&web, crate::policies::account::show)?;
        let form = ActionForm {
            action_type: get_param(&params, "type")?,
            report_id: get_param(&params, "report_id")?,
            send_email_notification: true,
            include_statuses: true,
            include_rule_violations: true,
            ..ActionForm::default()
        };
        render_new(
            &state,
            &mut web,
            &params,
            &account_id,
            &account,
            report.as_ref(),
            &form,
        )
        .await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn preview(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let (report, _account) = load(&state, &params, &account_id).await?;
        // `authorize @report, :show?` has no policy for a nil report.
        let report = report.ok_or_else(|| {
            AppError::Internal("Pundit::NotDefinedError: unable to find policy of nil".to_owned())
        })?;
        authorize_report(&web)?;
        let action = action_from_params(&params).unwrap_or_default();
        render_preview(&state, &mut web, &report, &action).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let (report, mut account) = load(&state, &params, &account_id).await?;
        if report.is_some() {
            authorize_report(&web)?;
        }
        let current_account_id = authorize(&web, crate::policies::account::show)?;

        let form = ActionForm {
            action_type: action_from_params(&params),
            report_id: get_param(&params, "report_id")?,
            send_email_notification: boolean(
                get_param(&params, "send_email_notification")?.as_deref(),
            ),
            include_statuses: boolean(get_param(&params, "include_statuses")?.as_deref()),
            include_rule_violations: boolean(
                get_param(&params, "include_rule_violations")?.as_deref(),
            ),
            warning_preset_id: get_param(&params, "warning_preset_id")?,
            text: get_param(&params, "text")?,
        };
        let warning_preset_id = form
            .warning_preset_id
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(crate::vendor::ruby_coerce::to_i);
        let report_id = form
            .report_id
            .as_deref()
            .filter(|value| !is_blank(value))
            .map(crate::vendor::ruby_coerce::to_i);
        let locale = web.locale();
        let current = current_user(&web)?.clone();
        let actor = current.actor();

        let outcome = match form.action_type.as_deref() {
            Some(kind @ ("delete" | "mark_as_sensitive")) => {
                let runtime = state.runtime.clone();
                let now = chrono::Utc::now();
                let date = crate::app::services::activitypub_context::http_date(now);
                let loader = runtime.loader(&date);
                let mut redis = state.redis.clone();
                let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
                let verifier =
                    crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
                        pool: state.writing(),
                        uris: &runtime.renderer.ctx.uris,
                        tag_manager: &runtime.renderer.tag_manager,
                        ostatus: &runtime.renderer.ctx.ostatus,
                        loader: &loader,
                        now,
                    };
                let store = runtime
                    .storage_backend()
                    .map_err(|error| AppError::Internal(error.to_string()))?;
                let storage = crate::models::concerns::attachmentable::Storage {
                    options: &runtime.renderer.paperclip,
                    store: &store,
                };
                moderation_action::save(
                    &verifier,
                    &mut context,
                    &storage,
                    &actor,
                    &moderation_action::Attributes {
                        action_type: kind.to_owned(),
                        text: form.text.clone(),
                        report_id,
                        send_email_notification: form.send_email_notification,
                        warning_preset_id,
                        include_statuses: form.include_statuses,
                        include_rule_violations: form.include_rule_violations,
                    },
                    current_account_id,
                    &locale,
                )
                .await
            }
            Some(kind @ ("silence" | "suspend" | "none" | "disable" | "sensitive")) => {
                let mut redis = state.redis.clone();
                let mut context = admin_account_action::Context {
                    pool: state.writing(),
                    redis: &mut redis,
                    actor: &actor,
                    current_account_id,
                    locale: &locale,
                    now: chrono::Utc::now().naive_utc(),
                };
                admin_account_action::save(
                    &mut context,
                    &admin_account_action::Attributes {
                        action_type: kind.to_owned(),
                        text: form.text.clone(),
                        report_id,
                        warning_preset_id,
                        send_email_notification: form.send_email_notification,
                        include_statuses: form.include_statuses,
                        include_rule_violations: form.include_rule_violations,
                    },
                    &mut account,
                )
                .await
            }
            _ => {
                let rendered = render_new(
                    &state,
                    &mut web,
                    &params,
                    &account_id,
                    &account,
                    report.as_ref(),
                    &form,
                )
                .await;
                return Ok(finish_page(&mut web, rendered));
            }
        };
        // `save!` raises `ActiveRecord::RecordInvalid`, which nothing rescues.
        outcome.map_err(|error| match error {
            AppError::Validation(message) => {
                AppError::Internal(format!("ActiveRecord::RecordInvalid: {message}"))
            }
            other => other,
        })?;

        Ok(match report {
            Some(report) => {
                web.flash.set(
                    "notice",
                    Value::String(crate::app::views::views_i18n::t_with(
                        &locale,
                        "admin.reports.processed_msg",
                        &[("id", &report.id.to_string())],
                    )),
                );
                finish_redirect(&mut web, "/admin/reports")
            }
            None => finish_redirect(
                &mut web,
                &crate::config::Routes::admin_account_path(account.id),
            ),
        })
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    params: &Parameters,
    account_id: &str,
    account: &AccountRow,
    instance_report: Option<&Report>,
    form: &ActionForm,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let report_id = present_param(params, "report_id");
    let type_param = present_param(params, "type");
    // The template's own `Report.find(params[:report_id])`.
    let report = match report_id.as_deref() {
        Some(report_id) => Some(Report::find(state.reading(), find_id(report_id)?).await?),
        None => None,
    };
    let local = account.is_local();
    // `@report.violation? && @report.rule_ids.present?`, read when the account is local and
    // `params[:report_id]` is present.
    let violated_rules: Option<Vec<String>> = if local && report_id.is_some() {
        let instance_report = instance_report.ok_or_else(|| {
            AppError::Internal("NoMethodError: undefined method 'violation?' for nil".to_owned())
        })?;
        let rule_ids = instance_report.rule_ids.clone().unwrap_or_default();
        if instance_report.category() == Some(crate::models::report::Category::Violation)
            && !rule_ids.is_empty()
        {
            Some(
                sqlx::query_scalar("SELECT text FROM rules WHERE id = ANY($1)")
                    .bind(&rule_ids)
                    .fetch_all(state.reading())
                    .await?,
            )
        } else {
            None
        }
    } else {
        None
    };

    let preset_rows = AccountWarningPreset::all(state.reading()).await?;
    let preset_labels: Vec<String> = preset_rows
        .iter()
        .map(|preset| {
            let mut parts: Vec<String> = Vec::new();
            if !is_blank(&preset.title) {
                parts.push(preset.title.clone());
            }
            parts.push(crate::vendor::action_view::truncate_text(
                &preset.text,
                crate::vendor::action_view::TRUNCATE_LENGTH,
                crate::vendor::action_view::TRUNCATE_OMISSION,
            ));
            parts.join(" - ")
        })
        .collect();
    let presets: Vec<Preset<'_>> = preset_rows
        .iter()
        .zip(&preset_labels)
        .map(|(preset, label)| Preset {
            id: preset.id,
            label,
            action_category: &preset.action_category,
        })
        .collect();

    let suspended_locally = account.suspended_at.is_some()
        && account.suspension_origin
            == Some(crate::models::account::SuspensionOrigin::Local.as_i32());
    let pretty_acct = account.pretty_acct();
    let token = web.csrf_token();
    let hosts = state.hosts();
    let rendered = new_view::render(&New {
        locale: &locale,
        assets: &state.web.assets,
        local_domain: &hosts.local_domain,
        authenticity_token: Some(&token),
        account_id,
        pretty_acct: &pretty_acct,
        local,
        suspended_locally,
        silenced: account.silenced_at.is_some(),
        report_id: report_id.as_deref(),
        type_param: type_param.as_deref(),
        report: report.as_ref().map(|report| new_view::Report {
            id: report.id,
            status_count: report.status_ids.len() as i64,
            spam: report.category() == Some(crate::models::report::Category::Spam),
            violated_rules: violated_rules.as_deref(),
        }),
        presets: &presets,
        action_type: form.action_type.as_deref(),
        hidden_report_id: form.report_id.as_deref(),
        send_email_notification: form.send_email_notification,
        include_statuses: form.include_statuses,
        include_rule_violations: form.include_rule_violations,
        warning_preset_id: form.warning_preset_id.as_deref(),
        text: form.text.as_deref(),
    })?;
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &rendered.page_title,
            heading: Some(&rendered.heading),
            heading_actions: None,
            body: &rendered.body,
            current_path: "/admin/accounts".to_owned(),
        },
    )
    .await
}

async fn render_preview(
    state: &AppState,
    web: &mut Web,
    report: &Report,
    action: &str,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), report.target_account_id).await?;
    let account_name = account.acct();
    let category = report
        .category()
        .unwrap_or(crate::models::report::Category::Other);
    let rule_texts: Vec<String> = match report.rule_ids.as_deref() {
        Some(rule_ids) if !rule_ids.is_empty() => {
            sqlx::query_scalar("SELECT text FROM rules WHERE id = ANY($1)")
                .bind(rule_ids)
                .fetch_all(state.reading())
                .await?
        }
        _ => Vec::new(),
    };
    let mut status_rows = Vec::new();
    for id in &report.status_ids {
        status_rows.push(status_row(state, &locale, *id).await?);
    }
    let hosts = state.hosts();
    let token = web.csrf_token();
    let report_path = crate::app::controllers::admin::reports_controller::report_path(report.id);
    // `admin_account_moderation_action_path(@report)`: upstream passes the report as the account.
    let action_path = format!("/admin/accounts/{}/moderation_action", report.id);
    let view = Preview {
        locale: &locale,
        action_path: &action_path,
        report_path: &report_path,
        authenticity_token: Some(&token),
        moderation_action: action,
        account: &account_name,
        report_id: report.id,
        target_local: account.is_local(),
        spam: category == crate::models::report::Category::Spam,
        category: category.name(),
        rule_texts: &rule_texts,
        status_rows: &status_rows,
        instance: &hosts.local_domain,
    };
    let body = preview_view::render(&view);
    let title = preview_view::page_title(&view);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: "/admin/accounts".to_owned(),
        },
    )
    .await
}

async fn status_row(state: &AppState, locale: &str, id: i64) -> AppResult<String> {
    let Some(status) = crate::models::status::StatusRow::find_by_id(state.reading(), id).await?
    else {
        return Ok(format!(
            "<div class=\"one-liner\">{}</div>\n<div class=\"strike-card__statuses-list__item__meta\">\n{}\n</div>",
            crate::vendor::action_view::escape_once_html(&crate::app::views::views_i18n::t_with(
                locale,
                "disputes.strikes.status",
                &[("id", &id.to_string())],
            )),
            crate::vendor::action_view::escape_once_html(crate::app::views::views_i18n::t(
                locale,
                "disputes.strikes.status_removed"
            )),
        ));
    };
    let mut redis = state.redis.clone();
    let preview = crate::app::helpers::admin_helpers::trends::statuses_helper::one_line_preview(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &status,
        false,
    )
    .await?;
    let attachments =
        crate::models::media_attachment::MediaAttachmentRow::for_status(state.reading(), status.id)
            .await?;
    let attachment_ids: Vec<i64> = attachments.iter().map(|attachment| attachment.id).collect();
    let ordered = crate::models::status::ordered_media_attachments(
        &attachment_ids,
        status.ordered_media_attachment_ids.as_deref(),
    );
    let mut media = String::new();
    for attachment_id in ordered {
        let Some(attachment) = attachments
            .iter()
            .find(|attachment| attachment.id == attachment_id)
        else {
            continue;
        };
        media.push_str(&format!(
            "<abbr title=\"{}\">\n{}\n{}\n</abbr>\n",
            crate::vendor::action_view::escape_once_html(
                attachment.description.as_deref().unwrap_or_default(),
            ),
            crate::app::helpers::application_helper::material_symbol(&state.web.assets, "link"),
            crate::vendor::action_view::escape_once_html(
                attachment.file_file_name.as_deref().unwrap_or_default(),
            ),
        ));
    }
    let application: Option<String> = match status.application_id {
        Some(application_id) => {
            sqlx::query_scalar("SELECT name FROM oauth_applications WHERE id = $1")
                .bind(application_id)
                .fetch_optional(state.reading())
                .await?
        }
        None => None,
    };
    let label = crate::vendor::ruby_datetime::localized_datetime(status.created_at, locale);
    let iso =
        crate::vendor::ruby_datetime::datetime_iso8601(status.created_at.and_utc().timestamp())
            .unwrap_or_default();
    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let url = state
        .runtime
        .renderer
        .ctx
        .uris
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
            crate::app::lib::inline_renderer::status_ref(&status, &author, None),
        ))
        .unwrap_or_default();
    let application = application
        .map(|application| {
            format!(
                "·\n{}\n",
                crate::vendor::action_view::escape_once_html(&application),
            )
        })
        .unwrap_or_default();
    Ok(format!(
        "<div class=\"one-liner\">\n<div class=\"emojify\">{preview}</div>\n{media}</div>\n\
         <div class=\"strike-card__statuses-list__item__meta\">\n\
         <a target=\"_blank\" rel=\"noopener\" href=\"{}\"><time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n</a>{application}</div>",
        crate::vendor::action_view::escape_once_html(&url),
        crate::vendor::action_view::escape_once_html(&iso),
        crate::vendor::action_view::escape_once_html(&label),
        crate::vendor::action_view::escape_once_html(&label),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(query: &str) -> Parameters {
        Parameters::from_query(Some(query)).unwrap()
    }

    #[test]
    fn get_param_prefers_the_nested_form() {
        let nested = params("report_id=1&admin_account_action[report_id]=2");
        assert_eq!(
            get_param(&nested, "report_id").unwrap().as_deref(),
            Some("2")
        );
        assert_eq!(get_param(&nested, "type").unwrap(), None);

        let top = params("report_id=1&type=none");
        assert_eq!(get_param(&top, "report_id").unwrap().as_deref(), Some("1"));
        assert_eq!(action_from_params(&top), None);

        let scalar = params("admin_account_action=include_statuses");
        assert_eq!(
            get_param(&scalar, "include_statuses").unwrap().as_deref(),
            Some("include_statuses")
        );
        assert_eq!(get_param(&scalar, "text").unwrap(), None);
    }
}
