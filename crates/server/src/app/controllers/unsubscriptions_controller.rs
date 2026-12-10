use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::localized::LocaleRequest;
use crate::app::helpers::accounts_helper;
use crate::app::views::page::{self, AuthPage, Request as PageRequest, UserChrome};
use crate::app::views::unsubscriptions::{create as create_view, show as show_view};
use crate::error::{AppError, AppResult};
use crate::models::email_subscription::EmailSubscription;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

enum Recipient {
    User(i64),
    EmailSubscription(EmailSubscription),
}

#[derive(Clone, Copy)]
struct NotificationType {
    name: &'static str,
}

impl NotificationType {
    fn setting_key(self) -> String {
        format!("notification_emails.{}", self.name)
    }

    fn translation_key(self) -> String {
        format!("unsubscriptions.notification_emails.{}", self.name)
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/unsubscribe", get(show).post(create))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    locale_request: LocaleRequest,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_query(raw.as_deref())?;
        let signed_token = params.string("token");
        let raw_type = params.string("type");
        let recipient = resolve_recipient(&state, &web, signed_token.as_deref()).await?;
        let notification = notification_type(raw_type.as_deref());
        if matches!(recipient, Recipient::User(_)) && notification.is_none() {
            return Err(AppError::NotFound);
        }
        let locale = resolve_locale(&state, &web, &locale_request);
        let presentation = presentation(&state, &recipient, notification, &locale).await?;
        let page_title = show_view::page_title(&locale, &presentation.scope);
        let token = web.csrf_token();
        let body = show_view::render(&show_view::Show {
            locale: &locale,
            scope: presentation.scope,
            domain: &presentation.domain,
            unsubscribe_path: &web.routes.unsubscribe_path(),
            signed_token: signed_token.as_deref(),
            notification_type: raw_type.as_deref(),
            authenticity_token: Some(&token),
        });
        Ok(respond(&state, &mut web, &locale, &body, &page_title, true).await)
    }
    .await;
    web.respond(result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    locale_request: LocaleRequest,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return web.halt(error),
    };
    let verified = web.valid_authenticity_token(
        params.string("authenticity_token").as_deref(),
        "/unsubscribe",
        "POST",
    );
    if !verified {
        web.rails_session = Default::default();
        web.flash = Default::default();
    }
    let signed_token = params.string("token");
    let raw_type = params.string("type");
    let recipient = match resolve_recipient(&state, &web, signed_token.as_deref()).await {
        Ok(recipient) => recipient,
        Err(error) => return finish_error(&mut web, error, verified),
    };
    let notification = notification_type(raw_type.as_deref());
    if matches!(recipient, Recipient::User(_)) && notification.is_none() {
        return finish_error(&mut web, AppError::NotFound, verified);
    }
    let locale = resolve_locale(&state, &web, &locale_request);
    let presentation = match presentation(&state, &recipient, notification, &locale).await {
        Ok(presentation) => presentation,
        Err(error) => return finish_error(&mut web, error, verified),
    };
    let result = match &recipient {
        Recipient::User(user_id) => {
            disable_notification(&state, *user_id, notification.unwrap()).await
        }
        Recipient::EmailSubscription(subscription) => subscription.destroy(state.writing()).await,
    };
    if let Err(error) = result {
        return finish_error(&mut web, error, verified);
    }
    let page_title = create_view::page_title(&locale);
    let body = create_view::render(&create_view::Create {
        locale: &locale,
        scope: presentation.scope,
        domain: &presentation.domain,
        root_path: &web.routes.root_path(),
    });
    respond(&state, &mut web, &locale, &body, &page_title, verified).await
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: false,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await
}

async fn resolve_recipient(
    state: &AppState,
    web: &Web,
    token: Option<&str>,
) -> AppResult<Recipient> {
    let token = token.ok_or(AppError::NotFound)?;
    let global_id = crate::vendor::signed_global_id::locate(
        &web.secret_key_base,
        token,
        "unsubscribe",
        chrono::Utc::now(),
    )
    .map_err(|_| AppError::NotFound)?
    .ok_or(AppError::NotFound)?;
    match global_id.model.as_str() {
        "User" => {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id=$1)")
                .bind(global_id.id)
                .fetch_one(state.reading())
                .await?;
            if exists {
                Ok(Recipient::User(global_id.id))
            } else {
                Err(AppError::NotFound)
            }
        }
        "EmailSubscription" => Ok(Recipient::EmailSubscription(
            EmailSubscription::find(state.reading(), global_id.id).await?,
        )),
        _ => Err(AppError::NotFound),
    }
}

fn notification_type(value: Option<&str>) -> Option<NotificationType> {
    match value {
        Some("follow") => Some(NotificationType { name: "follow" }),
        Some("reblog") => Some(NotificationType { name: "reblog" }),
        Some("favourite") => Some(NotificationType { name: "favourite" }),
        Some("mention") => Some(NotificationType { name: "mention" }),
        Some("follow_request") => Some(NotificationType {
            name: "follow_request",
        }),
        _ => None,
    }
}

struct Presentation {
    scope: crate::app::views::unsubscriptions::Scope,
    domain: String,
}

async fn presentation(
    state: &AppState,
    recipient: &Recipient,
    notification: Option<NotificationType>,
    locale: &str,
) -> AppResult<Presentation> {
    let hosts = state.hosts();
    let scope = match recipient {
        Recipient::User(_) => {
            let notification = notification.ok_or(AppError::NotFound)?;
            crate::app::views::unsubscriptions::Scope::User {
                notification: crate::app::views::views_i18n::t(
                    locale,
                    &notification.translation_key(),
                )
                .to_owned(),
            }
        }
        Recipient::EmailSubscription(subscription) => {
            let account = subscription.account(state.reading()).await?;
            let display_name = accounts_helper::display_name(
                Some(&account.display_name),
                &account.username,
                false,
                |value| value.to_owned(),
            );
            crate::app::views::unsubscriptions::Scope::EmailSubscription {
                display_name: display_name.text,
            }
        }
    };
    Ok(Presentation {
        scope,
        domain: crate::app::helpers::instance_helper::site_hostname(&hosts.local_domain)
            .unwrap_or(hosts.local_domain),
    })
}

async fn disable_notification(
    state: &AppState,
    user_id: i64,
    notification: NotificationType,
) -> AppResult<()> {
    use crate::models::user_settings::{UserSettings, Value};

    let mut settings = UserSettings::load_for_user(state.writing(), user_id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    settings
        .set(&notification.setting_key(), Value::Bool(false))
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    settings
        .save_for_user(state.writing(), &mut state.redis.clone(), user_id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(())
}

fn resolve_locale(state: &AppState, web: &Web, request: &LocaleRequest) -> String {
    let user_locale = web
        .current
        .as_ref()
        .and_then(|current| current.locale.as_deref());
    request.resolve(&state.env, user_locale)
}

async fn respond(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    body: &str,
    page_title: &str,
    persist_session: bool,
) -> Response {
    match render(state, web, locale, body, page_title).await {
        Ok(rendered) => {
            let response = rendered.into_response();
            if persist_session {
                web.finish(response)
            } else {
                crate::app::controllers::application_controller::finish(
                    response,
                    web.cookie.as_deref(),
                )
            }
        }
        Err(error) => finish_error(web, error, persist_session),
    }
}

async fn render(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    body: &str,
    page_title: &str,
) -> AppResult<page::Rendered> {
    let user = match web.current.as_ref() {
        Some(current) => Some(UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();
    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    page::render_auth(
        state,
        &PageRequest {
            locale,
            user: user.as_ref(),
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
        &AuthPage {
            page_title: Some(page_title),
            body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: None,
        },
    )
    .await
}

fn finish_error(web: &mut Web, error: AppError, persist_session: bool) -> Response {
    if persist_session {
        web.halt(error)
    } else {
        crate::app::controllers::application_controller::halt(
            &web.state,
            error,
            web.cookie.as_deref(),
        )
    }
}
