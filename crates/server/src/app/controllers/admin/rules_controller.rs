use axum::extract::{ConnectInfo, Path, State};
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
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::admin::rules::edit::{self as edit_view, Edit};
use crate::app::views::admin::rules::form::{self as form_view, FormFields};
use crate::app::views::admin::rules::index::{self as index_view, Index};
use crate::app::views::admin::rules::new::{self as new_view, New};
use crate::app::views::admin::rules::rule::{self as item_view, Rule as RuleItem};
use crate::app::views::admin::rules::translation_fields::{self as fields_view, TranslationFields};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::rule::{Invalid, Rule, RuleInput, RuleTranslation, Saved, TranslationInput};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const RULES_PATH: &str = "/admin/rules";

pub const NEW_RULE_PATH: &str = "/admin/rules/new";

pub fn rule_path(id: i64) -> String {
    format!("/admin/rules/{id}")
}

pub fn edit_rule_path(id: i64) -> String {
    format!("/admin/rules/{id}/edit")
}

pub fn move_up_rule_path(id: i64) -> String {
    format!("/admin/rules/{id}/move_up")
}

pub fn move_down_rule_path(id: i64) -> String {
    format!("/admin/rules/{id}/move_down")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/rules", get(index).post(create))
        .route("/admin/rules/new", get(new))
        .route("/admin/rules/{id}/edit", get(edit))
        .route(
            "/admin/rules/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
        .route("/admin/rules/{id}/move_up", post(move_up))
        .route("/admin/rules/{id}/move_down", post(move_down))
}

fn resource_params(params: &Parameters) -> Result<RuleInput, AppError> {
    params.require("rule")?;
    let field = |name: &str| {
        params
            .dig(&["rule", name])
            .and_then(crate::vendor::action_controller::to_param_string)
    };

    let mut translations = Vec::new();
    if let Some(Value::Object(map)) = params.dig(&["rule", "translations_attributes"]) {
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
            translations.push(TranslationInput {
                id: text("id").and_then(|value| value.parse().ok()),
                language: text("language"),
                text: text("text"),
                hint: text("hint"),
                destroy: crate::vendor::active_model::truthy(text("_destroy").as_deref()),
            });
        }
    }

    Ok(RuleInput {
        text: field("text"),
        hint: field("hint"),
        priority: field("priority").map(|value| crate::vendor::ruby_coerce::to_i(&value) as i32),
        translations,
    })
}

fn natural_index(key: &str) -> (u8, i64, String) {
    match key.parse::<i64>() {
        Ok(index) => (0, index, String::new()),
        Err(_) => (1, 0, key.to_owned()),
    }
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::rule::index)?;
        render_index(&state, &mut web).await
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
        authorize(&web, crate::policies::rule::create)?;
        render_new(&state, &mut web, &RuleInput::default(), &Invalid::default()).await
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
        let record = Rule::find(state.reading(), id).await?;
        authorize(&web, crate::policies::rule::update)?;

        let input = built_input(&state, &record).await?;
        render_edit(&state, &mut web, id, &input, &Invalid::default()).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn built_input(state: &AppState, record: &Rule) -> AppResult<RuleInput> {
    let translations = record.translations(state.reading()).await?;
    let known = RuleTranslation::languages(state.reading()).await?;

    let mut inputs: Vec<TranslationInput> = translations
        .iter()
        .map(|translation| TranslationInput {
            id: Some(translation.id),
            language: Some(translation.language.clone()),
            text: Some(translation.text.clone()),
            hint: Some(translation.hint.clone()),
            destroy: false,
        })
        .collect();

    for language in known {
        if translations
            .iter()
            .any(|translation| translation.language == language)
        {
            continue;
        }
        inputs.push(TranslationInput {
            id: None,
            language: Some(language),
            text: None,
            hint: None,
            destroy: false,
        });
    }

    Ok(RuleInput {
        text: Some(record.text.clone()),
        hint: Some(record.hint.clone()),
        priority: Some(record.priority),
        translations: inputs,
    })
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
        authorize(&web, crate::policies::rule::create)?;
        let params = Parameters::from_request(request).await?;
        let input = resource_params(&params)?;
        Ok(match Rule::create(state.writing(), &input).await? {
            Saved::Ok(_) => finish_redirect(&mut web, RULES_PATH),
            Saved::Invalid(invalid) => {
                let rendered = render_new(&state, &mut web, &input, &invalid).await;
                finish_page(&mut web, rendered)
            }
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
        let record = Rule::find(state.writing(), id).await?;
        authorize(&web, crate::policies::rule::update)?;
        let input = resource_params(&params)?;
        Ok(match record.update(state.writing(), &input).await {
            Ok(Saved::Ok(_)) => finish_redirect(&mut web, RULES_PATH),
            Ok(Saved::Invalid(invalid)) => {
                let rendered = render_edit(&state, &mut web, id, &input, &invalid).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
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
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = Rule::find(state.writing(), id).await?;
        authorize(&web, crate::policies::rule::destroy)?;
        record.discard(state.writing()).await?;
        Ok(finish_redirect(&mut web, RULES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn move_up(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    move_rule(state, peer, headers, id, -1).await
}

pub async fn move_down(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    move_rule(state, peer, headers, id, 1).await
}

async fn move_rule(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    id: String,
    offset: i64,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = Rule::find(state.writing(), id).await?;
        authorize(&web, crate::policies::rule::update)?;
        record.move_by(state.writing(), offset).await?;
        Ok(finish_redirect(&mut web, RULES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn rule_field_errors(invalid: &Invalid, attribute: &str) -> Vec<String> {
    invalid
        .rule
        .iter()
        .filter(|error| error.attribute() == attribute)
        .map(|error| error.attribute_message())
        .collect()
}

fn translation_field_errors(invalid: &Invalid, index: usize, attribute: &str) -> Vec<String> {
    invalid
        .translations
        .iter()
        .filter(|(position, _)| *position == index)
        .flat_map(|(_, errors)| errors.iter())
        .filter(|error| error.attribute() == attribute)
        .map(|error| error.attribute_message())
        .collect()
}

fn fields_html(locale: &str, input: &RuleInput, invalid: &Invalid) -> String {
    form_view::render(&FormFields {
        locale,
        text: input.text.as_deref(),
        hint: input.hint.as_deref(),
        text_errors: &rule_field_errors(invalid, "text"),
        hint_errors: &rule_field_errors(invalid, "hint"),
    })
}

fn language_collection(locale: &str) -> Vec<(String, String)> {
    let generic_none = crate::app::lib::admin::metrics::Labels::for_locale(locale).generic_none;
    crate::app::helpers::settings_helper::ui_languages(&crate::config::i18n::AVAILABLE_LOCALES)
        .into_iter()
        .map(|language| {
            (
                format!(
                    "{} ({})",
                    crate::app::helpers::languages_helper::native_locale_name(
                        Some(&language),
                        generic_none
                    ),
                    crate::app::helpers::languages_helper::standard_locale_name(
                        Some(&language),
                        generic_none
                    )
                ),
                language,
            )
        })
        .collect()
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_update = crate::policies::rule::update(&actor);
    let can_destroy = crate::policies::rule::destroy(&actor);
    let can_create = crate::policies::rule::create(&actor);

    let rules = Rule::ordered(state.reading()).await?;
    let last = rules.len().saturating_sub(1);

    let items: Vec<String> = rules
        .iter()
        .enumerate()
        .map(|(position, rule)| {
            let move_up_link = if can_update && position != 0 {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "arrow_upward",
                    t(&locale, "admin.rules.move_up"),
                    &move_up_rule_path(rule.id),
                    &[("method", "post")],
                )
            } else {
                String::new()
            };
            let move_down_link = if can_update && position != last {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "arrow_downward",
                    t(&locale, "admin.rules.move_down"),
                    &move_down_rule_path(rule.id),
                    &[("method", "post")],
                )
            } else {
                String::new()
            };
            let delete_link = if can_destroy {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "delete",
                    t(&locale, "admin.rules.delete"),
                    &rule_path(rule.id),
                    &[
                        ("method", "delete"),
                        ("data-confirm", t(&locale, "admin.accounts.are_you_sure")),
                    ],
                )
            } else {
                String::new()
            };

            item_view::render(&RuleItem {
                position: position + 1,
                text: &rule.text,
                hint: &rule.hint,
                edit_path: &edit_rule_path(rule.id),
                move_up_link: &move_up_link,
                delete_link: &delete_link,
                move_down_link: &move_down_link,
            })
        })
        .collect();

    let body = index_view::render(&Index {
        locale: &locale,
        items: &items,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, can_create, NEW_RULE_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: RULES_PATH.to_owned(),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    input: &RuleInput,
    invalid: &Invalid,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, invalid.count(), &[]);
    let body = new_view::render(&New {
        locale: &locale,
        url: RULES_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        fields: &fields_html(&locale, input, invalid),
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
            current_path: RULES_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    input: &RuleInput,
    invalid: &Invalid,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let languages = language_collection(&locale);

    let rows: Vec<String> = input
        .translations
        .iter()
        .enumerate()
        .map(|(index, translation)| {
            fields_view::render(&TranslationFields {
                locale: &locale,
                index: &index.to_string(),
                id: translation.id,
                language: translation.language.as_deref(),
                text: translation.text.as_deref(),
                hint: translation.hint.as_deref(),
                languages: &languages,
                language_errors: &translation_field_errors(invalid, index, "language"),
                text_errors: &translation_field_errors(invalid, index, "text"),
                hint_errors: &[],
                assets: &state.web.assets,
            })
        })
        .collect();

    let template = fields_view::render(&TranslationFields {
        locale: &locale,
        index: "new_translations",
        id: None,
        language: None,
        text: None,
        hint: None,
        languages: &languages,
        language_errors: &[],
        text_errors: &[],
        hint_errors: &[],
        assets: &state.web.assets,
    });

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, invalid.count(), &[]);
    let body = edit_view::render(&Edit {
        locale: &locale,
        url: &rule_path(id),
        authenticity_token: Some(&token),
        persisted_id: id,
        error_messages: &messages,
        fields: &fields_html(&locale, input, invalid),
        translation_rows: &rows,
        add_translation_link: &edit_view::add_translation_link(
            &locale,
            &state.web.assets,
            &template,
        ),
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
            current_path: RULES_PATH.to_owned(),
        },
    )
    .await
}
