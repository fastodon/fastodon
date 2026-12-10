use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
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
use crate::app::views::admin::username_blocks::edit::{self as edit_view, Edit};
use crate::app::views::admin::username_blocks::form::{self as form_view, FormFields};
use crate::app::views::admin::username_blocks::index::{self as index_view, Index};
use crate::app::views::admin::username_blocks::new::{self as new_view, New};
use crate::app::views::admin::username_blocks::username_block::{
    self as item_view, UsernameBlock as BlockItem,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::form::username_block_batch::UsernameBlockBatch;
use crate::models::username_block::{self, Error as BlockError, UsernameBlock};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const USERNAME_BLOCKS_PATH: &str = "/admin/username_blocks";

pub const NEW_USERNAME_BLOCK_PATH: &str = "/admin/username_blocks/new";

pub const BATCH_USERNAME_BLOCKS_PATH: &str = "/admin/username_blocks/batch";

pub const PER_PAGE: i64 = 40;

pub fn username_block_path(id: i64) -> String {
    format!("/admin/username_blocks/{id}")
}

pub fn edit_username_block_path(id: i64) -> String {
    format!("/admin/username_blocks/{id}/edit")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/username_blocks", get(index).post(create))
        .route("/admin/username_blocks/new", get(new))
        .route("/admin/username_blocks/batch", post(batch))
        .route("/admin/username_blocks/{id}/edit", get(edit))
        .route(
            "/admin/username_blocks/{id}",
            axum::routing::patch(update).put(update),
        )
}

struct Fields {
    username: Option<String>,
    comparison: String,
    allow_with_approval: bool,
}

impl Fields {
    fn blank() -> Self {
        Self {
            username: None,
            comparison: "equals".to_owned(),
            allow_with_approval: false,
        }
    }

    fn from_record(record: &UsernameBlock) -> Self {
        Self {
            username: Some(record.username.clone()),
            comparison: record.comparison().to_owned(),
            allow_with_approval: record.allow_with_approval,
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("username_block")?;
        let field = |name: &str| {
            params
                .dig(&["username_block", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        Ok(Self {
            username: field("username"),
            comparison: field("comparison").unwrap_or_else(|| "equals".to_owned()),
            allow_with_approval: crate::vendor::active_model::truthy(
                field("allow_with_approval").as_deref(),
            ),
        })
    }
}

fn error_message(error: BlockError) -> String {
    let kind = match error {
        BlockError::UsernameBlank => "blank",
        BlockError::UsernameTaken => "taken",
    };
    crate::app::lib::validation_error_formatter::Entry::new("username_block", "username", kind)
        .message(&crate::app::lib::validation_error_formatter::current_locale())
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
        authorize(&web, crate::policies::username_block::index)?;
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
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::username_block::create)?;
        render_new(&state, &mut web, &Fields::blank(), &[]).await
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = UsernameBlock::find(state.reading(), id).await?;
        authorize(&web, crate::policies::username_block::update)?;
        render_edit(&state, &mut web, id, &Fields::from_record(&record), &[]).await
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
        let account_id = authorize(&web, crate::policies::username_block::create)?;
        let params = Parameters::from_request(request).await?;
        let fields = Fields::from_params(&params)?;

        let saved = username_block::create(
            state.writing(),
            fields.username.as_deref().unwrap_or_default(),
            username_block::exact_from_comparison(&fields.comparison),
            fields.allow_with_approval,
        )
        .await;
        Ok(match saved {
            Ok(Ok(record)) => {
                let target = LogTarget {
                    target_type: Some("UsernameBlock".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.username.clone()),
                    ..LogTarget::default()
                };
                log_action(state.writing(), account_id, "create", target).await?;
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.username_blocks.created_msg").to_owned()),
                );
                finish_redirect(&mut web, USERNAME_BLOCKS_PATH)
            }
            Ok(Err(error)) => {
                let errors = vec![error_message(error)];
                let rendered = render_new(&state, &mut web, &fields, &errors).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        UsernameBlock::find(state.writing(), id).await?;
        let account_id = authorize(&web, crate::policies::username_block::update)?;
        let fields = Fields::from_params(&params)?;

        let saved = username_block::update(
            state.writing(),
            id,
            fields.username.as_deref().unwrap_or_default(),
            username_block::exact_from_comparison(&fields.comparison),
            fields.allow_with_approval,
        )
        .await;
        Ok(match saved {
            Ok(Ok(record)) => {
                let target = LogTarget {
                    target_type: Some("UsernameBlock".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.username.clone()),
                    ..LogTarget::default()
                };
                log_action(state.writing(), account_id, "update", target).await?;
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.username_blocks.updated_msg").to_owned()),
                );
                finish_redirect(&mut web, USERNAME_BLOCKS_PATH)
            }
            Ok(Err(error)) => {
                let errors = vec![error_message(error)];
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
        let account_id = authorize(&web, crate::policies::username_block::index)?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();

        let ids = match params.dig(&["form_username_block_batch", "username_block_ids"]) {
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
                        t(&locale, "admin.username_blocks.no_username_block_selected").to_owned(),
                    ),
                );
                return Ok(finish_redirect(&mut web, USERNAME_BLOCKS_PATH));
            }
        };

        let can_destroy = web
            .current
            .as_ref()
            .is_some_and(|current| crate::policies::username_block::destroy(&current.actor()));

        let form = UsernameBlockBatch {
            action: params.get("delete").map(|_| "delete".to_owned()),
            current_account_id: Some(account_id),
            username_block_ids: ids,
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
                    Value::String(t(&locale, "admin.username_blocks.not_permitted").to_owned()),
                );
            }
            Err(error) => return Err(error),
        }
        Ok(finish_redirect(&mut web, USERNAME_BLOCKS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn fields_html(locale: &str, fields: &Fields, errors: &[String]) -> String {
    form_view::render(&FormFields {
        locale,
        username: fields.username.as_deref(),
        comparison: &fields.comparison,
        allow_with_approval: fields.allow_with_approval,
        username_errors: errors,
    })
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let all = username_block::order_by_username(state.reading()).await?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(all.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let items: Vec<String> = all
        .iter()
        .skip(offset)
        .take(PER_PAGE as usize)
        .map(|record| {
            item_view::render(&BlockItem {
                locale: &locale,
                id: record.id,
                username: &record.username,
                exact: record.exact,
                allow_with_approval: record.allow_with_approval,
                edit_path: &edit_username_block_path(record.id),
            })
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(USERNAME_BLOCKS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let body = index_view::render(&Index {
        locale: &locale,
        batch_path: BATCH_USERNAME_BLOCKS_PATH,
        authenticity_token: Some(&token),
        page: &page_number.to_string(),
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, NEW_USERNAME_BLOCK_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: USERNAME_BLOCKS_PATH.to_owned(),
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
        url: USERNAME_BLOCKS_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        fields: &fields_html(&locale, fields, errors),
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
            current_path: USERNAME_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = edit_view::render(&Edit {
        locale: &locale,
        url: &username_block_path(id),
        authenticity_token: Some(&token),
        persisted_id: id,
        error_messages: &messages,
        fields: &fields_html(&locale, fields, errors),
    });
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
            current_path: USERNAME_BLOCKS_PATH.to_owned(),
        },
    )
    .await
}
