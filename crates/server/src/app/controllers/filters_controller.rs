use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::{json, Map, Value};

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::disputes::base_controller::{begin, finish_html, finish_page};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::filters::edit::{self as edit_view, Edit};
use crate::app::views::filters::filter::{self as filter_view, Filter};
use crate::app::views::filters::filter_fields::{self as fields_view, FilterFields};
use crate::app::views::filters::index::{self as index_view, Index};
use crate::app::views::filters::keyword_fields::{self as keyword_view, KeywordFields};
use crate::app::views::filters::new::{self as new_view, New};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::custom_filter::FilterRecord;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const FILTERS_PATH: &str = "/filters";

pub const NEW_FILTER_PATH: &str = "/filters/new";

pub const KEYWORDS_LIMIT: usize = 5;

pub fn edit_path(id: i64) -> String {
    format!("/filters/{id}/edit")
}

pub fn filter_path(id: i64) -> String {
    format!("/filters/{id}")
}

pub fn statuses_path(id: i64) -> String {
    format!("/filters/{id}/statuses")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/filters", get(index).post(create))
        .route("/filters/new", get(new))
        .route("/filters/{id}/edit", get(edit))
        .route(
            "/filters/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_index(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let form = Form::blank();
    let rendered = render_new(&state, &mut web, &form, &[]).await;
    finish_page(&mut web, rendered)
}

pub async fn edit(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;

        let record =
            FilterRecord::find_for_account(state.reading(), current.user.account_id, id).await?;
        let form = Form::from_record(&record);
        let rendered = render_edit(&state, &mut web, id, &form, &[]).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let params = Parameters::from_request(request).await?;

        let form = Form::from_params(&params);
        let mut redis = state.redis.clone();
        Ok(
            match FilterRecord::create(
                state.writing(),
                &mut redis,
                current.user.account_id,
                &form.to_json(),
            )
            .await
            {
                Ok(_) => web.redirect_to(FILTERS_PATH),
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered = render_new(&state, &mut web, &form, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;

        let record =
            FilterRecord::find_for_account(state.writing(), current.user.account_id, id).await?;

        let form = Form::from_params(&params);
        let mut redis = state.redis.clone();
        Ok(
            match record
                .update(state.writing(), &mut redis, &form.to_json())
                .await
            {
                Ok(_) => web.redirect_to(FILTERS_PATH),
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered = render_edit(&state, &mut web, id, &form, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;

        let record =
            FilterRecord::find_for_account(state.writing(), current.user.account_id, id).await?;
        let mut redis = state.redis.clone();
        record.destroy(state.writing(), &mut redis).await?;
        Ok(web.redirect_to(FILTERS_PATH))
    }
    .await;
    web.respond(result)
}

pub struct KeywordForm {
    pub id: Option<i64>,
    pub keyword: Option<String>,
    pub whole_word: bool,
    pub destroy: bool,
}

pub struct Form {
    pub title: Option<String>,
    pub expires_in: Option<i64>,
    pub context: Vec<String>,
    pub filter_action: String,
    pub keywords: Vec<KeywordForm>,
}

impl Form {
    /// `custom_filters.build(action: :warn)` plus `keywords.build`: the `phrase` and
    /// `keyword` columns default to "".
    pub fn blank() -> Self {
        Self {
            title: Some(String::new()),
            expires_in: None,
            context: Vec::new(),
            filter_action: "warn".to_owned(),
            keywords: vec![KeywordForm {
                id: None,
                keyword: Some(String::new()),
                whole_word: true,
                destroy: false,
            }],
        }
    }

    pub fn from_record(record: &FilterRecord) -> Self {
        Self {
            title: Some(record.filter.phrase.clone()),
            expires_in: record
                .filter
                .expires_at
                .map(|expires_at| (expires_at - record.filter.created_at).num_seconds()),
            context: record.filter.context.clone(),
            filter_action: record.filter.filter_action().name().to_owned(),
            keywords: record
                .keywords
                .iter()
                .map(|keyword| KeywordForm {
                    id: Some(keyword.id),
                    keyword: Some(keyword.keyword.clone()),
                    whole_word: keyword.whole_word,
                    destroy: false,
                })
                .collect(),
        }
    }

    pub fn from_params(params: &Parameters) -> Self {
        let field = |name: &str| {
            params
                .dig(&["custom_filter", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };

        let context = match params.dig(&["custom_filter", "context"]) {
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

        let mut keywords = Vec::new();
        if let Some(Value::Object(map)) = params.dig(&["custom_filter", "keywords_attributes"]) {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|left| natural_index(left.0));
            for (_, entry) in entries {
                let Some(entry) = entry.as_object() else {
                    continue;
                };
                let text = |key: &str| {
                    entry
                        .get(key)
                        .and_then(crate::vendor::action_controller::to_param_string)
                };
                keywords.push(KeywordForm {
                    id: text("id").and_then(|value| value.parse().ok()),
                    keyword: text("keyword"),
                    whole_word: crate::vendor::active_model::truthy(text("whole_word").as_deref()),
                    destroy: crate::vendor::active_model::truthy(text("_destroy").as_deref()),
                });
            }
        }

        Self {
            title: field("title"),
            expires_in: field("expires_in")
                .filter(|value| !is_blank(value))
                .map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            context,
            filter_action: field("filter_action").unwrap_or_else(|| "warn".to_owned()),
            keywords,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "title".to_owned(),
            Value::String(self.title.clone().unwrap_or_default()),
        );
        map.insert(
            "context".to_owned(),
            Value::Array(
                self.context
                    .iter()
                    .map(|value| Value::String(value.clone()))
                    .collect(),
            ),
        );
        map.insert(
            "filter_action".to_owned(),
            Value::String(self.filter_action.clone()),
        );
        map.insert(
            "expires_in".to_owned(),
            match self.expires_in {
                Some(seconds) => Value::from(seconds),
                None => Value::Null,
            },
        );
        map.insert(
            "keywords_attributes".to_owned(),
            Value::Array(
                self.keywords
                    .iter()
                    .map(|keyword| {
                        json!({
                            "id": keyword.id,
                            "keyword": keyword.keyword.clone().unwrap_or_default(),
                            "whole_word": keyword.whole_word,
                            "_destroy": keyword.destroy,
                        })
                    })
                    .collect(),
            ),
        );
        Value::Object(map)
    }
}

fn natural_index(key: &str) -> (u8, i64, String) {
    match key.parse::<i64>() {
        Ok(index) => (0, index, String::new()),
        Err(_) => (1, 0, key.to_owned()),
    }
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let mut records = FilterRecord::for_account(state.reading(), current.user.account_id).await?;
    records.sort_by(|left, right| left.filter.phrase.cmp(&right.filter.phrase));

    let now = chrono::Utc::now().naive_utc();

    let rendered: Vec<String> = records
        .iter()
        .map(|record| {
            let id = record.filter.id;
            let expired = record
                .filter
                .expires_at
                .is_some_and(|expires_at| expires_at < now);
            let keywords: Vec<&str> = record
                .keywords
                .iter()
                .map(|keyword| keyword.keyword.as_str())
                .collect();
            let summary = crate::app::helpers::filters_helper::filter_keywords(&keywords);
            let expires_title = record
                .filter
                .expires_at
                .map(|expires_at| {
                    crate::app::views::views_i18n::t_with(
                        &locale,
                        "filters.index.expires_on",
                        &[(
                            "date",
                            &crate::vendor::ruby_datetime::localized_datetime(expires_at, &locale),
                        )],
                    )
                })
                .unwrap_or_default();
            let distance = record
                .filter
                .expires_at
                .map(|expires_at| {
                    crate::vendor::distance_in_words::distance_of_time_in_words_to_now(
                        expires_at, now, &locale,
                    )
                })
                .unwrap_or_default();

            let edit_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "edit",
                t(&locale, "filters.edit.title"),
                &edit_path(id),
                &[],
            );
            let delete_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(&locale, "filters.index.delete"),
                &filter_path(id),
                &[
                    ("method", "delete"),
                    ("data-confirm", t(&locale, "admin.accounts.are_you_sure")),
                ],
            );

            filter_view::render(&Filter {
                locale: &locale,
                title: &record.filter.phrase,
                edit_path: &edit_path(id),
                delete_path: &filter_path(id),
                expired,
                expires: record.filter.expires_at.is_some(),
                expires_at_title: &expires_title,
                expires_distance: &distance,
                keyword_count: record.keywords.len() as i64,
                keywords: &summary,
                status_count: record.statuses.len() as i64,
                contexts: &contexts_label(&locale, &record.filter.context),
                assets: &state.web.assets,
                edit_link: &edit_link,
                delete_link: &delete_link,
            })
        })
        .collect();

    let body = index_view::render(&Index {
        locale: &locale,
        filters: &rendered,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, NEW_FILTER_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: FILTERS_PATH.to_owned(),
        },
    )
    .await
}

fn contexts_label(locale: &str, context: &[String]) -> String {
    context
        .iter()
        .map(|value| t(locale, &format!("filters.contexts.{value}")).to_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

async fn build_fields(
    state: &AppState,
    web: &mut Web,
    form: &Form,
    filter_id: Option<i64>,
    has_statuses: bool,
    errors: &[String],
) -> AppResult<String> {
    let locale = web.locale();
    let add_symbol =
        crate::app::helpers::application_helper::material_symbol(&state.web.assets, "add");

    let rows: String = form
        .keywords
        .iter()
        .enumerate()
        .map(|(index, keyword)| {
            keyword_view::render(&KeywordFields {
                locale: &locale,
                index: &index.to_string(),
                id: keyword.id,
                keyword: keyword.keyword.as_deref(),
                whole_word: keyword.whole_word,
                keyword_errors: &[],
                assets: &state.web.assets,
            })
        })
        .collect();

    // Cocoon renders the template row from a new `CustomFilterKeyword` (keyword "").
    let template = keyword_view::render(&KeywordFields {
        locale: &locale,
        index: NEW_KEYWORD_INDEX,
        id: None,
        keyword: Some(""),
        whole_word: true,
        keyword_errors: &[],
        assets: &state.web.assets,
    });

    let add_link = format!(
        "<a class=\"table-action-link add_fields\" data-association-insertion-node=\".keywords-table tbody\" \
         data-association-insertion-method=\"append\" data-association=\"keyword\" \
         data-associations=\"keywords\" data-association-insertion-template=\"{}\" href=\"#\">{add_symbol}{}\n</a>",
        crate::vendor::action_view::escape_once_html(&template),
        crate::vendor::action_view::escape_once_html(t(&locale, "filters.edit.add_keyword"))
    );

    let statuses = filter_id.map(statuses_path).unwrap_or_default();

    Ok(fields_view::render(&FilterFields {
        locale: &locale,
        title: form.title.as_deref(),
        expires_in: form.expires_in,
        context: &form.context,
        filter_action: &form.filter_action,
        has_statuses,
        statuses_path: &statuses,
        keyword_rows: &rows,
        add_keyword_link: &add_link,
        title_errors: errors,
        context_errors: &[],
    }))
}

pub const NEW_KEYWORD_INDEX: &str = "new_keywords";

async fn render_new(
    state: &AppState,
    web: &mut Web,
    form: &Form,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let fields = build_fields(state, web, form, None, false, errors).await?;
    let token = web.csrf_token();

    let body = new_view::render(&New {
        locale: &locale,
        url: FILTERS_PATH,
        authenticity_token: Some(&token),
        fields: &fields,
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
            current_path: NEW_FILTER_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    form: &Form,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let record =
        FilterRecord::find_for_account(state.reading(), current.user.account_id, id).await?;
    let fields = build_fields(
        state,
        web,
        form,
        Some(id),
        !record.statuses.is_empty(),
        errors,
    )
    .await?;
    let token = web.csrf_token();

    let body = edit_view::render(&Edit {
        locale: &locale,
        url: &filter_path(id),
        authenticity_token: Some(&token),
        persisted_id: id,
        fields: &fields,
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
            current_path: edit_path(id),
        },
    )
    .await
}
