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
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::custom_emojis::custom_emoji::{
    self as item_view, CustomEmoji as EmojiItem,
};
use crate::app::views::admin::custom_emojis::index::{self as index_view, Batch, Index};
use crate::app::views::admin::custom_emojis::new::{self as new_view, New};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::concerns::attachmentable::Storage;
use crate::models::custom_emoji::{CustomEmojiRow, NewCustomEmoji};
use crate::models::form::custom_emoji_batch::CustomEmojiBatch;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CUSTOM_EMOJIS_PATH: &str = "/admin/custom_emojis";

pub const NEW_CUSTOM_EMOJI_PATH: &str = "/admin/custom_emojis/new";

pub const BATCH_CUSTOM_EMOJIS_PATH: &str = "/admin/custom_emojis/batch";

pub const PER_PAGE: i64 = 40;

pub const BUTTONS: [(&str, &str, &str); 7] = [
    ("update", "save", "generic.save_changes"),
    ("list", "visibility", "admin.custom_emojis.list"),
    ("unlist", "visibility_off", "admin.custom_emojis.unlist"),
    (
        "enable",
        "radio_button_checked",
        "admin.custom_emojis.enable",
    ),
    (
        "disable",
        "radio_button_unchecked",
        "admin.custom_emojis.disable",
    ),
    ("delete", "close", "admin.custom_emojis.delete"),
    ("copy", "content_copy", "admin.custom_emojis.copy"),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/custom_emojis", get(index).post(create))
        .route("/admin/custom_emojis/new", get(new))
        .route("/admin/custom_emojis/batch", post(batch))
}

fn ordered(query: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = query
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    pairs
}

/// `FILTER_FIELDS`: the search form's text fields.
const FILTER_FIELDS: [&str; 2] = ["shortcode", "by_domain"];

/// `LOCAL_FILTER_FIELDS`: local emoji have no domain to search by.
const LOCAL_FILTER_FIELDS: [&str; 1] = ["shortcode"];

/// `#normalize_filter_params`: `local` wins over `remote` and drops `by_domain`; a domain
/// search implies `remote`. The pairs come back sorted, as `to_query` writes them.
fn normalize_filter_params(mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut delete = |key: &str| {
        pairs
            .iter()
            .position(|(name, _)| name == key)
            .map(|index| pairs.remove(index).1)
    };
    let local = delete("local").as_deref() == Some("1");
    let remote = delete("remote").as_deref() == Some("1");
    if local {
        pairs.push(("local".to_owned(), "1".to_owned()));
        pairs.retain(|(key, _)| key != "by_domain");
    } else if remote || lookup(&pairs, "by_domain").is_some_and(|value| !is_blank(value)) {
        pairs.push(("remote".to_owned(), "1".to_owned()));
    }
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    pairs
}

/// `#filter_fields`.
fn filter_fields(params: &[(String, String)]) -> &'static [&'static str] {
    if lookup(params, "local") == Some("1") {
        &LOCAL_FILTER_FIELDS
    } else {
        &FILTER_FIELDS
    }
}

fn filter_params(params: &[(String, String)]) -> Vec<(String, String)> {
    params
        .iter()
        .filter(|(key, _)| {
            key == "page"
                || crate::models::record_filters::custom_emoji::KEYS.contains(&key.as_str())
        })
        .cloned()
        .collect()
}

fn lookup<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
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
        authorize(&web, crate::policies::custom_emoji::index)?;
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
        authorize(&web, crate::policies::custom_emoji::create)?;
        // `CustomEmoji.new`: the shortcode column defaults to "".
        render_new(&state, &mut web, Some(""), &[]).await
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
        let account_id = authorize(&web, crate::policies::custom_emoji::create)?;
        let params = Parameters::from_request(request).await?;
        params.require("custom_emoji")?;

        let shortcode = params
            .dig(&["custom_emoji", "shortcode"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .unwrap_or_default();
        let visible_in_picker = crate::vendor::active_model::cast(
            params
                .dig(&["custom_emoji", "visible_in_picker"])
                .and_then(crate::vendor::action_controller::to_param_string)
                .as_deref(),
        )
        .unwrap_or(true);

        let mut new = NewCustomEmoji {
            shortcode: shortcode.clone(),
            domain: None,
            category_id: None,
            disabled: false,
            visible_in_picker,
            image_content_type: None,
            image_file_name: None,
            image_file_size: None,
            image_remote_url: None,
            image_storage_schema_version: None,
            image_updated_at: None,
            uri: None,
        };

        let staging = match tempfile::tempdir() {
            Ok(staging) => staging,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        let mut upload = None;
        if let Some(file) = params.file("custom_emoji[image]") {
            let path = staging.path().join(&file.original_filename);
            if let Err(error) = tokio::fs::write(&path, &file.bytes).await {
                return Err(AppError::Internal(error.to_string()));
            }
            match crate::models::concerns::attachmentable::prepare_attachment_detached(
                &path,
                &file.original_filename,
                &file.content_type,
                false,
            )
            .await
            {
                Ok(prepared) => {
                    new.image_file_name = Some(prepared.file_name);
                    new.image_content_type = Some(prepared.content_type);
                    new.image_file_size = Some(prepared.file_size);
                    upload = Some((
                        path,
                        file.original_filename.clone(),
                        file.content_type.clone(),
                    ));
                }
                Err(error) => {
                    let errors = vec![attachment_message(&error)];
                    let rendered = render_new(&state, &mut web, Some(&shortcode), &errors).await;
                    return Ok(finish_page(&mut web, rendered));
                }
            }
        }

        let errors = new.errors_for(state.reading()).await?;
        let Some((path, name, content_type)) = upload.filter(|_| errors.is_empty()) else {
            let rendered = render_new(&state, &mut web, Some(&shortcode), &errors).await;
            return Ok(finish_page(&mut web, rendered));
        };

        let runtime = state.runtime.clone();
        let store = match runtime.storage_backend() {
            Ok(store) => store,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        let storage = Storage {
            options: &runtime.renderer.paperclip,
            store: &store,
        };
        let mut redis = state.redis.clone();

        let created = CustomEmojiRow::create_from_upload(
            state.writing(),
            &mut redis,
            new,
            &crate::models::custom_emoji::ImageUpload {
                path: &path,
                original_file_name: &name,
                claimed_content_type: &content_type,
            },
            &storage,
        )
        .await;
        Ok(match created {
            Ok(record) => {
                let target = LogTarget {
                    target_type: Some("CustomEmoji".to_owned()),
                    target_id: Some(record.id),
                    human_identifier: Some(record.shortcode.clone()),
                    route_param: None,
                    permalink: None,
                };
                log_action(state.writing(), account_id, "create", target).await?;
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    Value::String(t(&locale, "admin.custom_emojis.created_msg").to_owned()),
                );
                finish_redirect(&mut web, CUSTOM_EMOJIS_PATH)
            }
            Err(error) => {
                let errors = vec![error.to_string()];
                let rendered = render_new(&state, &mut web, Some(&shortcode), &errors).await;
                finish_page(&mut web, rendered)
            }
        })
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn batch(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = authorize(&web, crate::policies::custom_emoji::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let locale = web.locale();

        let mut merged = ordered(&query);
        for key in
            std::iter::once(&"page").chain(crate::models::record_filters::custom_emoji::KEYS.iter())
        {
            if merged.iter().any(|(name, _)| name == key) {
                continue;
            }
            if let Some(value) = params
                .get(key)
                .and_then(crate::vendor::action_controller::to_param_string)
            {
                merged.push(((*key).to_owned(), value));
            }
        }
        // `before_action :normalize_filter_params`, then `#filter_params`.
        let carried = filter_params(&normalize_filter_params(merged));
        let redirect = crate::config::routes::with_query(
            CUSTOM_EMOJIS_PATH,
            &carried
                .iter()
                .map(|(key, value)| (key.as_str(), Some(value.clone())))
                .collect::<Vec<_>>(),
        );

        let action = BUTTONS
            .iter()
            .map(|(name, _, _)| *name)
            .find(|name| params.get(name).is_some())
            .map(str::to_owned);

        if params.require("form_custom_emoji_batch").is_err() {
            web.flash.set(
                "alert",
                Value::String(t(&locale, "admin.custom_emojis.no_emoji_selected").to_owned()),
            );
            return Ok(finish_redirect(&mut web, &redirect));
        }

        let field = |name: &str| {
            params
                .dig(&["form_custom_emoji_batch", name])
                .and_then(crate::vendor::action_controller::to_param_string)
                .filter(|value| !is_blank(value))
        };
        let ids: Vec<i64> = match params.dig(&["form_custom_emoji_batch", "custom_emoji_ids"]) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .filter(|value| !value.is_empty())
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
                .collect(),
            _ => Vec::new(),
        };

        let form = CustomEmojiBatch {
            action,
            current_account_id: Some(account_id),
            category_id: field("category_id").map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            category_name: field("category_name"),
            visible_in_picker: None,
            custom_emoji_ids: ids,
        };

        let actor = web.current.as_ref().map(|current| current.actor());
        // `authorize(custom_emoji, :"#{permission}?")`: the batch asks by policy method, so a
        // delete asks for `destroy`, not the button's name.
        let allowed = |_: &CustomEmojiRow, permission: &str| -> AppResult<()> {
            let Some(actor) = actor.as_ref() else {
                return Err(AppError::NotPermitted);
            };
            let permitted = match permission {
                "update" => crate::policies::custom_emoji::update(actor),
                "enable" => crate::policies::custom_emoji::enable(actor),
                "disable" => crate::policies::custom_emoji::disable(actor),
                "copy" => crate::policies::custom_emoji::copy(actor),
                "destroy" => crate::policies::custom_emoji::destroy(actor),
                _ => false,
            };
            if permitted {
                Ok(())
            } else {
                Err(AppError::NotPermitted)
            }
        };

        let runtime = state.runtime.clone();
        let store = match runtime.storage_backend() {
            Ok(store) => store,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        let storage = Storage {
            options: &runtime.renderer.paperclip,
            store: &store,
        };
        let mut redis = state.redis.clone();

        if let Err(error) = form
            .save(state.writing(), &mut redis, &storage, allowed)
            .await
        {
            if is_not_permitted(&error) {
                web.flash.set(
                    "alert",
                    Value::String(t(&locale, "admin.custom_emojis.not_permitted").to_owned()),
                );
            } else {
                return Err(AppError::Internal(error.to_string()));
            }
        }
        Ok(finish_redirect(&mut web, &redirect))
    }
    .await;
    finish_response(&mut web, result)
}

fn attachment_message(error: &crate::models::concerns::attachmentable::Error) -> String {
    use crate::models::concerns::attachmentable::Error;
    use crate::models::custom_emoji::MODEL_NAME;

    let locale = crate::app::lib::validation_error_formatter::current_locale();
    match error {
        Error::Dimensions(message) => crate::app::lib::validation_error_formatter::Entry::literal(
            MODEL_NAME, "image", "invalid", message,
        )
        .full_message(&locale),
        Error::SpoofedMediaType => crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME,
            "image",
            "spoofed_media_type",
        )
        .full_message(&locale),
        Error::NoFileName => {
            crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "image", "blank")
                .full_message(&locale)
        }
    }
}

fn is_not_permitted(error: &crate::models::custom_emoji::UploadError) -> bool {
    matches!(
        error,
        crate::models::custom_emoji::UploadError::Application(AppError::NotPermitted)
    )
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_create = crate::policies::custom_emoji::create(&actor);
    let can_destroy = crate::policies::custom_emoji::destroy(&actor);
    let can_copy = crate::policies::custom_emoji::copy(&actor);

    let effective = normalize_filter_params(ordered(query));
    let filters = filter_params(&effective);
    let local = lookup(&effective, "local") == Some("1");

    let ids = crate::models::record_filters::custom_emoji::execute(state.reading(), &filters)
        .await
        .map_err(|error| match error {
            crate::models::record_filters::FilterExecutionError::Database(error) => {
                AppError::Db(error)
            }
            other => AppError::InvalidParameter(other.to_string()),
        })?;

    let page_number = crate::vendor::kaminari::page_number(lookup(&effective, "page"));
    let total = ids.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        Some(current.user.id),
        &locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?
    .preferred;
    let paperclip = &state.runtime.renderer.paperclip;
    let assets = &state.runtime.renderer.ctx.assets;
    let asset_routes = &state.runtime.renderer.ctx.routes;

    let mut items = Vec::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let record = CustomEmojiRow::find(state.reading(), *id).await?;
        let category: Option<String> = match record.category_id {
            Some(category_id) => {
                sqlx::query_scalar("SELECT name FROM custom_emoji_categories WHERE id = $1")
                    .bind(category_id)
                    .fetch_optional(state.reading())
                    .await?
            }
            None => None,
        };
        let has_counterpart = match &record.domain {
            Some(_) => {
                sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM custom_emojis \
                 WHERE shortcode = $1 AND domain IS NULL)",
                )
                .bind(&record.shortcode)
                .fetch_one(state.reading())
                .await?
            }
            None => false,
        };
        let attachment = record.image_attachment();
        let original = attachment
            .url(paperclip, None, Default::default())
            .unwrap_or_default();
        let still = attachment
            .url(paperclip, Some("static"), Default::default())
            .unwrap_or_default();
        let full_original =
            crate::app::helpers::routing_helper::full_asset_url(&original, assets, asset_routes)
                .unwrap_or_else(|_| original.clone());
        let full_still =
            crate::app::helpers::routing_helper::full_asset_url(&still, assets, asset_routes)
                .unwrap_or_else(|_| still.clone());
        let image = crate::app::helpers::application_helper::custom_emoji_tag(
            &record.shortcode,
            &original,
            &still,
            &full_original,
            &full_still,
            autoplay,
        );

        items.push(item_view::render(&EmojiItem {
            locale: &locale,
            id: record.id,
            shortcode: &record.shortcode,
            image_tag: &image,
            domain: record.domain.as_deref(),
            category: category.as_deref(),
            has_local_counterpart: has_counterpart,
            disabled: record.disabled,
            visible_in_picker: record.visible_in_picker,
        }));
    }

    let categories: Vec<(String, String)> =
        crate::models::custom_emoji_category::CustomEmojiCategory::alphabetic(state.reading())
            .await?
            .into_iter()
            .map(|category| (category.name.unwrap_or_default(), category.id.to_string()))
            .collect();

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = effective
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                Some(
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.clone(),
                    ),
                ),
            )
        })
        .collect();
    let one = |value: &str| {
        Some(crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(value.to_owned()))
    };
    let into_params = |pairs: Vec<(
        &str,
        Option<crate::app::helpers::admin_helpers::filter_helper::ParamValue>,
    )>| {
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<crate::app::helpers::admin_helpers::filter_helper::Params>()
    };

    let link = |label: &str,
                to: Vec<(
        &str,
        Option<crate::app::helpers::admin_helpers::filter_helper::ParamValue>,
    )>,
                class: Option<
        Vec<(
            &str,
            Option<crate::app::helpers::admin_helpers::filter_helper::ParamValue>,
        )>,
    >| {
        let class_params = class.map(into_params);
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            label,
            CUSTOM_EMOJIS_PATH,
            &current_params,
            &into_params(to),
            class_params.as_ref(),
        )
    };

    let location_links = vec![
        link(
            t(&locale, "admin.accounts.location.all"),
            vec![("local", None), ("remote", None), ("by_domain", None)],
            None,
        ),
        link(
            t(&locale, "admin.accounts.location.local"),
            vec![("local", one("1")), ("remote", None), ("by_domain", None)],
            None,
        ),
        link(
            t(&locale, "admin.accounts.location.remote"),
            vec![("remote", one("1")), ("local", None)],
            None,
        ),
    ];

    let search_fields: Vec<(&str, Option<String>)> = filter_fields(&effective)
        .iter()
        .map(|key| (*key, lookup(&effective, key).map(str::to_owned)))
        .collect();

    let carried: Vec<(String, String)> = effective
        .iter()
        .filter(|(key, value)| {
            crate::models::record_filters::custom_emoji::KEYS.contains(&key.as_str())
                && !is_blank(value)
        })
        .cloned()
        .collect();

    let buttons: Vec<Batch<'_>> = BUTTONS
        .iter()
        .filter(|(name, _, _)| match *name {
            "update" | "list" | "unlist" => local,
            "delete" => can_destroy,
            "copy" => can_copy && !local,
            _ => true,
        })
        .map(|(name, icon, label)| Batch {
            name,
            icon,
            label: t(&locale, label),
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );
    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = carried
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(CUSTOM_EMOJIS_PATH, &pairs)
    });

    let token = web.csrf_token();
    let search_url = format!("{}{CUSTOM_EMOJIS_PATH}", web.routes.base());

    let body = index_view::render(&Index {
        locale: &locale,
        assets: &state.web.assets,
        search_url: &search_url,
        reset_path: CUSTOM_EMOJIS_PATH,
        batch_path: BATCH_CUSTOM_EMOJIS_PATH,
        authenticity_token: Some(&token),
        carried: &carried,
        page: &page_number.to_string(),
        location_links: &location_links,
        search_fields: &search_fields,
        buttons: &buttons,
        local,
        categories: &categories,
        items: &items,
        nothing_here: &nothing_here,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, can_create, NEW_CUSTOM_EMOJI_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: CUSTOM_EMOJIS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    shortcode: Option<&str>,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let size = crate::vendor::number_helper::number_to_human_size_for_locale(
        i64::from(crate::models::custom_emoji::LIMIT),
        &locale,
    )
    .unwrap_or_default();
    let none = |_: &str| Vec::new();
    let body = new_view::render(&New {
        locale: &locale,
        url: CUSTOM_EMOJIS_PATH,
        authenticity_token: Some(&token),
        shortcode,
        size_limit: &size,
        error_messages: &messages,
        errors: &none,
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
            current_path: CUSTOM_EMOJIS_PATH.to_owned(),
        },
    )
    .await
}
