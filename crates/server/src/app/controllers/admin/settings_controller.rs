use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use indexmap::IndexMap;
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::settings::appearance::Upload;
use crate::app::views::admin::settings::links::{self as links_view, Links};
use crate::app::views::admin::settings::{self as settings_view};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::form::admin_settings::{self as form_model, Context, Submitted};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    About,
    Appearance,
    Branding,
    ContentRetention,
    Crawlers,
    Discovery,
    External,
    Registrations,
}

impl Section {
    pub fn key(self) -> &'static str {
        match self {
            Self::About => "about",
            Self::Appearance => "appearance",
            Self::Branding => "branding",
            Self::ContentRetention => "content_retention",
            Self::Crawlers => "crawlers",
            Self::Discovery => "discovery",
            Self::External => "external",
            Self::Registrations => "registrations",
        }
    }

    pub fn path(self) -> String {
        links_view::path(self.key())
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::About => settings_view::about::TITLE_KEY,
            Self::Appearance => settings_view::appearance::TITLE_KEY,
            Self::Branding => settings_view::branding::TITLE_KEY,
            Self::ContentRetention => settings_view::content_retention::TITLE_KEY,
            Self::Crawlers => settings_view::crawlers::TITLE_KEY,
            Self::Discovery => settings_view::discovery::TITLE_KEY,
            Self::External => settings_view::external::TITLE_KEY,
            Self::Registrations => settings_view::registrations::TITLE_KEY,
        }
    }

    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::About => &[
                "site_extended_description",
                "show_domain_blocks",
                "show_domain_blocks_rationale",
                "status_page_url",
                "site_terms",
            ],
            Self::Appearance => &["theme", "theme_color", "custom_css", "mascot"],
            Self::Branding => &[
                "site_title",
                "site_contact_username",
                "site_contact_email",
                "site_short_description",
                "thumbnail",
                "thumbnail_description",
                "favicon",
                "app_icon",
                "landing_page",
            ],
            Self::ContentRetention => &[
                "media_cache_retention_period",
                "backups_retention_period",
                "content_cache_retention_period",
            ],
            Self::Crawlers => &["override_robots", "custom_robots", "noindex"],
            Self::Discovery => &[
                "trends",
                "trendable_by_default",
                "local_live_feed_access",
                "remote_live_feed_access",
                "local_topic_feed_access",
                "remote_topic_feed_access",
                "bootstrap_timeline_accounts",
                "profile_directory",
                "wrapstodon",
            ],
            Self::External => &[
                "opt_in_server_directory",
                "opt_in_server_recommendation",
                "allow_referrer_origin",
                "activity_api_enabled",
                "peers_api_enabled",
            ],
            Self::Registrations => &[
                "min_age",
                "registrations_mode",
                "require_invite_text",
                "postpone_confirmation_emails",
                "captcha_enabled",
                "closed_registrations_message",
            ],
        }
    }
}

pub const SECTIONS: [Section; 8] = [
    Section::About,
    Section::Appearance,
    Section::Branding,
    Section::ContentRetention,
    Section::Crawlers,
    Section::Discovery,
    Section::External,
    Section::Registrations,
];

pub fn routes() -> Router<AppState> {
    let redirect = || async {
        crate::app::controllers::web_app_controllers::permanent_redirect(&Section::Branding.path())
    };
    let mut router = Router::new().route("/admin/settings", get(redirect)).route(
        "/admin/settings/edit",
        get(|| async {
            crate::app::controllers::web_app_controllers::permanent_redirect(
                &Section::Branding.path(),
            )
        }),
    );
    for section in SECTIONS {
        router = router.route(
            Box::leak(section.path().into_boxed_str()),
            get(move |state, peer, headers| show(state, peer, headers, section))
                .post(move |state, peer, headers, request| {
                    update(state, peer, headers, request, section)
                })
                .put(move |state, peer, headers, request| {
                    update(state, peer, headers, request, section)
                })
                .patch(move |state, peer, headers, request| {
                    update(state, peer, headers, request, section)
                }),
        );
    }
    router
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    section: Section,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::settings::show)?;
        render(&state, &mut web, section, &Submitted::default(), &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
    section: Section,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::settings::update)?;
        let params = Parameters::from_request(request).await?;
        params.require(form_model::OBJECT_PARAM)?;

        let mut form = Submitted::default();
        for key in form_model::KEYS {
            if form_model::UPLOAD_KEYS.contains(&key) {
                if let Some(file) = params.file(&format!("{}[{key}]", form_model::OBJECT_PARAM)) {
                    form.uploads.push((key.to_owned(), file.clone()));
                }
                continue;
            }
            if let Some(value) = params
                .dig(&[form_model::OBJECT_PARAM, key])
                .and_then(crate::vendor::action_controller::to_param_string)
            {
                form.values.insert(key.to_owned(), value);
            }
        }

        let context = context(&state, &web).await?;
        let mut redis = state.redis.clone();
        let errors = form_model::validate(
            &Context {
                pool: state.reading(),
                local_domain: &context.local_domain,
                not_found: &context.not_found,
                not_found_multiple: &context.not_found_multiple,
                authorized_fetch: context.authorized_fetch,
            },
            &mut redis,
            &state.runtime.settings,
            &form,
        )
        .await?;

        if !errors.is_empty() {
            let rendered = render(&state, &mut web, section, &form, &errors).await;
            return Ok(finish_page(&mut web, rendered));
        }

        form_model::save(
            &Context {
                pool: state.writing(),
                local_domain: &context.local_domain,
                not_found: &context.not_found,
                not_found_multiple: &context.not_found_multiple,
                authorized_fetch: context.authorized_fetch,
            },
            &mut redis,
            &state.runtime.settings,
            &form,
        )
        .await?;

        if !form.uploads.is_empty() {
            let storage = match state.runtime.storage_backend() {
                Ok(storage) => storage,
                Err(error) => return Err(AppError::Internal(error.to_string())),
            };
            form_model::save_uploads(
                &Context {
                    pool: state.writing(),
                    local_domain: &context.local_domain,
                    not_found: &context.not_found,
                    not_found_multiple: &context.not_found_multiple,
                    authorized_fetch: context.authorized_fetch,
                },
                &mut redis,
                &storage,
                &state.runtime.renderer.paperclip,
                &form,
            )
            .await?;
        }

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, &section.path()))
    }
    .await;
    finish_response(&mut web, result)
}

struct RequestContext {
    local_domain: String,
    not_found: String,
    not_found_multiple: String,
    authorized_fetch: crate::app::helpers::authorized_fetch_helper::Mode,
}

async fn context(state: &AppState, web: &Web) -> AppResult<RequestContext> {
    let locale = web.locale();
    let hosts = state.hosts();
    Ok(RequestContext {
        local_domain: hosts.local_domain,
        not_found: t(&locale, "existing_username_validator.not_found").to_owned(),
        not_found_multiple: t(&locale, "existing_username_validator.not_found_multiple").to_owned(),
        authorized_fetch: state.authorized_fetch().await?,
    })
}

async fn upload_for(
    state: &AppState,
    var: &str,
    style: Option<&str>,
) -> AppResult<Option<(String, String)>> {
    let Some(record) =
        crate::models::site_upload::SiteUpload::find_by_var(state.reading(), var).await?
    else {
        return Ok(None);
    };
    Ok(Some((
        record.file_url(&state.runtime.renderer.paperclip, style),
        format!("/admin/site_uploads/{}", record.id),
    )))
}

async fn render(
    state: &AppState,
    web: &mut Web,
    section: Section,
    form: &Submitted,
    errors: &[form_model::ValidationError],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let request = context(state, web).await?;
    let mut redis = state.redis.clone();
    let model_context = Context {
        pool: state.reading(),
        local_domain: &request.local_domain,
        not_found: &request.not_found,
        not_found_multiple: &request.not_found_multiple,
        authorized_fetch: request.authorized_fetch,
    };

    let mut values: IndexMap<String, String> = IndexMap::new();
    for key in section.keys() {
        if form_model::UPLOAD_KEYS.contains(key) {
            continue;
        }
        values.insert(
            (*key).to_owned(),
            form_model::effective(
                &model_context,
                &mut redis,
                &state.runtime.settings,
                form,
                key,
            )
            .await?,
        );
    }
    let value = |key: &str| values.get(key).map(String::as_str).unwrap_or_default();
    let flag = |key: &str| crate::vendor::active_model::truthy(values.get(key).map(String::as_str));

    let field_errors = |attribute: &str| -> Vec<String> {
        errors
            .iter()
            .filter(|error| error.attribute == attribute)
            .map(|error| error.message.clone())
            .collect()
    };

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let url = section.path();

    let body = match section {
        Section::About => {
            let hosts = state.hosts();
            settings_view::about::render(&settings_view::about::Show {
                locale: &locale,
                url: &url,
                authenticity_token: Some(&token),
                site_extended_description: value("site_extended_description"),
                show_domain_blocks: value("show_domain_blocks"),
                show_domain_blocks_rationale: value("show_domain_blocks_rationale"),
                status_page_url: value("status_page_url"),
                site_terms: value("site_terms"),
                status_page_placeholder: &format!("https://status.{}", hosts.local_domain),
                admin_rules_path: "/admin/rules",
                error_messages: &messages,
                errors: &field_errors,
            })
        }
        Section::Appearance => {
            let themes: Vec<(String, Vec<String>)> = state
                .web
                .themes
                .names()
                .iter()
                .map(|name| {
                    (
                        name.clone(),
                        state.web.themes.available_theme_colors(name).to_vec(),
                    )
                })
                .collect();
            let mascot = upload_for(state, "mascot", None).await?;
            let mascot = mascot.as_ref().map(|(url, path)| Upload {
                url,
                delete_path: path,
                assets: &state.web.assets,
            });
            settings_view::appearance::render(&settings_view::appearance::Show {
                locale: &locale,
                url: &url,
                authenticity_token: Some(&token),
                theme: value("theme"),
                themes: &themes,
                theme_color: value("theme_color"),
                custom_css: value("custom_css"),
                mascot: mascot.as_ref(),
                error_messages: &messages,
                errors: &field_errors,
            })
        }
        Section::Branding => {
            let thumbnail = upload_for(state, "thumbnail", Some("@1x")).await?;
            let favicon = upload_for(state, "favicon", Some("48")).await?;
            let app_icon = upload_for(state, "app_icon", Some("48")).await?;
            fn build<'a>(
                value: &'a Option<(String, String)>,
                assets: &'a crate::config::propshaft::Assets,
            ) -> Option<Upload<'a>> {
                value.as_ref().map(|(url, path)| Upload {
                    url,
                    delete_path: path,
                    assets,
                })
            }
            let thumbnail = build(&thumbnail, &state.web.assets);
            let favicon = build(&favicon, &state.web.assets);
            let app_icon = build(&app_icon, &state.web.assets);
            settings_view::branding::render(&settings_view::branding::Show {
                locale: &locale,
                url: &url,
                authenticity_token: Some(&token),
                site_title: value("site_title"),
                site_contact_username: value("site_contact_username"),
                site_contact_email: value("site_contact_email"),
                site_short_description: value("site_short_description"),
                thumbnail_description: value("thumbnail_description"),
                landing_page: value("landing_page"),
                thumbnail: thumbnail.as_ref(),
                favicon: favicon.as_ref(),
                app_icon: app_icon.as_ref(),
                error_messages: &messages,
                errors: &field_errors,
            })
        }
        Section::ContentRetention => {
            settings_view::content_retention::render(&settings_view::content_retention::Show {
                locale: &locale,
                url: &url,
                authenticity_token: Some(&token),
                media_cache_retention_period: value("media_cache_retention_period"),
                backups_retention_period: value("backups_retention_period"),
                content_cache_retention_period: value("content_cache_retention_period"),
                error_messages: &messages,
                errors: &field_errors,
            })
        }
        Section::Crawlers => settings_view::crawlers::render(&settings_view::crawlers::Show {
            locale: &locale,
            url: &url,
            authenticity_token: Some(&token),
            override_robots: flag("override_robots"),
            override_robots_setting: state
                .runtime
                .settings
                .read_bool(state.reading(), &mut redis, "override_robots")
                .await?,
            custom_robots: value("custom_robots"),
            noindex: flag("noindex"),
            error_messages: &messages,
            errors: &field_errors,
        }),
        Section::Discovery => settings_view::discovery::render(&settings_view::discovery::Show {
            locale: &locale,
            url: &url,
            authenticity_token: Some(&token),
            trends: flag("trends"),
            trendable_by_default: flag("trendable_by_default"),
            local_live_feed_access: value("local_live_feed_access"),
            remote_live_feed_access: value("remote_live_feed_access"),
            local_topic_feed_access: value("local_topic_feed_access"),
            remote_topic_feed_access: value("remote_topic_feed_access"),
            bootstrap_timeline_accounts: value("bootstrap_timeline_accounts"),
            profile_directory: flag("profile_directory"),
            wrapstodon: flag("wrapstodon"),
            error_messages: &messages,
            errors: &field_errors,
        }),
        Section::External => settings_view::external::render(&settings_view::external::Show {
            locale: &locale,
            url: &url,
            authenticity_token: Some(&token),
            opt_in_server_directory: flag("opt_in_server_directory"),
            opt_in_server_recommendation: flag("opt_in_server_recommendation"),
            allow_referrer_origin: flag("allow_referrer_origin"),
            activity_api_enabled: flag("activity_api_enabled"),
            peers_api_enabled: flag("peers_api_enabled"),
            authorized_fetch: request.authorized_fetch,
            authorized_fetch_overridden:
                crate::app::helpers::authorized_fetch_helper::authorized_fetch_overridden_for(
                    &state.env,
                    &state.runtime.config,
                ),
            error_messages: &messages,
            errors: &field_errors,
        }),
        Section::Registrations => {
            // `approved_registrations?` reads the stored mode, not the submitted one.
            let stored_mode = state
                .runtime
                .settings
                .read_string(state.reading(), &mut redis, "registrations_mode")
                .await?;
            settings_view::registrations::render(&settings_view::registrations::Show {
                locale: &locale,
                url: &url,
                authenticity_token: Some(&token),
                min_age: value("min_age"),
                registrations_mode: value("registrations_mode"),
                require_invite_text: flag("require_invite_text"),
                postpone_confirmation_emails: flag("postpone_confirmation_emails"),
                approved_registrations: crate::app::helpers::registrations::approved_registrations(
                    &stored_mode,
                ),
                captcha_available:
                    crate::app::helpers::admin_helpers::settings_helper::captcha_available(
                        crate::config::env::presence(&state.env, "HCAPTCHA_SECRET_KEY"),
                        crate::config::env::presence(&state.env, "HCAPTCHA_SITE_KEY"),
                    ),
                captcha_enabled: flag("captcha_enabled"),
                closed_registrations_message: value("closed_registrations_message"),
                error_messages: &messages,
                errors: &field_errors,
            })
        }
    };

    let links = links_view::render(&Links {
        locale: &locale,
        current_path: &url,
        assets: &state.web.assets,
    });
    let heading = settings_view::heading(&locale, &links);
    let title = settings_view::page_title(&locale, section.title_key());

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: url.clone(),
        },
    )
    .await
}
