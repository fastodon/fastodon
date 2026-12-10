use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::email_subscriptions::index::{
    self as index_view, AccountRow, Index, Role,
};
use crate::app::views::admin::email_subscriptions::{self as shared, status};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::email_subscription::EmailSubscription;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::AppState;

pub const EMAIL_SUBSCRIPTIONS_PATH: &str = "/admin/email_subscriptions";

pub const SETUP_PATH: &str = "/admin/email_subscriptions/setup";

pub const FOOTER_TEXT_PATH: &str = "/admin/email_subscriptions/additional_footer_text";

pub const DISABLE_PATH: &str = "/admin/email_subscriptions/disable";

pub const PURGE_PATH: &str = "/admin/email_subscriptions/purge";

pub const ROLES_PATH: &str = "/admin/roles";

pub const SETTINGS_ABOUT_PATH: &str = "/admin/settings/about";

pub fn account_path(id: i64) -> String {
    format!("/admin/email_subscriptions/accounts/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(EMAIL_SUBSCRIPTIONS_PATH, get(index))
        .route(DISABLE_PATH, axum::routing::post(disable))
        .route(PURGE_PATH, axum::routing::post(purge))
        .route(
            "/admin/email_subscriptions/{id}",
            axum::routing::delete(destroy),
        )
}

pub fn authorize(
    web: &Web,
    allowed: impl Fn(&crate::policies::Actor<'_>) -> bool,
) -> AppResult<()> {
    let current = current_user(web)?;
    if allowed(&current.actor()) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

pub async fn feature_enabled(state: &AppState) -> AppResult<bool> {
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "email_subscriptions")
        .await
}

pub async fn set_feature(state: &AppState, value: bool) -> AppResult<()> {
    let mut redis = state.redis.clone();
    crate::models::setting::write(
        state.writing(),
        &mut redis,
        &state.runtime.settings.prefix,
        "email_subscriptions",
        &crate::vendor::psych::Value::Bool(value),
    )
    .await?;
    Ok(())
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
        authorize(&web, crate::policies::email_subscription::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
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
        authorize(&web, crate::policies::email_subscription::destroy)?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = EmailSubscription::find(state.reading(), id).await?;
        let account_id = record.account_id;
        record.destroy(state.writing()).await?;
        Ok(finish_redirect(&mut web, &account_path(account_id)))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::email_subscription::disable)?;
        set_feature(&state, false).await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(
                t(&locale, "admin.email_subscriptions.disabled_msg").to_owned(),
            ),
        );
        Ok(finish_redirect(&mut web, EMAIL_SUBSCRIPTIONS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn purge(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::email_subscription::purge)?;
        let mut redis = state.redis.clone();
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::admin_email_subscriptions_purge(),
            Vec::new(),
        )
        .await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(
                t(&locale, "admin.email_subscriptions.purged_msg").to_owned(),
            ),
        );
        Ok(finish_redirect(&mut web, EMAIL_SUBSCRIPTIONS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn button(label: &str, path: &str, classes: &str, extra: &[(&str, &str)]) -> String {
    let mut attributes: Vec<(String, AttrValue)> =
        vec![("class".to_owned(), AttrValue::str(classes))];
    for (key, value) in extra {
        attributes.push(((*key).to_owned(), AttrValue::str(*value)));
    }
    action_view::link_to(Some(&Content::text(label)), path, &attributes)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let enabled = feature_enabled(state).await?;
    let available = crate::config::email_subscriptions::enabled(&state.env);

    let flags = crate::models::user_role::Privilege::ManageEmailSubscriptions.bit()
        | crate::models::user_role::Privilege::Administrator.bit();
    let role_rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, (SELECT COUNT(*) FROM users u WHERE u.role_id = r.id) \
         FROM user_roles r WHERE r.permissions & $1 != 0 ORDER BY r.id",
    )
    .bind(flags)
    .fetch_all(state.reading())
    .await?;

    let edit_title = t(&locale, "admin.email_subscriptions.roles.edit_role");

    let role_links: Vec<String> = role_rows
        .iter()
        .map(|(id, _, _)| {
            action_view::link_to(
                Some(&Content::safe(
                    crate::app::helpers::application_helper::material_symbol(
                        &state.web.assets,
                        "edit",
                    ),
                )),
                &format!("/admin/roles/{id}/edit"),
                &[
                    ("title".to_owned(), AttrValue::str(edit_title)),
                    ("class".to_owned(), AttrValue::str("table-icon-link")),
                ],
            )
        })
        .collect();
    let roles: Vec<Role<'_>> = role_rows
        .iter()
        .zip(role_links.iter())
        .map(|((_, name, users_count), link)| Role {
            name,
            users_count: *users_count,
            edit_link: link,
        })
        .collect();

    let account_rows: Vec<(i64, String, String, String, Option<chrono::NaiveDateTime>)> =
        sqlx::query_as(
            "SELECT DISTINCT a.id, a.username, a.display_name, \
             COALESCE(a.avatar_file_name, ''), s.last_status_at \
             FROM accounts a JOIN email_subscriptions e ON e.account_id = a.id \
             LEFT JOIN account_stats s ON s.account_id = a.id \
             WHERE a.domain IS NULL ORDER BY a.id",
        )
        .fetch_all(state.reading())
        .await?;

    let account_ids: Vec<i64> = account_rows.iter().map(|row| row.0).collect();
    let accounts = crate::models::account::find_many(state.reading(), &account_ids).await?;
    let mut prepared = Vec::with_capacity(account_rows.len());
    for ((account_id, username, display_name, _, last_status_at), account) in
        account_rows.iter().zip(accounts)
    {
        let account_enabled: bool = sqlx::query_scalar(
            "SELECT COALESCE((SELECT (settings ->> 'email_subscriptions')::boolean \
             FROM users WHERE account_id = $1), false)",
        )
        .bind(*account_id)
        .fetch_one(state.reading())
        .await?;
        let can_manage: bool = sqlx::query_scalar(
            "SELECT COALESCE((SELECT (r.permissions & $2) != 0 FROM users u \
             LEFT JOIN user_roles r ON r.id = u.role_id WHERE u.account_id = $1), false)",
        )
        .bind(*account_id)
        .bind(crate::models::user_role::Privilege::ManageEmailSubscriptions.bit())
        .fetch_one(state.reading())
        .await?;
        let subscribers: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM email_subscriptions WHERE account_id = $1")
                .bind(*account_id)
                .fetch_one(state.reading())
                .await?;
        let display = if is_blank(display_name) {
            username.clone()
        } else {
            display_name.clone()
        };
        let avatar_tag = crate::vendor::action_view::self_closing(
            "img",
            &[
                ("width".to_owned(), AttrValue::str("24")),
                ("height".to_owned(), AttrValue::str("24")),
                ("alt".to_owned(), AttrValue::str("")),
                ("class".to_owned(), AttrValue::str("avatar")),
                (
                    "src".to_owned(),
                    AttrValue::Str(account.avatar_original_url(&state.runtime.renderer.paperclip)),
                ),
            ],
        );
        let open_link = action_view::link_to(
            Some(&Content::safe(
                crate::app::helpers::application_helper::material_symbol(
                    &state.web.assets,
                    "chevron_right",
                ),
            )),
            &account_path(*account_id),
            &[("class".to_owned(), AttrValue::str("table-icon-link"))],
        );
        prepared.push((
            display,
            status::render(&locale, can_manage, account_enabled),
            crate::vendor::number_helper::number_with_delimiter_for_locale(subscribers, &locale)
                .unwrap_or_else(|| subscribers.to_string()),
            last_status_at.map(|at| crate::vendor::ruby_datetime::localized_datetime(at, &locale)),
            avatar_tag,
            open_link,
        ));
    }

    let accounts: Vec<AccountRow<'_>> = prepared
        .iter()
        .map(
            |(display, badge, subscribers, last_email, avatar_tag, open_link)| AccountRow {
                avatar_tag,
                display_name: display,
                status: badge,
                subscribers,
                last_email: last_email.as_deref(),
                open_link,
            },
        )
        .collect();

    let manage_label = t(&locale, "admin.email_subscriptions.roles.manage_roles");
    let manage_link = button(manage_label, ROLES_PATH, "button button-secondary", &[]);
    let manage_button = button(manage_label, ROLES_PATH, "button", &[]);
    let privacy_link = button(
        t(
            &locale,
            "admin.email_subscriptions.compliance_settings.privacy_policy.action",
        ),
        SETTINGS_ABOUT_PATH,
        "button button-secondary",
        &[],
    );
    let footer_link = button(
        t(
            &locale,
            "admin.email_subscriptions.compliance_settings.additional_footer_text.action",
        ),
        FOOTER_TEXT_PATH,
        "button button-secondary",
        &[],
    );
    let confirm = t(&locale, "admin.accounts.are_you_sure");
    let disable_link = button(
        t(
            &locale,
            "admin.email_subscriptions.danger_zone.disable_feature.action",
        ),
        DISABLE_PATH,
        "button button-secondary button--destructive",
        &[("data-method", "post"), ("data-confirm", confirm)],
    );
    let purge_link = button(
        t(
            &locale,
            "admin.email_subscriptions.danger_zone.erase_all_data.action",
        ),
        PURGE_PATH,
        "button button-secondary button--destructive",
        &[("data-method", "post"), ("data-confirm", confirm)],
    );
    let setup_link = button(
        t(
            &locale,
            "admin.email_subscriptions.index.disabled.get_started",
        ),
        SETUP_PATH,
        "button",
        &[],
    );

    let body = index_view::render(&Index {
        locale: &locale,
        enabled,
        feature_available: available,
        assets: &state.web.assets,
        roles: &roles,
        manage_roles_link: &manage_link,
        manage_roles_button: &manage_button,
        accounts: &accounts,
        privacy_policy_link: &privacy_link,
        footer_text_link: &footer_link,
        disable_link: &disable_link,
        purge_link: &purge_link,
        setup_link: &setup_link,
    });
    let title = shared::page_title(&locale);
    let heading = shared::heading(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: EMAIL_SUBSCRIPTIONS_PATH.to_owned(),
        },
    )
    .await
}
