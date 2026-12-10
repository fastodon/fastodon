use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::{json, Value};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::domain_blocks::form::Fields;
use crate::app::views::admin::domain_blocks::{confirm_suspension as confirm_view, HIDDEN_KEYS};
use crate::app::views::admin::domain_blocks::{edit as edit_view, new as new_view};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::domain_block::{DomainBlock, DomainBlockChanges, Severity};
use crate::models::form::domain_block_batch::{DomainBlockAttributes, DomainBlockBatch};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const DOMAIN_BLOCKS_PATH: &str = "/admin/domain_blocks";

pub const BATCH_DOMAIN_BLOCKS_PATH: &str = "/admin/domain_blocks/batch";

pub const INSTANCES_PATH: &str = "/admin/instances";

pub fn domain_block_path(id: i64) -> String {
    format!("/admin/domain_blocks/{id}")
}

pub fn limited_instances_path() -> String {
    crate::config::routes::with_query(INSTANCES_PATH, &[("limited", Some("1".to_owned()))])
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/domain_blocks", post(create))
        .route("/admin/domain_blocks/new", get(new))
        .route("/admin/domain_blocks/batch", post(batch))
        .route("/admin/domain_blocks/{id}/edit", get(edit))
        .route(
            "/admin/domain_blocks/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
}

#[derive(Debug, Clone, Default)]
struct Submitted {
    domain: String,
    /// `new` builds `DomainBlock.new(domain: params[:_domain])`, so the attribute is nil when
    /// the parameter is absent; every other form state holds a string (the column default is "").
    domain_is_nil: bool,
    severity: String,
    reject_media: bool,
    reject_reports: bool,
    obfuscate: bool,
    private_comment: Option<String>,
    public_comment: Option<String>,
}

impl Submitted {
    fn from_params(params: &Parameters, include_domain: bool) -> AppResult<Self> {
        params.require("domain_block")?;
        let field = |name: &str| {
            params
                .dig(&["domain_block", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        Ok(Self {
            domain: if include_domain {
                field("domain").unwrap_or_default()
            } else {
                String::new()
            },
            domain_is_nil: false,
            severity: field("severity").unwrap_or_else(|| "silence".to_owned()),
            reject_media: crate::vendor::active_model::truthy(field("reject_media").as_deref()),
            reject_reports: crate::vendor::active_model::truthy(field("reject_reports").as_deref()),
            obfuscate: crate::vendor::active_model::truthy(field("obfuscate").as_deref()),
            private_comment: field("private_comment"),
            public_comment: field("public_comment"),
        })
    }

    fn from_record(record: &crate::models::domain_block::DomainBlockRecord) -> Self {
        Self {
            domain: record.rule.domain.clone(),
            domain_is_nil: false,
            severity: record.rule.severity.name().to_owned(),
            reject_media: record.rule.reject_media,
            reject_reports: record.rule.reject_reports,
            obfuscate: record.rule.obfuscate,
            private_comment: record.private_comment.clone(),
            public_comment: record.public_comment.clone(),
        }
    }

    fn severity_value(&self) -> Severity {
        Severity::from_name(&self.severity).unwrap_or(Severity::Silence)
    }

    fn rule(&self) -> DomainBlock {
        DomainBlock {
            domain: self.domain.clone(),
            severity: self.severity_value(),
            reject_media: self.reject_media,
            reject_reports: self.reject_reports,
            obfuscate: self.obfuscate,
        }
    }

    fn changes(&self) -> DomainBlockChanges {
        DomainBlockChanges {
            severity: Some(self.severity_value()),
            reject_media: Some(self.reject_media),
            reject_reports: Some(self.reject_reports),
            obfuscate: Some(self.obfuscate),
            private_comment: Some(self.private_comment.clone()),
            public_comment: Some(self.public_comment.clone()),
        }
    }

    fn hidden_values(&self) -> Vec<(&'static str, String)> {
        vec![
            ("domain", self.domain.clone()),
            ("severity", self.severity.clone()),
            ("reject_media", self.reject_media.to_string()),
            ("reject_reports", self.reject_reports.to_string()),
            ("obfuscate", self.obfuscate.to_string()),
            (
                "private_comment",
                self.private_comment.clone().unwrap_or_default(),
            ),
            (
                "public_comment",
                self.public_comment.clone().unwrap_or_default(),
            ),
        ]
    }

    fn fields<'a>(
        &'a self,
        locale: &'a str,
        persisted: bool,
        errors: &'a dyn Fn(&str) -> Vec<String>,
    ) -> Fields<'a> {
        Fields {
            locale,
            persisted,
            domain: (!self.domain_is_nil).then_some(self.domain.as_str()),
            severity: &self.severity,
            reject_media: self.reject_media,
            reject_reports: self.reject_reports,
            obfuscate: self.obfuscate,
            private_comment: self.private_comment.as_deref(),
            public_comment: self.public_comment.as_deref(),
            errors,
        }
    }
}

fn domain_message(kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new(
        crate::models::domain_block::MODEL_NAME,
        "domain",
        kind,
    )
    .full_message(&crate::app::lib::validation_error_formatter::current_locale())
}

fn validation_messages(domain: &str) -> Vec<String> {
    let mut errors = Vec::new();
    if is_blank(domain) {
        errors.push(domain_message("blank"));
    } else if crate::vendor::addressable_host::normalize_domain(Some(domain))
        .ok()
        .flatten()
        .is_none()
    {
        errors.push(domain_message("invalid"));
    }
    errors
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::domain_block::create)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let domain = query.get("_domain").cloned();
        let submitted = Submitted {
            domain_is_nil: domain.is_none(),
            domain: domain.unwrap_or_default(),
            severity: "silence".to_owned(),
            ..Submitted::default()
        };
        render_new(&state, &mut web, &submitted, &[], None).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn edit(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::domain_block::update)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = match crate::models::domain_block::find_by_id(state.reading(), id).await? {
            Some(record) => record,
            None => return Err(AppError::NotFound),
        };
        let submitted = Submitted::from_record(&record);
        render_edit(&state, &mut web, id, &submitted, &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::domain_block::create)?;
        let params = Parameters::from_request(request).await?;
        let submitted = Submitted::from_params(&params, true)?;
        let locale = web.locale();

        let normalized = crate::vendor::addressable_host::normalize_domain(Some(&submitted.domain))
            .ok()
            .flatten();
        let existing = match &normalized {
            Some(domain) if !domain.is_empty() => {
                crate::models::domain_block::rule_for_db(state.reading(), Some(domain)).await?
            }
            _ => None,
        };

        if let Some(existing_rule) = &existing {
            if !submitted.rule().stricter_than(existing_rule) {
                let record = crate::models::domain_block::rule_record_for(
                    state.reading(),
                    &existing_rule.domain,
                )
                .await?;
                let unblock_url = record
                    .as_ref()
                    .map(|record| domain_block_path(record.id))
                    .unwrap_or_else(|| DOMAIN_BLOCKS_PATH.to_owned());
                let alert = t_with(
                    &locale,
                    "admin.domain_blocks.existing_domain_block_html",
                    &[
                        ("name", &existing_rule.domain),
                        ("unblock_url", &unblock_url),
                    ],
                );
                let mut errors = validation_messages(&submitted.domain);
                errors.retain(|message| !message.starts_with("Domain "));
                let rendered =
                    render_new(&state, &mut web, &submitted, &errors, Some(&alert)).await;
                return Ok(finish_page(&mut web, rendered));
            }
        }

        let upgrading = existing
            .as_ref()
            .filter(|rule| Some(&rule.domain) == normalized.as_ref());
        let target_record = match upgrading {
            Some(rule) => {
                crate::models::domain_block::rule_record_for(state.reading(), &rule.domain).await?
            }
            None => None,
        };

        let errors = validation_messages(&submitted.domain);
        let confirmed = params.get("confirm").is_some();
        let severity_changes = target_record
            .as_ref()
            .map(|record| record.rule.severity != submitted.severity_value())
            .unwrap_or(true);
        if errors.is_empty()
            && severity_changes
            && submitted.severity_value() == Severity::Suspend
            && !confirmed
        {
            let rendered = render_confirm(
                &state,
                &mut web,
                target_record.as_ref().map(|r| r.id),
                &submitted,
            )
            .await;
            return Ok(finish_page(&mut web, rendered));
        }

        if !errors.is_empty() {
            let rendered = render_new(&state, &mut web, &submitted, &errors, None).await;
            return Ok(finish_page(&mut web, rendered));
        }

        let mut redis = state.redis.clone();
        let (id, severity_changed) = match &target_record {
            Some(record) => (
                record.id,
                crate::models::domain_block::update_record(
                    state.writing(),
                    record,
                    &submitted.changes(),
                )
                .await?,
            ),
            None => match crate::models::domain_block::create_record(
                state.writing(),
                &submitted.domain,
                &submitted.changes(),
            )
            .await
            {
                Ok(id) => (id, false),
                Err(AppError::Validation(message)) => {
                    let errors: Vec<String> = message.split(", ").map(str::to_owned).collect();
                    let rendered = render_new(&state, &mut web, &submitted, &errors, None).await;
                    return Ok(finish_page(&mut web, rendered));
                }
                Err(error) => return Err(error),
            },
        };

        let payload = if target_record.is_some() {
            vec![json!(id), json!(severity_changed)]
        } else {
            vec![json!(id)]
        };
        if let Err(error) = crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::domain_block(),
            payload,
        )
        .await
        {
            return Err(AppError::from(error));
        }

        let action = if target_record.is_some() {
            "update"
        } else {
            "create"
        };
        log_action(
            state.writing(),
            account_id,
            action,
            LogTarget {
                target_type: Some("DomainBlock".to_owned()),
                target_id: Some(id),
                human_identifier: Some(submitted.domain.clone()),
                route_param: None,
                permalink: None,
            },
        )
        .await?;

        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.domain_blocks.created_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, &limited_instances_path()))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::domain_block::update)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let record = match crate::models::domain_block::find_by_id(state.reading(), id).await? {
            Some(record) => record,
            None => return Err(AppError::NotFound),
        };
        let mut submitted = Submitted::from_params(&params, false)?;
        submitted.domain = record.rule.domain.clone();
        let locale = web.locale();

        let confirmed = params.get("confirm").is_some();
        if record.rule.severity != submitted.severity_value()
            && submitted.severity_value() == Severity::Suspend
            && !confirmed
        {
            let rendered = render_confirm(&state, &mut web, Some(record.id), &submitted).await;
            return Ok(finish_page(&mut web, rendered));
        }

        let severity_changed = crate::models::domain_block::update_record(
            state.writing(),
            &record,
            &submitted.changes(),
        )
        .await?;

        let mut redis = state.redis.clone();
        if let Err(error) = crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::domain_block(),
            vec![json!(record.id), json!(severity_changed)],
        )
        .await
        {
            return Err(AppError::from(error));
        }

        log_action(
            state.writing(),
            account_id,
            "update",
            LogTarget {
                target_type: Some("DomainBlock".to_owned()),
                target_id: Some(record.id),
                human_identifier: Some(record.rule.domain.clone()),
                route_param: None,
                permalink: None,
            },
        )
        .await?;

        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.domain_blocks.created_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, &limited_instances_path()))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::domain_block::destroy)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = match crate::models::domain_block::find_by_id(state.reading(), id).await? {
            Some(record) => record,
            None => return Err(AppError::NotFound),
        };
        let locale = web.locale();

        crate::app::services::unblock_domain_service::call(state.writing(), id).await?;

        log_action(
            state.writing(),
            account_id,
            "destroy",
            LogTarget {
                target_type: Some("DomainBlock".to_owned()),
                target_id: Some(record.id),
                human_identifier: Some(record.rule.domain.clone()),
                route_param: None,
                permalink: None,
            },
        )
        .await?;

        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.domain_blocks.destroyed_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, &limited_instances_path()))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn batch(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::domain_block::create)?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();
        let redirect = limited_instances_path();

        if params.require("form_domain_block_batch").is_err() {
            web.flash.set(
                "alert",
                Value::String(
                    t(&locale, "admin.domain_blocks.no_domain_block_selected").to_owned(),
                ),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }

        let attributes = match params.dig(&["form_domain_block_batch", "domain_blocks_attributes"])
        {
            Some(Value::Object(map)) => map.values().filter_map(attributes_from).collect(),
            Some(Value::Array(items)) => items.iter().filter_map(attributes_from).collect(),
            _ => Vec::new(),
        };

        let form = DomainBlockBatch {
            action: params.get("save").map(|_| "save".to_owned()),
            current_account_id: Some(account_id),
            domain_blocks_attributes: attributes,
        };

        let mut redis = state.redis.clone();
        match form.save(state.writing(), &mut redis, |_| Ok(())).await {
            Ok(()) => {
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.domain_blocks.created_msg").to_owned()),
                );
            }
            Err(AppError::NotPermitted) => {
                web.flash.set(
                    "alert",
                    Value::String(t(&locale, "admin.domain_blocks.not_permitted").to_owned()),
                );
            }
            Err(error) => return Err(error),
        }
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    finish_response(&mut web, result)
}

fn attributes_from(value: &Value) -> Option<DomainBlockAttributes> {
    let map = value.as_object()?;
    let field = |name: &str| {
        map.get(name)
            .and_then(crate::vendor::action_controller::to_param_string)
    };
    Some(DomainBlockAttributes {
        enabled: crate::vendor::active_model::truthy(field("enabled").as_deref()),
        domain: field("domain").unwrap_or_default(),
        severity: field("severity")
            .and_then(|value| Severity::from_name(&value))
            .unwrap_or(Severity::Silence),
        reject_media: crate::vendor::active_model::truthy(field("reject_media").as_deref()),
        reject_reports: crate::vendor::active_model::truthy(field("reject_reports").as_deref()),
        private_comment: field("private_comment"),
        public_comment: field("public_comment"),
        obfuscate: crate::vendor::active_model::truthy(field("obfuscate").as_deref()),
    })
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    submitted: &Submitted,
    errors: &[String],
    alert: Option<&str>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let token = web.csrf_token();
    if let Some(alert) = alert {
        web.flash.set_now("alert", Value::String(alert.to_owned()));
    }
    let body = {
        let none = |_: &str| Vec::new();
        new_view::render(&new_view::New {
            url: DOMAIN_BLOCKS_PATH,
            authenticity_token: Some(&token),
            error_messages: &messages,
            fields: &submitted.fields(&locale, false, &none),
        })
    };
    let title = new_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: DOMAIN_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    submitted: &Submitted,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let token = web.csrf_token();
    let path = domain_block_path(id);
    let body = {
        let none = |_: &str| Vec::new();
        edit_view::render(&edit_view::Edit {
            id,
            url: &path,
            authenticity_token: Some(&token),
            error_messages: &messages,
            fields: &submitted.fields(&locale, true, &none),
        })
    };
    let title = edit_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: DOMAIN_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_confirm(
    state: &AppState,
    web: &mut Web,
    id: Option<i64>,
    submitted: &Submitted,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let unicode = crate::vendor::idna2003::to_unicode(&submitted.domain);
    let impact_report = crate::app::helpers::react_component_helper::react_admin_component(
        "impact_report",
        &json!({ "domain": submitted.domain }),
    );
    let values = submitted.hidden_values();
    let body = confirm_view::render(&confirm_view::ConfirmSuspension {
        locale: &locale,
        id,
        url: DOMAIN_BLOCKS_PATH,
        cancel_path: INSTANCES_PATH,
        authenticity_token: Some(&token),
        unicode_domain: &unicode,
        values: &values,
        impact_report: &impact_report,
    });
    let title = confirm_view::page_title(&locale, &unicode);

    debug_assert_eq!(values.len(), HIDDEN_KEYS.len());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: DOMAIN_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}
