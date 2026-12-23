use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{
    begin_web_for_controller, halt, Guards, Web,
};
use crate::app::controllers::concerns::auth::registration_spam_concern as spam;
use crate::app::controllers::settings::base_controller::finish_html;
use crate::app::views::page::{self, AuthPage, Request as PageRequest};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::flash::{ALERT, NOTICE};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CONTROLLER_NAME: &str = "registrations";

pub const ACCEPT_TOKEN: &str = "accept_token";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/cancel", get(cancel))
        .route("/auth/sign_up", get(new))
        .route(
            "/auth",
            post(create).put(update).patch(update).delete(destroy),
        )
        .route("/auth/edit", get(edit))
}

async fn cancel(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers, signed_out_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let keys = web
        .rails_session
        .values()
        .keys()
        .filter(|key| key.starts_with("devise."))
        .cloned()
        .collect::<Vec<_>>();
    for key in keys {
        web.rails_session.delete(&key);
    }
    web.redirect_to("/auth/sign_up")
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    guards: Guards,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    begin_web_for_controller(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        guards,
        CONTROLLER_NAME,
    )
    .await
}

fn signed_out_guards() -> Guards {
    Guards {
        check_self_destruct: true,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: true,
    }
}

fn signed_in_guards() -> Guards {
    Guards {
        check_self_destruct: false,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: true,
    }
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers, signed_in_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    web.halt(AppError::NotFound)
}

pub async fn public_invite(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::Path(invite_code): axum::extract::Path<String>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    RawQuery(raw): RawQuery,
) -> Response {
    render_new_page(
        state,
        peer,
        headers,
        Some(invite_code),
        &fullpath_of(&uri),
        raw,
    )
    .await
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    RawQuery(raw): RawQuery,
) -> Response {
    render_new_page(state, peer, headers, None, &fullpath_of(&uri), raw).await
}

pub fn fullpath_of(uri: &axum::http::Uri) -> String {
    uri.path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_else(|| uri.path().to_owned())
}

async fn render_new_page(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    path_invite_code: Option<String>,
    fullpath: &str,
    raw: Option<String>,
) -> Response {
    let peer_ip = peer.as_ref().map(|Extension(ConnectInfo(peer))| peer.ip());
    let mut web = match begin(&state, peer, &headers, signed_out_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = Parameters::query_strings(raw.as_deref())?;

        let invite_code = path_invite_code
            .or_else(|| query.get("invite_code").cloned())
            .filter(|code| !is_blank(code));

        let invite = load_invite(&state, invite_code.as_deref()).await?;

        if let Some(response) =
            check_enabled_registrations(&state, &mut web, &headers, peer_ip, &invite).await
        {
            return Ok(response);
        }

        let rules = crate::models::rule::Rule::ordered(state.reading()).await?;

        let accept = query.get("accept").cloned();
        if !rules.is_empty() && !validated_accept_token(&web, accept.as_deref()) {
            let token = crate::vendor::secure_random::hex(16);
            web.rails_session
                .set(ACCEPT_TOKEN, serde_json::Value::String(token.clone()));
            return Ok(respond_rules(
                &state,
                &mut web,
                &rules,
                &token,
                invite_code.as_deref(),
                invite.as_ref(),
                fullpath,
            )
            .await);
        }

        spam::set_registration_form_time(&mut web.rails_session, chrono::Utc::now());

        // `build_resource`: `resource.invite_code = @invite&.code if resource.invite_code.blank?`
        let values = FormValues {
            invite_code: invite.as_ref().map(|invite| invite.code.clone()),
            ..FormValues::default()
        };
        Ok(respond_new(
            &state,
            &mut web,
            &values,
            &FieldErrors::default(),
            accept.as_deref(),
            invite.as_ref(),
            fullpath,
        )
        .await)
    }
    .await;
    web.respond(result)
}

#[derive(Default, Clone)]
pub struct FormValues {
    pub username: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub invite_request_text: Option<String>,
    pub invite_code: Option<String>,
    pub date_of_birth: Option<String>,
}

#[derive(Default)]
pub struct FieldErrors {
    pub username: Vec<String>,
    pub email: Vec<String>,
    pub password: Vec<String>,
    pub password_confirmation: Vec<String>,
    pub invite_request_text: Vec<String>,
    pub current_password: Vec<String>,
    pub date_of_birth: Vec<String>,
    pub base: Vec<String>,
}

impl FieldErrors {
    fn count(&self) -> usize {
        [
            &self.username,
            &self.email,
            &self.password,
            &self.password_confirmation,
            &self.invite_request_text,
            &self.current_password,
            &self.date_of_birth,
            &self.base,
        ]
        .iter()
        .map(|messages| messages.len())
        .sum()
    }
}

pub struct Invite {
    pub code: String,
    pub autofollow: bool,
    pub account_id: i64,
    pub bypass_approval: bool,
}

async fn load_invite(state: &AppState, code: Option<&str>) -> AppResult<Option<Invite>> {
    let Some(code) = code else {
        return Ok(None);
    };
    let Some(invite) = crate::models::invite::Invite::find_by_code(state.reading(), code).await?
    else {
        return Ok(None);
    };
    let now = chrono::Utc::now();
    let expired = invite
        .expires_at
        .is_some_and(|expires_at| expires_at < now.naive_utc());
    let inviter: Option<(bool, i64)> = sqlx::query_as(
        "SELECT users.disabled = FALSE AND users.approved AND users.confirmed_at IS NOT NULL \
         AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL, users.account_id \
         FROM users JOIN accounts ON accounts.id = users.account_id WHERE users.id = $1",
    )
    .bind(invite.user_id)
    .fetch_optional(state.reading())
    .await?;

    let valid = crate::models::invite::valid_for_use(
        invite.max_uses.map(i64::from),
        i64::from(invite.uses),
        expired,
        inviter.map(|(functional, _)| functional),
    );
    if !valid {
        return Ok(None);
    }
    let Some((_, account_id)) = inviter else {
        return Ok(None);
    };
    Ok(Some(Invite {
        code: invite.code.clone(),
        autofollow: invite.autofollow,
        account_id,
        bypass_approval: invite.bypasses_approval(state.reading()).await?,
    }))
}

async fn check_enabled_registrations(
    state: &AppState,
    web: &mut Web,
    headers: &HeaderMap,
    peer_ip: Option<std::net::IpAddr>,
    invite: &Option<Invite>,
) -> Option<Response> {
    let remote_ip =
        crate::support::action_dispatch::remote_ip::for_headers(headers, peer_ip, &state.env)
            .unwrap_or_default();
    let parsed: std::net::IpAddr = remote_ip
        .parse()
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));

    let mode = match crate::app::controllers::auth::shared::registrations_mode(state).await {
        Ok(mode) => mode,
        Err(error) => return Some(web.halt(error)),
    };

    let allowed = crate::app::helpers::registrations::allowed_registration_db(
        state.reading(),
        parsed,
        crate::config::single_user_mode::single_user_mode(&state.env),
        crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY"),
        crate::app::helpers::registrations::registrations_open(&mode),
        invite.as_ref().map(|_| true),
    )
    .await;

    let allowed = match allowed {
        Ok(allowed) => allowed,
        Err(error) => return Some(web.halt(error)),
    };

    if allowed == Some(true) {
        return None;
    }

    let locale = web.locale();
    let contact = match super::shared::contact_email(state).await {
        Ok(contact) => contact,
        Err(error) => return Some(web.halt(error)),
    };
    web.flash.set(
        ALERT,
        serde_json::Value::String(t_with(
            &locale,
            "devise.failure.closed_registrations",
            &[("email", &contact)],
        )),
    );
    let path = web.routes.new_user_session_path();
    Some(web.redirect_to(&path))
}

fn validated_accept_token(web: &Web, accept: Option<&str>) -> bool {
    let Some(stored) = web
        .rails_session
        .get_str(ACCEPT_TOKEN)
        .filter(|token| !token.is_empty())
    else {
        return false;
    };
    accept == Some(stored)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let peer_ip = peer.as_ref().map(|Extension(ConnectInfo(peer))| peer.ip());
    let fullpath = fullpath_of(request.uri());
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin(&state, peer, &headers, signed_out_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let field = |path: &[&str]| {
            params
                .dig(path)
                .and_then(crate::vendor::action_controller::to_param_string)
        };

        // `#invite_code`: `params[:user] ? params[:user][:invite_code] : params[:invite_code]`
        let user_given = !matches!(
            params.dig(&["user"]),
            None | Some(serde_json::Value::Null | serde_json::Value::Bool(false))
        );
        let resource_invite_code = field(&["user", "invite_code"]).filter(|code| !is_blank(code));
        let invite_code = if user_given {
            resource_invite_code.clone()
        } else {
            params.string("invite_code").filter(|code| !is_blank(code))
        };

        let invite = load_invite(&state, invite_code.as_deref()).await?;

        if let Some(response) =
            check_enabled_registrations(&state, &mut web, &headers, peer_ip, &invite).await
        {
            return Ok(response);
        }

        let values = FormValues {
            username: field(&["user", "account_attributes", "username"]),
            email: field(&["user", "email"]),
            website: field(&["user", "website"]),
            invite_request_text: field(&["user", "invite_request_attributes", "text"]),
            invite_code: resource_invite_code
                .or_else(|| invite.as_ref().map(|invite| invite.code.clone())),
            date_of_birth: None,
        };
        let date_of_birth = match params
            .dig(&["user"])
            .and_then(serde_json::Value::as_object)
            .map(|user| crate::vendor::active_model::multiparameter_date(user, "date_of_birth"))
        {
            Some(crate::vendor::active_model::MultiparameterDate::Assigned(date)) => date,
            Some(crate::vendor::active_model::MultiparameterDate::Invalid) => {
                let locale = web.locale();
                let errors = FieldErrors {
                    date_of_birth: vec![crate::app::lib::validation_error_formatter::Entry::new(
                        crate::models::user::MODEL_NAME,
                        "date_of_birth",
                        "invalid",
                    )
                    .message(&locale)],
                    ..FieldErrors::default()
                };
                return Ok(super::shared::devise_error_status(
                    respond_new(
                        &state,
                        &mut web,
                        &values,
                        &errors,
                        params.string("accept").as_deref(),
                        invite.as_ref(),
                        &fullpath,
                    )
                    .await,
                ));
            }
            _ => field(&["user", "date_of_birth"])
                .and_then(|raw| crate::vendor::ruby_date::to_date(&raw).ok().flatten()),
        };
        let values = FormValues {
            date_of_birth: date_of_birth.map(|date| date.to_string()),
            ..values
        };

        let remote_ip =
            crate::support::action_dispatch::remote_ip::for_headers(&headers, peer_ip, &state.env)
                .unwrap_or_default();

        let mode = crate::app::controllers::auth::shared::registrations_mode(&state).await?;
        let require_invite_text = read_bool(&state, "require_invite_text").await?;
        let min_age = state
            .runtime
            .settings
            .read_min_age(state.reading(), &mut state.redis.clone())
            .await?;

        let sign_up = crate::models::user::SignUp {
            email: values.email.clone(),
            password: field(&["user", "password"]),
            password_confirmation: field(&["user", "password_confirmation"]),
            agreement: crate::vendor::active_model::truthy(
                field(&["user", "agreement"]).as_deref(),
            ),
            locale: Some(web.locale()),
            time_zone: None,
            invite_code: values.invite_code.clone(),
            date_of_birth,
            username: values.username.clone(),
            reason: values.invite_request_text.clone(),
            sign_up_ip: remote_ip.parse().ok(),
            created_by_application_id: None,
            registration_form_time: spam::registration_form_time(&web.rails_session)
                .map(|value| value.timestamp()),
            website: values.website.clone(),
            confirm_password: field(&["user", "confirm_password"]),
            external: false,
            bypass_registration_checks: false,
        };

        let context = crate::models::user::SignUpContext {
            registrations_mode: &mode,
            require_invite_text,
            email_allowlist: crate::config::env::get(&state.env, "EMAIL_DOMAIN_ALLOWLIST")
                .unwrap_or_default(),
            email_denylist: crate::config::env::get(&state.env, "EMAIL_DOMAIN_DENYLIST")
                .unwrap_or_default(),
            min_age,
            postpone_confirmation_emails: read_bool(&state, "postpone_confirmation_emails").await?,
            rails_env: state.rails_env(),
            pepper: None,
        };

        let pool = state.writing();
        let mut transaction = pool.begin().await?;
        let created = crate::models::user::create_sign_up_in_transaction(
            pool,
            &mut transaction,
            &sign_up,
            &context,
            chrono::Utc::now(),
        )
        .await;

        let created = match created {
            Ok(created) => created,
            Err(AppError::RecordInvalid(validation)) => {
                let _ = transaction.rollback().await;
                let locale = web.locale();
                let errors = split_errors(&validation, &locale);
                return Ok(super::shared::devise_error_status(
                    respond_new(
                        &state,
                        &mut web,
                        &values,
                        &errors,
                        params.string("accept").as_deref(),
                        invite.as_ref(),
                        &fullpath,
                    )
                    .await,
                ));
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                return Err(error);
            }
        };

        transaction.commit().await?;

        let mut redis = state.redis.clone();
        created.post_commit(&mut redis).await?;

        // `create`'s block: a sign-up through an app is marked as such, and fulfils a pending
        // re-login request.
        if registration_app_id(&web.rails_session).is_some() {
            let app_id = web.rails_session.delete(REGISTRATION_APP_ID);
            web.rails_session
                .set(CREATED_BY_APP_ID, app_id.unwrap_or(serde_json::Value::Null));
        }
        crate::app::controllers::concerns::reauth_concern::fulfil_reauth_request(
            &mut web.rails_session,
        );

        crate::app::controllers::auth::sessions_controller::sign_in(
            &mut web.rails_session,
            created.user.id,
            &created.user.encrypted_password,
        );
        let remote_ip =
            crate::support::action_dispatch::remote_ip::for_headers(&headers, peer_ip, &state.env)
                .unwrap_or_default();
        let user_agent = headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok());
        crate::app::controllers::auth::sessions_controller::activate_web_session(
            &state,
            &mut web,
            created.user.id,
            user_agent,
            Some(&remote_ip),
        )
        .await?;

        // `after_sign_up_path_for`: back to an OAuth authorization that sent the user here.
        let last_url = crate::app::controllers::auth::sessions_controller::take_stored_location(
            &mut web.rails_session,
        );
        // An unrecognized location is not one (Rails raises `RoutingError`), as in
        // `Web::within_authorization_flow`.
        let path = match last_url.filter(|url| !is_blank(url)) {
            Some(url)
                if crate::config::route_recognition::recognize_path(&url, "GET")
                    .as_ref()
                    .and_then(|params| params.get("controller"))
                    .map(String::as_str)
                    == Some("oauth/authorizations") =>
            {
                url
            }
            _ => web.routes.auth_setup_path(),
        };
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

fn split_errors(
    validation: &crate::app::lib::validation_error_formatter::ValidationError,
    locale: &str,
) -> FieldErrors {
    let mut errors = FieldErrors::default();

    for group in &validation.details(locale) {
        let target = match group.attribute.as_str() {
            "account.username" => &mut errors.username,
            "email" => &mut errors.email,
            "password" => &mut errors.password,
            "password_confirmation" => &mut errors.password_confirmation,
            "invite_request.text" => &mut errors.invite_request_text,
            "current_password" => &mut errors.current_password,
            "date_of_birth" => &mut errors.date_of_birth,
            _ => &mut errors.base,
        };
        target.extend(group.messages.iter().cloned());
    }

    errors
}

async fn read_bool(state: &AppState, key: &str) -> AppResult<bool> {
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, key)
        .await
}

async fn respond_rules(
    state: &AppState,
    web: &mut Web,
    rules: &[crate::models::rule::Rule],
    accept_token: &str,
    invite_code: Option<&str>,
    invite: Option<&Invite>,
    fullpath: &str,
) -> Response {
    match render_rules(
        state,
        web,
        rules,
        accept_token,
        invite_code,
        invite,
        fullpath,
    )
    .await
    {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => web.halt(error),
    }
}

async fn respond_new(
    state: &AppState,
    web: &mut Web,
    values: &FormValues,
    errors: &FieldErrors,
    accept: Option<&str>,
    invite: Option<&Invite>,
    fullpath: &str,
) -> Response {
    match render_new(state, web, values, errors, accept, invite, fullpath).await {
        // `extend_csp_for_oauth!`: a sign-up from an app ends in a redirect to it, which some
        // browsers hold to `form-action`.
        Ok(rendered) if registration_app_id(&web.rails_session).is_some() => {
            finish_html(web, rendered.without_form_action())
        }
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => web.halt(error),
    }
}

/// The application an OAuth `prompt=create` request is signing up for.
pub const REGISTRATION_APP_ID: &str = "registration_app_id";
/// The application a sign-up just happened through, until its authorization completes.
pub const CREATED_BY_APP_ID: &str = "created_by_app_id";

fn present(value: Option<&serde_json::Value>) -> Option<&serde_json::Value> {
    value.filter(|value| {
        !matches!(
            value,
            serde_json::Value::Null | serde_json::Value::Bool(false)
        )
    })
}

pub fn registration_app_id(
    session: &crate::support::action_dispatch::session::Session,
) -> Option<&serde_json::Value> {
    present(session.get(REGISTRATION_APP_ID))
}

pub fn created_by_app_id(
    session: &crate::support::action_dispatch::session::Session,
) -> Option<i64> {
    present(session.get(CREATED_BY_APP_ID)).and_then(serde_json::Value::as_i64)
}

async fn sign_up_description(
    state: &AppState,
    locale: &str,
    invite: Option<&Invite>,
) -> AppResult<String> {
    let username = match invite {
        Some(invite) => Some(
            crate::models::account::find(state.reading(), invite.account_id)
                .await?
                .username,
        ),
        None => None,
    };
    Ok(
        crate::app::helpers::instance_helper::description_for_sign_up(
            username.as_deref(),
            t(locale, "auth.description.prefix_invited_by_user"),
            t(locale, "auth.description.prefix_sign_up"),
            t(locale, "auth.description.suffix"),
        ),
    )
}

async fn invited_by_card(
    state: &AppState,
    web: &Web,
    locale: &str,
    fullpath: &str,
    invite: Option<&Invite>,
    compact: bool,
) -> AppResult<Option<String>> {
    let Some(invite) = invite.filter(|invite| invite.autofollow) else {
        return Ok(None);
    };
    let query = crate::vendor::action_controller::Parameters::query_strings(
        fullpath.split_once('?').map(|(_, query)| query),
    )?;
    let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
        state.reading(),
        web.current.as_ref().map(|current| current.user.id),
        locale,
        query.get("autoplay").map(String::as_str),
    )
    .await?
    .preferred;
    Ok(Some(
        crate::app::views::account_card::render(state, invite.account_id, compact, autoplay)
            .await?,
    ))
}

async fn render_rules(
    state: &AppState,
    web: &mut Web,
    rules: &[crate::models::rule::Rule],
    accept_token: &str,
    invite_code: Option<&str>,
    invite: Option<&Invite>,
    fullpath: &str,
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::registrations::rules::{self as view, Rules};
    use crate::app::views::auth::rule_translations::rule_translation::{
        self as translation_view, RuleTranslation,
    };

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();

    let mut translations = Vec::new();
    for rule in rules {
        let translated = rule.translation_for(state.reading(), &locale).await?;
        translations.push(translation_view::render(&RuleTranslation {
            locale: &locale,
            text: &translated.text,
            hint: Some(translated.hint.as_str()),
            assets: &state.web.assets,
        }));
    }

    let card = invited_by_card(state, web, &locale, fullpath, invite, true).await?;
    let approved =
        crate::app::controllers::auth::shared::registrations_mode(state).await? == "approved";

    // `- if within_authorization_flow? && (pre_auth = pre_auth_from_stored_location)`.
    let pre_auth = if web.within_authorization_flow() {
        crate::app::helpers::registrations::pre_auth_from_stored_location(state, &web.rails_session)
            .await?
    } else {
        None
    };
    let cancel_url = pre_auth
        .as_ref()
        .map(|pre| {
            crate::app::controllers::oauth::authorizations_controller::access_denied_redirect_uri(
                &pre.redirect_uri,
                pre.state.as_deref(),
                &locale,
            )
            .map_err(AppError::Internal)
        })
        .transpose()?;
    let body = view::render(&Rules {
        locale: &locale,
        url: AUTH_ACCEPTANCE_PATH,
        domain: &hosts.local_domain,
        invited_by_card: card.as_deref(),
        invite_code,
        accept_token,
        root_path: &web.routes.root_path(),
        cancel_url: cancel_url.as_deref(),
        approved_registrations: approved,
        assets: &state.web.assets,
        rules: &translations,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);
    let description = sign_up_description(state, &locale, invite).await?;
    let url = format!("{}{fullpath}", web.routes.base());

    page::render_auth(
        state,
        &PageRequest {
            locale: &locale,
            user: None,
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
        &AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: Some(&page::OpenGraph {
                url: &url,
                description: Some(&description),
            }),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    values: &FormValues,
    errors: &FieldErrors,
    accept: Option<&str>,
    invite: Option<&Invite>,
    fullpath: &str,
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::registrations::new::{self as view, Errors, New, Values};

    let locale = web.locale();
    let token = web.csrf_token();
    let hosts = state.hosts();

    let mode = crate::app::controllers::auth::shared::registrations_mode(state).await?;
    let approved = mode == "approved";
    let require_invite_text = read_bool(state, "require_invite_text").await?;
    let min_age = state
        .runtime
        .settings
        .read_min_age(state.reading(), &mut state.redis.clone())
        .await?;

    let card = invited_by_card(state, web, &locale, fullpath, invite, false).await?;

    let terms_label = terms_agreement_label(state, web, &locale).await?;
    let invite_bypasses_approval = invite.is_some_and(|invite| invite.bypass_approval);
    let submit_label = if invite_bypasses_approval {
        t(&locale, "auth.register").to_owned()
    } else {
        sign_up_message(&locale, &mode, &hosts.local_domain)
    };

    let date_of_birth_input = min_age.map(|min_age| {
        rendered_date_of_birth(
            &locale,
            values.date_of_birth.as_deref().unwrap_or_default(),
            min_age,
            &hosts.local_domain,
            &errors.date_of_birth,
        )
    });

    let messages = error_messages::render(&locale, errors.count(), &errors.base);

    let body = view::render(&New {
        locale: &locale,
        url: USER_REGISTRATION_PATH,
        authenticity_token: Some(&token),
        domain: &hosts.local_domain,
        error_messages: &messages,
        invited_by_card: card.as_deref(),
        min_age,
        date_of_birth_input: date_of_birth_input.as_deref(),
        approved_registrations: approved,
        invite_bypasses_approval,
        require_invite_text,
        accept_param: accept,
        terms_agreement_label: &terms_label,
        submit_label: &submit_label,
        assets: &state.web.assets,
        errors: &Errors {
            username: &errors.username,
            email: &errors.email,
            password: &errors.password,
            password_confirmation: &errors.password_confirmation,
            invite_request_text: &errors.invite_request_text,
        },
        values: &Values {
            username: values.username.as_deref(),
            email: values.email.as_deref(),
            website: values.website.as_deref(),
            invite_request_text: values.invite_request_text.as_deref(),
            invite_code: values.invite_code.as_deref(),
        },
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let page_title = view::page_title(&locale);
    let description = sign_up_description(state, &locale, invite).await?;
    let url = format!("{}{fullpath}", web.routes.base());

    page::render_auth(
        state,
        &PageRequest {
            locale: &locale,
            user: None,
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
        &AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: Some(&page::OpenGraph {
                url: &url,
                description: Some(&description),
            }),
        },
    )
    .await
}

fn rendered_date_of_birth(
    locale: &str,
    raw: &str,
    min_age: i64,
    domain: &str,
    errors: &[String],
) -> String {
    use crate::app::inputs::date_of_birth_input::{self as dob, Fields, Values};
    use crate::vendor::simple_form::{self, Input, Kind};

    let aria = |index: u8| {
        simple_form::translate(locale, &format!("labels.defaults.date_of_birth_{index}i"))
            .unwrap_or_default()
            .to_owned()
    };

    let body = dob::render(&Fields {
        object_name: "user",
        attribute: "date_of_birth",
        locale,
        values: Values::parse(raw),
        aria_labels: &aria,
        input_html: Vec::new(),
    });

    let hint = crate::vendor::i18n::interpolate(
        simple_form::translate(locale, "hints.user.date_of_birth").unwrap_or_default(),
        &[("count", min_age.to_string().as_str()), ("domain", domain)],
    );

    let mut input = Input {
        input_type: Some(dob::INPUT_TYPE.to_owned()),
        custom_input: Some(body),
        label: simple_form::translate(locale, "labels.defaults.date_of_birth").map(str::to_owned),
        label_for: Some(dob::label_target("user_date_of_birth", locale)),
        ..Input::new("user", "date_of_birth", Kind::String, "with_block_label")
    };
    input.required = true;
    input.hint = Some(crate::vendor::action_view::escape_once_html(&hint));
    input.errors = errors.to_vec();
    simple_form::render(&input)
}

fn sign_up_message(locale: &str, mode: &str, domain: &str) -> String {
    match crate::app::helpers::registrations::sign_up_message(mode) {
        crate::app::helpers::registrations::SignUpMessage::RegistrationClosed => {
            t_with(locale, "auth.registration_closed", &[("instance", domain)])
        }
        crate::app::helpers::registrations::SignUpMessage::Register => {
            t(locale, "auth.register").to_owned()
        }
        crate::app::helpers::registrations::SignUpMessage::ApplyForAccount => {
            t(locale, "auth.apply_for_account").to_owned()
        }
        crate::app::helpers::registrations::SignUpMessage::None => String::new(),
    }
}

async fn terms_agreement_label(state: &AppState, web: &Web, locale: &str) -> AppResult<String> {
    Ok(
        match crate::app::helpers::registrations::terms_agreement_kind(state.reading()).await? {
            crate::app::helpers::registrations::TermsAgreementKind::TermsAndPrivacy => t_with(
                locale,
                "auth.user_agreement_html",
                &[
                    ("privacy_policy_path", web.routes.privacy_policy_path()),
                    ("terms_of_service_path", TERMS_OF_SERVICE_PATH),
                ],
            ),
            crate::app::helpers::registrations::TermsAgreementKind::PrivacyOnly => t_with(
                locale,
                "auth.user_privacy_agreement_html",
                &[("privacy_policy_path", web.routes.privacy_policy_path())],
            ),
        },
    )
}

pub const TERMS_OF_SERVICE_PATH: &str = "/terms-of-service";

pub const AUTH_ACCEPTANCE_PATH: &str = "/auth/acceptance";

pub const USER_REGISTRATION_PATH: &str = "/auth";

pub async fn edit(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers, signed_in_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    }

    let email = web
        .current
        .as_ref()
        .map(|current| current.user.email.clone());
    respond_edit(&state, &mut web, email.as_deref(), &FieldErrors::default()).await
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin(&state, peer, &headers, signed_in_guards()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };

        let unavailable: bool = sqlx::query_scalar(
            "SELECT a.suspended_at IS NOT NULL OR a.memorial FROM accounts a WHERE a.id = $1",
        )
        .bind(current.user.account_id)
        .fetch_one(state.reading())
        .await?;
        if unavailable {
            return Err(AppError::NotPermitted);
        }

        let field = |name: &str| {
            params
                .dig(&["user", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let email = field("email");
        let current_password = field("current_password").unwrap_or_default();
        let password = field("password").unwrap_or_default();
        let password_confirmation = field("password_confirmation");

        let mut errors = FieldErrors::default();

        if !crate::vendor::devise::compare_detached(
            &current.user.encrypted_password,
            &current_password,
            None,
        )
        .await
        {
            errors.current_password.push(
                crate::app::lib::validation_error_formatter::Entry::new(
                    crate::models::user::MODEL_NAME,
                    "current_password",
                    if is_blank(&current_password) {
                        "blank"
                    } else {
                        "invalid"
                    },
                )
                .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
            );
        }

        let new_email = email.clone().unwrap_or_default();
        let email_changed = new_email != current.user.email;

        if email_changed || errors.current_password.is_empty() {
            let messages = crate::models::concerns::user::confirmation::validate_email_change(
                state.writing(),
                &state.env,
                current.user.id,
                &new_email,
                email_changed,
                current.user.is_confirmed(),
            )
            .await?;
            errors.email.extend(messages);
        }

        if !password.is_empty() {
            if !crate::vendor::devise::password_length_valid(&password) {
                errors.password.push(
                    crate::app::lib::validation_error_formatter::Entry::new(
                        crate::models::user::MODEL_NAME,
                        "password",
                        "too_short",
                    )
                    .counting(crate::vendor::devise::PASSWORD_MIN_LENGTH as i64)
                    .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
                );
            }
            if password_confirmation
                .as_deref()
                .is_some_and(|confirmation| confirmation != password)
            {
                errors.password_confirmation.push(
                    crate::app::lib::validation_error_formatter::Entry::new(
                        crate::models::user::MODEL_NAME,
                        "password_confirmation",
                        "confirmation",
                    )
                    .attribute_of(crate::models::user::MODEL_NAME, "password")
                    .full_message(&crate::app::lib::validation_error_formatter::current_locale()),
                );
            }
        }

        if errors.count() > 0 {
            return Ok(super::shared::devise_error_status(
                respond_edit(&state, &mut web, email.as_deref(), &errors).await,
            ));
        }

        let now = chrono::Utc::now();
        let mut redis = state.redis.clone();
        let mut changed_password = false;

        if !password.is_empty() {
            let digest = match crate::vendor::devise::digest_detached(
                &password,
                None,
                crate::vendor::devise::stretches(state.rails_env()),
            )
            .await
            {
                Ok(digest) => digest,
                Err(_) => {
                    return Err(AppError::Internal("password digest".to_owned()));
                }
            };
            sqlx::query("UPDATE users SET encrypted_password=$2,updated_at=now() WHERE id=$1")
                .bind(current.user.id)
                .bind(&digest)
                .execute(state.writing())
                .await?;
            changed_password = true;
        }

        let previous_unconfirmed: Option<String> =
            sqlx::query_scalar("SELECT unconfirmed_email FROM users WHERE id=$1")
                .bind(current.user.id)
                .fetch_one(state.reading())
                .await?;

        let mut needs_confirmation = false;
        if email_changed {
            let confirmation_state = match crate::models::concerns::user::confirmation::load(
                state.writing(),
                current.user.id,
            )
            .await?
            {
                Some(value) => value,
                None => return Err(AppError::NotFound),
            };
            let update = crate::models::concerns::user::confirmation::update_email(
                state.writing(),
                &confirmation_state,
                &current.user.email,
                &new_email,
                now,
            )
            .await?;
            if let Some(token) = update.token {
                use crate::app::workers::user_mail_delivery;
                user_mail_delivery::enqueue(
                    &mut redis,
                    current.user.id,
                    user_mail_delivery::Action::ConfirmationInstructions { token },
                    &crate::models::user::mailer_locale(),
                    None,
                )
                .await?;
            }
            needs_confirmation =
                update.postponed && previous_unconfirmed.as_deref() != Some(new_email.as_str());
            // Devise's reconfirmable `send_email_changed_notification`: the address still in
            // use hears of the change when it is asked for.
            if update.postponed {
                crate::app::workers::user_mail_delivery::enqueue(
                    &mut redis,
                    current.user.id,
                    crate::app::workers::user_mail_delivery::Action::EmailChanged,
                    &crate::models::user::mailer_locale(),
                    None,
                )
                .await?;
            }
        }

        if changed_password {
            crate::models::user::send_password_change_notification(&mut redis, current.user.id)
                .await?;
            crate::models::session_activation::exclusive(
                state.writing(),
                &mut redis,
                current.user.id,
                &current.session.session_id,
            )
            .await?;
        }

        let locale = web.locale();
        let key = if needs_confirmation {
            "devise.registrations.update_needs_confirmation"
        } else {
            "devise.registrations.updated"
        };
        web.flash.set(
            NOTICE,
            serde_json::Value::String(t(&locale, key).to_owned()),
        );

        let path = web.routes.edit_user_registration_path();
        Ok(web.redirect_to(&path))
    }
    .await;
    web.respond(result)
}

async fn respond_edit(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    errors: &FieldErrors,
) -> Response {
    match render_edit(state, web, email, errors).await {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => web.halt(error),
    }
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    email: Option<&str>,
    errors: &FieldErrors,
) -> AppResult<page::Rendered> {
    use crate::app::views::auth::registrations::edit::{self as view, Edit, Errors};

    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let hosts = state.hosts();
    let self_destruct = state.runtime.self_destruct;

    let status = if self_destruct {
        String::new()
    } else {
        crate::app::views::account_status::render(state, web, &locale, &current).await?
    };
    let sessions = crate::app::views::account_sessions::render(state, &locale, &current).await?;

    let suspended: bool =
        sqlx::query_scalar("SELECT a.suspended_at IS NOT NULL FROM accounts a WHERE a.id = $1")
            .bind(current.user.account_id)
            .fetch_one(state.reading())
            .await?;

    let omniauth_only = crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY");
    let sso_account_settings = crate::config::env::presence(&state.env, "SSO_ACCOUNT_SETTINGS");

    let messages = error_messages::render(&locale, errors.count(), &errors.base);

    let link = |key: &str, path: &str| -> String { t_with(&locale, key, &[("path", path)]) };

    let body = view::render(&Edit {
        locale: &locale,
        user_id: current.user.id,
        url: USER_REGISTRATION_PATH,
        authenticity_token: Some(&web.csrf_token()),
        domain: &hosts.local_domain,
        self_destruct,
        status: &status,
        sessions: &sessions,
        error_messages: &messages,
        email: email.or(Some(current.user.email.as_str())),
        suspended,
        seamless_external_login:
            crate::app::controllers::auth::sessions_controller::seamless_external_login(state),
        has_encrypted_password: !is_blank(&current.user.encrypted_password),
        omniauth_only,
        sso_account_settings,
        migration_link: &link("auth.migrate_account_html", SETTINGS_MIGRATION_PATH),
        aliases_link: &link("migrations.incoming_migrations_html", SETTINGS_ALIASES_PATH),
        delete_link: &link("auth.delete_account_html", SETTINGS_DELETE_PATH),
        errors: &Errors {
            email: &errors.email,
            current_password: &errors.current_password,
            password: &errors.password,
            password_confirmation: &errors.password_confirmation,
        },
    });

    let page_title = view::page_title(&locale);
    crate::app::views::admin_page::render(
        state,
        web,
        &locale,
        &crate::app::views::admin_page::AdminPage {
            page_title: &page_title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: web.routes.edit_user_registration_path(),
        },
    )
    .await
}

pub const SETTINGS_MIGRATION_PATH: &str = "/settings/migration";
pub const SETTINGS_ALIASES_PATH: &str = "/settings/aliases";
pub const SETTINGS_DELETE_PATH: &str = "/settings/delete";
