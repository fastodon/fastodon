use crate::app::views::admin::accounts::account as item_view;
use crate::error::AppResult;
use crate::AppState;

pub struct Row {
    pub id: i64,
    pub unavailable: bool,
    pub user_pending: bool,
    pub user_unconfirmed: bool,
    pub local: bool,
    pub account_link: String,
    pub statuses_count: i64,
    pub followers_count: i64,
    pub timestamp: String,
    pub email_link: Option<String>,
    pub ip: String,
    pub invite_request_text: Option<String>,
    pub friendly_statuses_count: String,
    pub friendly_followers_count: String,
}

impl Row {
    pub fn render(&self, locale: &str, selectable: bool) -> String {
        item_view::render(&item_view::Account {
            locale,
            id: self.id,
            selectable,
            unavailable: self.unavailable,
            user_pending: self.user_pending,
            user_unconfirmed: self.user_unconfirmed,
            local: self.local,
            account_link: &self.account_link,
            statuses_count: self.statuses_count,
            followers_count: self.followers_count,
            timestamp: &self.timestamp,
            email_link: self.email_link.as_deref(),
            ip: &self.ip,
            invite_request_text: self.invite_request_text.as_deref(),
            friendly_statuses_count: &self.friendly_statuses_count,
            friendly_followers_count: &self.friendly_followers_count,
        })
    }
}

#[derive(sqlx::FromRow)]
struct UserRow {
    confirmed: Option<bool>,
    email: Option<String>,
    text: Option<String>,
}

pub async fn load(
    state: &AppState,
    locale: &str,
    routes: &crate::config::Routes,
    account_id: i64,
    ip_query: &str,
    now: chrono::NaiveDateTime,
    autoplay: crate::app::helpers::statuses_helper::Autoplay,
) -> AppResult<Row> {
    let account = crate::models::account::find(state.reading(), account_id).await?;
    let dashboard = crate::app::helpers::admin_helpers::dashboard_helper::DashboardAccount::load(
        state.reading(),
        account_id,
    )
    .await?;
    let stats =
        crate::models::account_stat::AccountStat::find_by_account(state.reading(), account_id)
            .await?;
    let statuses_count = stats.as_ref().map(|stat| stat.statuses_count).unwrap_or(0);
    let followers_count = stats.as_ref().map(|stat| stat.followers_count).unwrap_or(0);

    let user: Option<UserRow> = sqlx::query_as(
        "SELECT users.confirmed_at IS NOT NULL AS confirmed, users.email, \
                user_invite_requests.text \
         FROM users LEFT JOIN user_invite_requests ON user_invite_requests.user_id = users.id \
         WHERE users.account_id = $1",
    )
    .bind(account_id)
    .fetch_optional(state.reading())
    .await?;

    let unavailable = account.suspended_at.is_some();
    let user_pending = dashboard.user_approved == Some(false);
    let user_unconfirmed = user
        .as_ref()
        .map(|user| user.confirmed == Some(false))
        .unwrap_or(false);
    let email = user.as_ref().and_then(|user| user.email.clone());
    let email_domain = email
        .as_deref()
        .and_then(|value| value.rsplit_once('@'))
        .map(|(_, domain)| domain.to_owned());
    let invite_request_text = user.and_then(|user| user.text);

    let emojis =
        crate::app::helpers::accounts_helper::account_custom_emojis(state, &account).await?;
    let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
        &account,
        &emojis,
        autoplay.preferred,
    );
    let activitypub_url = routes.account_url(&account.username);
    let web_url = routes.web_url(&format!("@{}", account.pretty_acct()));
    let avatar_original = account.avatar_original_url(&state.runtime.renderer.paperclip);
    let avatar_static = account.avatar_static_url(&state.runtime.renderer.paperclip);
    let account_link = crate::app::helpers::home_helper::account_link_to(
        Some(&crate::app::helpers::home_helper::MinimalAccount {
            acct: &account.pretty_acct(),
            display_name_html: &display_name,
            avatar_original_url: &avatar_original,
            avatar_static_url: &avatar_static,
            suspended: unavailable,
            activitypub_url: &activitypub_url,
            web_url: &web_url,
        }),
        "",
        Some(&crate::config::Routes::admin_account_path(account_id)),
        autoplay.setting,
        "",
        "",
        "",
    );

    let email_link = email_domain.as_ref().map(|domain| {
        crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(domain)),
            &crate::config::routes::with_query(
                "/admin/accounts",
                &[("email", Some(format!("%@{domain}")))],
            ),
            &[(
                "title".to_owned(),
                crate::vendor::action_view::AttrValue::str(email.as_deref().unwrap_or("")),
            )],
        )
    });

    let timestamp =
        crate::app::helpers::admin_helpers::dashboard_helper::relevant_account_timestamp(
            &dashboard, now, locale,
        );
    let ip = crate::app::helpers::admin_helpers::dashboard_helper::relevant_account_ip(
        state.reading(),
        account_id,
        ip_query,
        routes,
    )
    .await?;

    let friendly_statuses_count =
        crate::app::helpers::application_helper::friendly_number_to_human(statuses_count, locale)
            .unwrap_or_else(|| statuses_count.to_string());
    let friendly_followers_count =
        crate::app::helpers::application_helper::friendly_number_to_human(followers_count, locale)
            .unwrap_or_else(|| followers_count.to_string());

    Ok(Row {
        id: account_id,
        unavailable,
        user_pending,
        user_unconfirmed,
        local: account.is_local(),
        account_link,
        statuses_count,
        followers_count,
        timestamp,
        email_link,
        ip,
        invite_request_text,
        friendly_statuses_count,
        friendly_followers_count,
    })
}
