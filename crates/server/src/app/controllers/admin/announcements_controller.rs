use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::{json, Value};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::announcements::announcement::{
    self as item_view, Announcement as AnnouncementItem,
};
use crate::app::views::admin::announcements::edit::{self as edit_view, Edit};
use crate::app::views::admin::announcements::form::{self as form_view, FormFields};
use crate::app::views::admin::announcements::index::{self as index_view, Index};
use crate::app::views::admin::announcements::new::{self as new_view, New};
use crate::app::views::admin::announcements::preview::{self as preview_view, Preview};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::announcement::{Announcement, Attributes};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const ANNOUNCEMENTS_PATH: &str = "/admin/announcements";

pub const NEW_ANNOUNCEMENT_PATH: &str = "/admin/announcements/new";

pub const PER_PAGE: i64 = 40;

pub fn announcement_path(id: i64) -> String {
    format!("/admin/announcements/{id}")
}

pub fn edit_announcement_path(id: i64) -> String {
    format!("/admin/announcements/{id}/edit")
}

pub fn publish_announcement_path(id: i64) -> String {
    format!("/admin/announcements/{id}/publish")
}

pub fn unpublish_announcement_path(id: i64) -> String {
    format!("/admin/announcements/{id}/unpublish")
}

pub fn announcement_preview_path(id: i64) -> String {
    format!("/admin/announcements/{id}/preview")
}

pub fn announcement_test_path(id: i64) -> String {
    format!("/admin/announcements/{id}/test")
}

pub fn announcement_distribution_path(id: i64) -> String {
    format!("/admin/announcements/{id}/distribution")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/announcements", get(index).post(create))
        .route("/admin/announcements/new", get(new))
        .route("/admin/announcements/{id}/edit", get(edit))
        .route(
            "/admin/announcements/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
        .route("/admin/announcements/{id}/publish", post(publish))
        .route("/admin/announcements/{id}/unpublish", post(unpublish))
        .route("/admin/announcements/{id}/preview", get(preview))
        .route("/admin/announcements/{id}/test", post(test))
        .route("/admin/announcements/{id}/distribution", post(distribute))
}

fn record_of(record: &Announcement) -> crate::policies::Record<'static> {
    crate::policies::Record {
        published: record.published,
        notification_sent: record.notification_sent(),
        ..crate::policies::Record::default()
    }
}

fn authorize_distribute(web: &Web, record: &Announcement) -> AppResult<()> {
    let current = current_user(web)?;
    if crate::policies::announcement::distribute(&current.actor(), &record_of(record)) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

struct Fields {
    text: String,
    scheduled_at: Option<String>,
    starts_at: Option<String>,
    ends_at: Option<String>,
    all_day: bool,
}

impl Fields {
    fn blank() -> Self {
        Self {
            text: String::new(),
            scheduled_at: None,
            starts_at: None,
            ends_at: None,
            all_day: false,
        }
    }

    fn from_record(record: &Announcement) -> Self {
        Self {
            text: record.text.clone(),
            scheduled_at: record.scheduled_at.map(format_datetime),
            starts_at: record.starts_at.map(format_datetime),
            ends_at: record.ends_at.map(format_datetime),
            all_day: record.all_day,
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("announcement")?;
        let field = |name: &str| {
            params
                .dig(&["announcement", name])
                .and_then(crate::vendor::action_controller::to_param_string)
                .filter(|value| !is_blank(value))
        };
        Ok(Self {
            text: field("text").unwrap_or_default(),
            scheduled_at: field("scheduled_at"),
            starts_at: field("starts_at"),
            ends_at: field("ends_at"),
            all_day: crate::vendor::active_model::truthy(field("all_day").as_deref()),
        })
    }

    fn attributes(&self) -> Attributes {
        Attributes {
            text: self.text.clone(),
            scheduled_at: self.scheduled_at.as_deref().and_then(parse_datetime),
            starts_at: self.starts_at.as_deref().and_then(parse_datetime),
            ends_at: self.ends_at.as_deref().and_then(parse_datetime),
            all_day: self.all_day,
        }
    }
}

fn format_datetime(value: chrono::NaiveDateTime) -> String {
    value.format("%Y-%m-%dT%H:%M").to_string()
}

fn parse_datetime(value: &str) -> Option<chrono::NaiveDateTime> {
    let normalized = value.replace(' ', "T");
    chrono::NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%dT%H:%M"))
        .ok()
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
        authorize(&web, crate::policies::announcement::index)?;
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
        authorize(&web, crate::policies::announcement::create)?;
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
        let record = Announcement::find(state.reading(), id).await?;
        authorize(&web, crate::policies::announcement::update)?;
        let fields = Fields::from_record(&record);
        render_edit(&state, &mut web, id, record.published, &fields, &[]).await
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
        let account_id = authorize(&web, crate::policies::announcement::create)?;
        let params = Parameters::from_request(request).await?;
        let fields = Fields::from_params(&params)?;
        Ok(
            match Announcement::create(
                state.writing(),
                &fields.attributes(),
                chrono::Utc::now().naive_utc(),
            )
            .await
            {
                Ok(record) => {
                    let mut redis = state.redis.clone();
                    if record.published {
                        crate::app::workers::perform_async(
                            &mut redis,
                            crate::app::workers::publish_scheduled_announcement(),
                            vec![json!(record.id)],
                        )
                        .await?;
                    }
                    log_action(state.writing(), account_id, "create", log_target(&record)).await?;
                    let locale = web.locale();
                    let key = if record.published {
                        "admin.announcements.published_msg"
                    } else {
                        "admin.announcements.scheduled_msg"
                    };
                    web.flash
                        .set("notice", Value::String(t(&locale, key).to_owned()));
                    finish_redirect(&mut web, ANNOUNCEMENTS_PATH)
                }
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered = render_new(&state, &mut web, &fields, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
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
        let record = Announcement::find(state.writing(), id).await?;
        let account_id = authorize(&web, crate::policies::announcement::update)?;
        let fields = Fields::from_params(&params)?;
        Ok(
            match record.update(state.writing(), &fields.attributes()).await {
                Ok(updated) => {
                    let mut redis = state.redis.clone();
                    if updated.published {
                        crate::app::workers::perform_async(
                            &mut redis,
                            crate::app::workers::publish_scheduled_announcement(),
                            vec![json!(updated.id)],
                        )
                        .await?;
                    }
                    log_action(state.writing(), account_id, "update", log_target(&updated)).await?;
                    let locale = web.locale();
                    web.flash.set(
                        "notice",
                        Value::String(t(&locale, "admin.announcements.updated_msg").to_owned()),
                    );
                    finish_redirect(&mut web, ANNOUNCEMENTS_PATH)
                }
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered =
                        render_edit(&state, &mut web, id, record.published, &fields, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn publish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, true).await
}

pub async fn unpublish(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, false).await
}

async fn toggle(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    id: String,
    publish: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = Announcement::find(state.writing(), id).await?;
        let account_id = authorize(&web, crate::policies::announcement::update)?;

        let updated = if publish {
            record
                .publish(state.writing(), chrono::Utc::now().naive_utc())
                .await
        } else {
            record.unpublish(state.writing()).await
        };
        let updated = updated?;

        let mut redis = state.redis.clone();
        let worker = if publish {
            crate::app::workers::publish_scheduled_announcement()
        } else {
            crate::app::workers::unpublish_announcement()
        };
        crate::app::workers::perform_async(&mut redis, worker, vec![json!(updated.id)]).await?;

        log_action(state.writing(), account_id, "update", log_target(&updated)).await?;

        let locale = web.locale();
        let key = if publish {
            "admin.announcements.published_msg"
        } else {
            "admin.announcements.unpublished_msg"
        };
        web.flash
            .set("notice", Value::String(t(&locale, key).to_owned()));
        Ok(finish_redirect(&mut web, ANNOUNCEMENTS_PATH))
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
        let record = Announcement::find(state.writing(), id).await?;
        let account_id = authorize(&web, crate::policies::announcement::destroy)?;
        record.destroy(state.writing()).await?;
        if record.published {
            let mut redis = state.redis.clone();
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::unpublish_announcement(),
                vec![json!(record.id)],
            )
            .await?;
        }
        log_action(state.writing(), account_id, "destroy", log_target(&record)).await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "admin.announcements.destroyed_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, ANNOUNCEMENTS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn preview(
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
        let record = Announcement::find(state.reading(), id).await?;
        authorize_distribute(&web, &record)?;
        render_preview(&state, &mut web, &record).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn test(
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
        let record = Announcement::find(state.reading(), id).await?;
        authorize_distribute(&web, &record)?;
        let current = current_user(&web)?.clone();
        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            current.user.id,
            crate::app::workers::user_mail_delivery::Action::AnnouncementPublished {
                announcement_id: record.id,
            },
            &locale,
            None,
        )
        .await?;
        Ok(finish_redirect(&mut web, ANNOUNCEMENTS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn distribute(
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
        let record = Announcement::find(state.writing(), id).await?;
        authorize_distribute(&web, &record)?;
        record
            .touch_notification_sent_at(state.writing(), chrono::Utc::now().naive_utc())
            .await?;
        let mut redis = state.redis.clone();
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::admin_distribute_announcement_notification(),
            vec![json!(record.id)],
        )
        .await?;
        Ok(finish_redirect(&mut web, ANNOUNCEMENTS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn log_target(record: &Announcement) -> LogTarget {
    LogTarget {
        target_type: Some("Announcement".to_owned()),
        target_id: Some(record.id),
        human_identifier: Some(record.to_log_human_identifier().to_owned()),
        route_param: None,
        permalink: None,
    }
}

fn fields_html(locale: &str, fields: &Fields, published: bool) -> String {
    let now = chrono::Utc::now();
    let placeholder =
        crate::app::helpers::admin_helpers::announcements_helper::datetime_placeholder(now);
    let no_errors = |_: &str| Vec::new();
    form_view::render(&FormFields {
        locale,
        starts_at: fields.starts_at.as_deref(),
        ends_at: fields.ends_at.as_deref(),
        all_day: fields.all_day,
        text: Some(&fields.text),
        scheduled_at: fields.scheduled_at.as_deref(),
        published,
        datetime_pattern:
            crate::app::helpers::admin_helpers::announcements_helper::datetime_pattern(),
        datetime_placeholder: &placeholder,
        errors: &no_errors,
    })
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();

    let can_update = crate::policies::announcement::update(&actor);
    let can_destroy = crate::policies::announcement::destroy(&actor);

    let params: Vec<(String, String)> = crate::models::record_filters::announcement::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();

    let ids = crate::models::record_filters::announcement::execute(state.reading(), &params)
        .await
        .map_err(|error| match error {
            crate::models::record_filters::FilterExecutionError::Database(error) => {
                AppError::Db(error)
            }
            other => AppError::InvalidParameter(other.to_string()),
        })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let confirm = t(&locale, "admin.accounts.are_you_sure");

    let mut items = Vec::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let record = Announcement::find(state.reading(), *id).await?;
        let meta = match record.scheduled_at {
            Some(scheduled) => crate::app::views::views_i18n::t_with(
                &locale,
                "admin.announcements.scheduled_for",
                &[(
                    "time",
                    &crate::vendor::ruby_datetime::localized_datetime(scheduled, &locale),
                )],
            ),
            None => crate::vendor::ruby_datetime::localized_datetime(record.created_at, &locale),
        };

        let notify = if crate::policies::announcement::distribute(&actor, &record_of(&record)) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "mail",
                t(&locale, "admin.terms_of_service.notify_users"),
                &announcement_preview_path(record.id),
                &[],
            )
        } else {
            String::new()
        };
        let toggle = if can_update {
            if record.published {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "toggle_off",
                    t(&locale, "admin.announcements.unpublish"),
                    &unpublish_announcement_path(record.id),
                    &[("method", "post"), ("data-confirm", confirm)],
                )
            } else {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "toggle_on",
                    t(&locale, "admin.announcements.publish"),
                    &publish_announcement_path(record.id),
                    &[("method", "post"), ("data-confirm", confirm)],
                )
            }
        } else {
            String::new()
        };
        let delete = if can_destroy {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "delete",
                t(&locale, "generic.delete"),
                &announcement_path(record.id),
                &[("method", "delete"), ("data-confirm", confirm)],
            )
        } else {
            String::new()
        };

        items.push(item_view::render(&AnnouncementItem {
            id: record.id,
            text: &record.text,
            meta: &meta,
            edit_path: &edit_announcement_path(record.id),
            notify_link: &notify,
            toggle_link: &toggle,
            delete_link: &delete,
        }));
    }

    let published_count = Announcement::published_count(state.reading()).await?;
    let count =
        crate::vendor::number_helper::number_with_delimiter_for_locale(published_count, &locale)
            .unwrap_or_else(|| published_count.to_string());

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = query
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
    let all_link = crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
        t(&locale, "generic.all"),
        ANNOUNCEMENTS_PATH,
        &current_params,
        &[
            ("published".to_owned(), None),
            ("unpublished".to_owned(), None),
        ]
        .into_iter()
        .collect(),
        None,
    );
    let live_link = crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
        &index_view::live_label(&locale, &count),
        ANNOUNCEMENTS_PATH,
        &current_params,
        &[
            (
                "published".to_owned(),
                Some(
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        "1".to_owned(),
                    ),
                ),
            ),
            ("unpublished".to_owned(), None),
        ]
        .into_iter()
        .collect(),
        None,
    );

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(ANNOUNCEMENTS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        all_link: &all_link,
        live_link: &live_link,
        items: &items,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, NEW_ANNOUNCEMENT_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: ANNOUNCEMENTS_PATH.to_owned(),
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
    let messages = error_messages::render(&locale, errors.len(), errors);
    let body = new_view::render(&New {
        locale: &locale,
        url: ANNOUNCEMENTS_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        fields: &fields_html(&locale, fields, false),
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
            current_path: ANNOUNCEMENTS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    published: bool,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let body = edit_view::render(&Edit {
        locale: &locale,
        url: &announcement_path(id),
        authenticity_token: Some(&token),
        persisted_id: id,
        error_messages: &messages,
        fields: &fields_html(&locale, fields, published),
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
            current_path: ANNOUNCEMENTS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_preview(
    state: &AppState,
    web: &mut Web,
    record: &Announcement,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(current.user.id)
        .fetch_one(state.reading())
        .await?;

    let user_count = crate::models::announcement::scope_for_notification(state.reading())
        .await?
        .len() as i64;
    let display_count =
        crate::vendor::number_helper::number_with_delimiter_for_locale(user_count, &locale)
            .unwrap_or_else(|| user_count.to_string());

    let mut redis = state.redis.clone();
    let text_html = crate::app::lib::inline_renderer::linkify_text(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &record.text,
    )
    .await?;

    let body = preview_view::render(&Preview {
        locale: &locale,
        user_count,
        display_count: &display_count,
        text_html: &text_html,
        test_path: &announcement_test_path(record.id),
        distribution_path: &announcement_distribution_path(record.id),
        email: &email,
    });
    let title = preview_view::page_title(&locale);
    let actions = preview_view::heading_actions(&locale, &state.web.assets, ANNOUNCEMENTS_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: ANNOUNCEMENTS_PATH.to_owned(),
        },
    )
    .await
}
