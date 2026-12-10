use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::email_domain_blocks::email_domain_block::{
    self as item_view, EmailDomainBlock as BlockItem,
};
use crate::app::views::admin::email_domain_blocks::index::{self as index_view, Index};
use crate::app::views::admin::email_domain_blocks::new::{self as new_view, New};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::email_domain_block::EmailDomainBlockRow;
use crate::models::form::email_domain_block_batch::EmailDomainBlockBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const EMAIL_DOMAIN_BLOCKS_PATH: &str = "/admin/email_domain_blocks";

pub const NEW_EMAIL_DOMAIN_BLOCK_PATH: &str = "/admin/email_domain_blocks/new";

pub const BATCH_EMAIL_DOMAIN_BLOCKS_PATH: &str = "/admin/email_domain_blocks/batch";

pub const PER_PAGE: i64 = 40;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/email_domain_blocks", get(index).post(create))
        .route("/admin/email_domain_blocks/new", get(new))
        .route("/admin/email_domain_blocks/batch", post(batch))
}

struct Fields {
    domain: Option<String>,
    allow_with_approval: bool,
    other_domains: Vec<String>,
}

impl Fields {
    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("email_domain_block")?;
        let field = |name: &str| {
            params
                .dig(&["email_domain_block", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let other_domains = match params.dig(&["email_domain_block", "other_domains"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .filter(|value| !value.is_empty())
                .collect(),
            Some(value) => crate::vendor::action_controller::to_param_string(value)
                .filter(|value| !value.is_empty())
                .into_iter()
                .collect(),
            None => Vec::new(),
        };
        Ok(Self {
            domain: field("domain"),
            allow_with_approval: crate::vendor::active_model::truthy(
                field("allow_with_approval").as_deref(),
            ),
            other_domains,
        })
    }
}

pub async fn index(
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
        authorize(&web, crate::policies::email_domain_block::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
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
        authorize(&web, crate::policies::email_domain_block::create)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let fields = Fields {
            domain: query.get("_domain").cloned(),
            allow_with_approval: false,
            other_domains: Vec::new(),
        };
        render_new(&state, &mut web, &fields, &[], None).await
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
        let account_id = authorize(&web, crate::policies::email_domain_block::create)?;
        let params = Parameters::from_request(request).await?;
        let fields = Fields::from_params(&params)?;

        if params.get("save").is_none() {
            let resolved = resolve(&fields).await;
            let rendered = render_new(&state, &mut web, &fields, &[], Some(&resolved)).await;
            return Ok(finish_page(&mut web, rendered));
        }
        Ok(match save(&state, account_id, &fields).await {
            Ok(()) => {
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.email_domain_blocks.created_msg").to_owned()),
                );
                finish_redirect(&mut web, EMAIL_DOMAIN_BLOCKS_PATH)
            }
            Err(AppError::Validation(message)) => {
                let errors = vec![attribute_message(&message)];
                let resolved = resolve(&fields).await;
                let rendered =
                    render_new(&state, &mut web, &fields, &errors, Some(&resolved)).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
    }
    .await;
    finish_response(&mut web, result)
}

async fn resolve(fields: &Fields) -> Vec<String> {
    match fields.domain.as_deref() {
        Some(domain) if !is_blank(domain) => {
            crate::app::lib::domain_resource::resolve_mx(domain).await
        }
        _ => Vec::new(),
    }
}

async fn save(state: &AppState, account_id: i64, fields: &Fields) -> AppResult<()> {
    let parent = EmailDomainBlockRow::create(
        state.writing(),
        fields.domain.as_deref().unwrap_or_default(),
        fields.allow_with_approval,
        None,
    )
    .await?;

    log_action(
        state.writing(),
        account_id,
        "create",
        LogTarget {
            target_type: Some("EmailDomainBlock".to_owned()),
            target_id: Some(parent.id),
            human_identifier: Some(parent.domain.clone()),
            ..LogTarget::default()
        },
    )
    .await?;

    let mut seen: Vec<&str> = Vec::new();
    for domain in &fields.other_domains {
        if seen.contains(&domain.as_str()) {
            continue;
        }
        seen.push(domain);
        if EmailDomainBlockRow::exists_for_domain(state.writing(), domain).await? {
            continue;
        }
        let child = EmailDomainBlockRow::create(
            state.writing(),
            domain,
            fields.allow_with_approval,
            Some(parent.id),
        )
        .await?;
        log_action(
            state.writing(),
            account_id,
            "create",
            LogTarget {
                target_type: Some("EmailDomainBlock".to_owned()),
                target_id: Some(child.id),
                human_identifier: Some(child.domain.clone()),
                ..LogTarget::default()
            },
        )
        .await?;
    }
    Ok(())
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
        let account_id = authorize(&web, crate::policies::email_domain_block::index)?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();

        let ids = match params.dig(&["form_email_domain_block_batch", "email_domain_block_ids"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .filter(|value| !value.is_empty())
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                .collect::<Vec<i64>>(),
            _ => {
                web.flash.set(
                    "alert",
                    Value::String(
                        t(
                            &locale,
                            "admin.email_domain_blocks.no_email_domain_block_selected",
                        )
                        .to_owned(),
                    ),
                );
                return Ok(finish_redirect(&mut web, EMAIL_DOMAIN_BLOCKS_PATH));
            }
        };

        let can_destroy = web
            .current
            .as_ref()
            .is_some_and(|current| crate::policies::email_domain_block::destroy(&current.actor()));

        let form = EmailDomainBlockBatch {
            action: params.get("delete").map(|_| "delete".to_owned()),
            current_account_id: Some(account_id),
            email_domain_block_ids: ids,
        };

        match form
            .save(state.writing(), |_| {
                if can_destroy {
                    Ok(())
                } else {
                    Err(AppError::NotPermitted)
                }
            })
            .await
        {
            Ok(()) => {}
            Err(AppError::NotPermitted) | Err(AppError::Forbidden(_)) => {
                web.flash.set(
                    "alert",
                    Value::String(t(&locale, "admin.email_domain_blocks.not_permitted").to_owned()),
                );
            }
            Err(error) => return Err(error),
        }
        Ok(finish_redirect(&mut web, EMAIL_DOMAIN_BLOCKS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn attribute_message(message: &str) -> String {
    message
        .strip_prefix("Domain ")
        .unwrap_or(message)
        .to_owned()
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let domain = query.get("by_domain").filter(|value| !is_blank(value));

    let mut parents = EmailDomainBlockRow::parents(state.reading()).await?;
    parents.sort_by_key(|row| std::cmp::Reverse(row.id));
    if let Some(domain) = domain {
        let matching = EmailDomainBlockRow::matches_domain(state.reading(), domain).await?;
        let ids: Vec<i64> = matching.iter().map(|row| row.id).collect();
        parents.retain(|row| ids.contains(&row.id));
    }

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(parents.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let mut items = Vec::new();
    for parent in parents.iter().skip(offset).take(PER_PAGE as usize) {
        let children = EmailDomainBlockRow::children(state.reading(), parent.id).await?;
        for (record, parent_domain) in std::iter::once((parent, None))
            .chain(children.iter().map(|child| (child, Some(&parent.domain))))
        {
            let attempts = record.attempts_over_week(&mut redis, now).await?;
            items.push(item_view::render(&BlockItem {
                locale: &locale,
                id: record.id,
                domain: &record.domain,
                accounts_path: &web
                    .routes
                    .admin_accounts_email_path(&format!("%@{}", record.domain)),
                parent_domain: parent_domain.map(String::as_str),
                attempts,
                allow_with_approval: record.allow_with_approval,
            }));
        }
    }

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = Vec::new();
        if let Some(domain) = domain {
            pairs.push(("by_domain", Some(domain.clone())));
        }
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(EMAIL_DOMAIN_BLOCKS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let body = index_view::render(&Index {
        locale: &locale,
        search_path: EMAIL_DOMAIN_BLOCKS_PATH,
        batch_path: BATCH_EMAIL_DOMAIN_BLOCKS_PATH,
        authenticity_token: Some(&token),
        domain: domain.map(String::as_str),
        page: &page_number.to_string(),
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, NEW_EMAIL_DOMAIN_BLOCK_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: EMAIL_DOMAIN_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    fields: &Fields,
    errors: &[String],
    resolved: Option<&[String]>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = new_view::render(&New {
        locale: &locale,
        url: EMAIL_DOMAIN_BLOCKS_PATH,
        authenticity_token: Some(&token),
        domain: fields.domain.as_deref(),
        allow_with_approval: fields.allow_with_approval,
        domain_errors: errors,
        error_messages: &messages,
        resolved_records: resolved,
    });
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
            current_path: EMAIL_DOMAIN_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}
