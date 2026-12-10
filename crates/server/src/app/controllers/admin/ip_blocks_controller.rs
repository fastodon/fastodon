use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::ip_blocks::index::{self as index_view, Index};
use crate::app::views::admin::ip_blocks::ip_block::{self as item_view, IpBlock as IpBlockItem};
use crate::app::views::admin::ip_blocks::new::{self as new_view, New};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::form::ip_block_batch::IpBlockBatch;
use crate::models::ip_block::{IpBlock, Severity};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const IP_BLOCKS_PATH: &str = "/admin/ip_blocks";

pub const NEW_IP_BLOCK_PATH: &str = "/admin/ip_blocks/new";

pub const BATCH_IP_BLOCKS_PATH: &str = "/admin/ip_blocks/batch";

pub const PER_PAGE: i64 = 40;

pub const DEFAULT_EXPIRES_IN: i64 = 31_556_952;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ip_blocks", get(index).post(create))
        .route("/admin/ip_blocks/new", get(new))
        .route("/admin/ip_blocks/batch", post(batch))
}

struct Fields {
    ip: Option<String>,
    severity: Option<String>,
    comment: Option<String>,
    expires_in: Option<i64>,
}

impl Fields {
    fn blank() -> Self {
        Self {
            ip: Some(String::new()),
            severity: Some(Severity::NoAccess.name().to_owned()),
            comment: None,
            expires_in: Some(DEFAULT_EXPIRES_IN),
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("ip_block")?;
        let field = |name: &str| {
            params
                .dig(&["ip_block", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        Ok(Self {
            ip: field("ip"),
            severity: field("severity"),
            comment: field("comment"),
            expires_in: field("expires_in")
                .filter(|value| !is_blank(value))
                .map(|value| crate::vendor::ruby_coerce::to_i(&value)),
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
        authorize(&web, crate::policies::ip_block::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        // `filter_by_ip` runs `IPAddr.new(params[:ip])`; its `InvalidAddressError` is rescued
        // by `invalid_ip_query`.
        if let Some(ip) = query.get("ip").filter(|value| !is_blank(value)) {
            if crate::vendor::cidr::Cidr::parse_ipaddr(ip).is_err() {
                let locale = web.locale();
                web.flash.set(
                    "alert",
                    Value::String(t(&locale, "admin.ip_blocks.format_error").to_owned()),
                );
                return Ok(finish_redirect(&mut web, IP_BLOCKS_PATH));
            }
        }
        let rendered = render_index(&state, &mut web, &query).await;
        Ok(finish_page(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::ip_block::create)?;
        render_new(&state, &mut web, &Fields::blank(), &[]).await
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
        let account_id = authorize(&web, crate::policies::ip_block::create)?;
        let params = Parameters::from_request(request).await?;
        let fields = Fields::from_params(&params)?;

        let cidr = fields
            .ip
            .as_deref()
            .filter(|value| !is_blank(value))
            .and_then(|value| crate::vendor::cidr::Cidr::parse(value).ok());
        let severity = fields
            .severity
            .as_deref()
            .and_then(Severity::from_name)
            .map(Severity::value);

        let record = IpBlock::create(
            state.writing(),
            cidr,
            severity,
            fields.comment.as_deref().unwrap_or_default(),
            fields.expires_in,
        )
        .await;
        Ok(match record {
            Ok(record) => {
                let target = LogTarget {
                    target_type: Some("IpBlock".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.to_log_human_identifier()),
                    ..LogTarget::default()
                };
                log_action(state.writing(), account_id, "create", target).await?;
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.ip_blocks.created_msg").to_owned()),
                );
                finish_redirect(&mut web, IP_BLOCKS_PATH)
            }
            Err(AppError::Validation(message)) => {
                let errors = vec![attribute_message(&message)];
                let rendered = render_new(&state, &mut web, &fields, &errors).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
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
        let account_id = authorize(&web, crate::policies::ip_block::index)?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();

        let ids = match params.dig(&["form_ip_block_batch", "ip_block_ids"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .filter(|value| !value.is_empty())
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                .collect::<Vec<i64>>(),
            _ => {
                web.flash.set(
                    "alert",
                    Value::String(t(&locale, "admin.ip_blocks.no_ip_block_selected").to_owned()),
                );
                return Ok(finish_redirect(&mut web, IP_BLOCKS_PATH));
            }
        };

        let form = IpBlockBatch {
            action: params.get("delete").map(|_| "delete".to_owned()),
            current_account_id: Some(account_id),
            ip_block_ids: ids,
        };

        let can_destroy = web
            .current
            .as_ref()
            .is_some_and(|current| crate::policies::ip_block::destroy(&current.actor()));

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
                    Value::String(t(&locale, "admin.custom_emojis.not_permitted").to_owned()),
                );
            }
            Err(error) => return Err(error),
        }
        Ok(finish_redirect(&mut web, IP_BLOCKS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn attribute_message(message: &str) -> String {
    for prefix in ["Ip ", "Severity ", "Comment "] {
        if let Some(rest) = message.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    message.to_owned()
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_create = crate::policies::ip_block::create(&actor);
    let can_destroy = crate::policies::ip_block::destroy(&actor);

    let ip = query.get("ip").filter(|value| !value.is_empty());
    let all = match ip.filter(|value| !is_blank(value)) {
        Some(ip) => IpBlock::overlapping_with(state.reading(), ip).await?,
        None => IpBlock::order_by_ip(state.reading()).await?,
    };
    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(all.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;
    let rows: Vec<&IpBlock> = all.iter().skip(offset).take(PER_PAGE as usize).collect();

    let items: Vec<String> = rows
        .iter()
        .map(|record| {
            let cidr = record.to_cidr();
            let severity = record.severity().map(Severity::name).unwrap_or_default();
            item_view::render(&IpBlockItem {
                id: record.id,
                cidr: &cidr,
                accounts_path: &web.routes.admin_accounts_path(Some(&cidr)),
                comment: Some(record.comment.as_str()),
                severity_label: &item_view::severity_label(&locale, severity),
            })
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = Vec::new();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        if let Some(ip) = ip {
            pairs.push(("ip", Some(ip.clone())));
        }
        crate::config::routes::with_query(IP_BLOCKS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let body = index_view::render(&Index {
        locale: &locale,
        index_path: IP_BLOCKS_PATH,
        batch_path: BATCH_IP_BLOCKS_PATH,
        authenticity_token: Some(&token),
        page: &page_number.to_string(),
        ip: ip.map(String::as_str),
        can_destroy,
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, can_create, NEW_IP_BLOCK_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: IP_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = new_view::render(&New {
        locale: &locale,
        url: IP_BLOCKS_PATH,
        authenticity_token: Some(&token),
        ip: fields.ip.as_deref(),
        expires_in: fields.expires_in,
        severity: fields.severity.as_deref(),
        comment: fields.comment.as_deref(),
        ip_errors: errors,
        error_messages: &messages,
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
            current_path: IP_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}
