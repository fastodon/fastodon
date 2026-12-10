use super::hosts::Hosts;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routes {
    web_domain: String,
    use_https: bool,
}

pub const SUPPORTED_COLLECTIONS: [&str; 2] = ["featured", "tags"];

impl Routes {
    pub fn new(web_domain: impl Into<String>, use_https: bool) -> Self {
        Self {
            web_domain: web_domain.into(),
            use_https,
        }
    }

    pub fn from_hosts(hosts: &Hosts) -> Self {
        Self::new(hosts.web_domain.clone(), hosts.use_https)
    }

    pub fn base(&self) -> String {
        let scheme = if self.use_https { "https" } else { "http" };
        format!("{scheme}://{}", self.web_domain)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base())
    }

    pub fn api_web_push_subscription_url(&self, id: &str) -> String {
        self.url(&format!(
            "/api/web/push_subscriptions/{}",
            escape_segment(id)
        ))
    }

    pub fn account_url(&self, username: &str) -> String {
        self.url(&self.account_path(username))
    }

    pub fn account_path(&self, username: &str) -> String {
        format!("/users/{}", escape_segment(username))
    }

    pub fn account_followers_url(&self, username: &str) -> String {
        self.url(&format!("/users/{}/followers", escape_segment(username)))
    }

    pub fn account_followers_synchronization_url(&self, username: &str) -> String {
        self.url(&format!(
            "/users/{}/followers_synchronization",
            escape_segment(username)
        ))
    }

    pub fn account_following_index_url(&self, username: &str) -> String {
        self.url(&format!("/users/{}/following", escape_segment(username)))
    }

    pub fn account_inbox_url(&self, username: &str) -> String {
        self.url(&format!("/users/{}/inbox", escape_segment(username)))
    }

    pub fn account_outbox_url(&self, username: &str) -> String {
        self.url(&format!("/users/{}/outbox", escape_segment(username)))
    }

    pub fn account_actor_collection_url(&self, username: &str, id: &str) -> Option<String> {
        if !SUPPORTED_COLLECTIONS.contains(&id) {
            return None;
        }
        Some(self.url(&format!(
            "/users/{}/collections/{}",
            escape_segment(username),
            escape_segment(id)
        )))
    }

    pub fn account_quote_authorization_url(&self, username: &str, quote_id: i64) -> String {
        self.url(&format!(
            "/users/{}/quote_authorizations/{quote_id}",
            escape_segment(username)
        ))
    }

    pub fn account_status_url(&self, username: &str, status_id: i64) -> String {
        self.url(&format!(
            "/users/{}/statuses/{status_id}",
            escape_segment(username)
        ))
    }

    pub fn activity_account_status_url(&self, username: &str, status_id: i64) -> String {
        format!("{}/activity", self.account_status_url(username, status_id))
    }

    pub fn account_status_replies_url(&self, username: &str, status_id: i64) -> String {
        format!("{}/replies", self.account_status_url(username, status_id))
    }

    pub fn account_status_likes_url(&self, username: &str, status_id: i64) -> String {
        format!("{}/likes", self.account_status_url(username, status_id))
    }

    pub fn account_status_shares_url(&self, username: &str, status_id: i64) -> String {
        format!("{}/shares", self.account_status_url(username, status_id))
    }

    pub fn ap_account_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}"))
    }

    pub fn admin_account_path(account_id: i64) -> String {
        format!("/admin/accounts/{account_id}")
    }

    pub fn admin_account_param_path(&self, account_id: &str) -> String {
        format!("/admin/accounts/{}", escape_segment(account_id))
    }

    pub fn public_invite_url(&self, invite_code: &str) -> String {
        self.url(&format!("/invite/{}", escape_segment(invite_code)))
    }

    pub fn admin_accounts_email_path(&self, email: &str) -> String {
        format!("/admin/accounts?email={}", escape_query_value(email))
    }

    pub fn admin_accounts_path(&self, ip: Option<&str>) -> String {
        match ip {
            Some(ip) => format!("/admin/accounts?ip={}", escape_query_value(ip)),
            None => "/admin/accounts".to_owned(),
        }
    }

    pub fn edit_admin_role_path(&self, role_id: i64) -> String {
        format!("/admin/roles/{role_id}/edit")
    }

    pub fn edit_admin_username_block_path(&self, block_id: i64) -> String {
        format!("/admin/username_blocks/{block_id}/edit")
    }

    pub fn admin_report_path(&self, report_id: i64) -> String {
        format!("/admin/reports/{report_id}")
    }

    pub fn admin_instance_path(&self, domain: &str) -> String {
        format!("/admin/instances/{}", escape_segment(domain))
    }

    pub fn disputes_strike_path(&self, strike_id: i64) -> String {
        format!("/disputes/strikes/{strike_id}")
    }

    pub fn admin_disputes_strike_path(&self, strike_id: i64) -> String {
        format!("/admin/disputes/strikes/{strike_id}")
    }

    pub fn edit_admin_announcement_path(&self, announcement_id: i64) -> String {
        format!("/admin/announcements/{announcement_id}/edit")
    }

    pub fn admin_moderation_subscription_path(&self, subscription_id: i64) -> String {
        format!("/admin/moderation_subscriptions/{subscription_id}")
    }

    pub fn admin_moderation_subscriptions_path(&self) -> String {
        "/admin/moderation_subscriptions".to_owned()
    }

    pub fn new_admin_moderation_subscription_path(&self) -> String {
        "/admin/moderation_subscriptions/new".to_owned()
    }

    pub fn edit_admin_moderation_subscription_path(&self, subscription_id: i64) -> String {
        format!("/admin/moderation_subscriptions/{subscription_id}/edit")
    }

    pub fn logs_admin_moderation_subscriptions_path(&self) -> String {
        "/admin/moderation_subscriptions/logs".to_owned()
    }

    pub fn admin_moderation_suggestion_path(&self, suggestion_id: i64) -> String {
        format!("/admin/moderation_suggestions/{suggestion_id}")
    }

    pub fn apply_admin_moderation_suggestion_path(&self, suggestion_id: i64) -> String {
        format!("/admin/moderation_suggestions/{suggestion_id}/apply")
    }

    pub fn admin_relays_path(&self) -> String {
        "/admin/relays".to_owned()
    }

    pub fn admin_dashboard_path(&self) -> String {
        "/admin/dashboard".to_owned()
    }

    pub fn new_user_session_path(&self) -> String {
        "/auth/sign_in".to_owned()
    }

    pub fn admin_accounts_filtered_path(&self, key: &str, value: &str) -> String {
        format!(
            "/admin/accounts?{}={}",
            escape_query_value(key),
            escape_query_value(value)
        )
    }

    pub fn admin_reports_filtered_path(&self, key: &str, value: &str) -> String {
        format!(
            "/admin/reports?{}={}",
            escape_query_value(key),
            escape_query_value(value)
        )
    }

    pub fn admin_reports_path(&self) -> String {
        "/admin/reports".to_owned()
    }

    pub fn admin_trends_tags_filtered_path(&self, status: &str) -> String {
        format!("/admin/trends/tags?status={}", escape_query_value(status))
    }

    pub fn admin_disputes_appeals_filtered_path(&self, status: &str) -> String {
        format!(
            "/admin/disputes/appeals?status={}",
            escape_query_value(status)
        )
    }

    pub fn auth_captcha_confirmation_url(&self) -> String {
        self.url("/auth/captcha_confirmation")
    }

    pub fn auth_setup_path(&self) -> String {
        "/auth/setup".to_owned()
    }

    pub fn about_path(&self) -> String {
        "/about".to_owned()
    }

    pub fn explore_path(&self) -> String {
        "/explore".to_owned()
    }

    pub fn web_url(&self, any: &str) -> String {
        self.url(&format!("/web/{any}"))
    }

    pub fn authorize_interaction_path(&self) -> String {
        "/authorize_interaction".to_owned()
    }

    pub fn share_path(&self) -> String {
        "/share".to_owned()
    }

    pub fn auth_challenge_path(&self) -> String {
        "/auth/challenge".to_owned()
    }

    pub fn new_user_confirmation_path(&self) -> String {
        "/auth/confirmation/new".to_owned()
    }

    pub fn new_user_password_path(&self) -> String {
        "/auth/password/new".to_owned()
    }

    pub fn user_password_path(&self) -> String {
        "/auth/password".to_owned()
    }

    pub fn user_confirmation_path(&self) -> String {
        "/auth/confirmation".to_owned()
    }

    pub fn edit_user_registration_path(&self) -> String {
        "/auth/edit".to_owned()
    }

    pub fn settings_two_factor_authentication_methods_path(&self) -> String {
        "/settings/two_factor_authentication_methods".to_owned()
    }

    pub fn settings_otp_authentication_path(&self) -> String {
        "/settings/otp_authentication".to_owned()
    }

    pub fn admin_rules_path(&self) -> String {
        "/admin/rules".to_owned()
    }

    pub fn admin_software_updates_path(&self) -> String {
        "/admin/software_updates".to_owned()
    }

    pub fn custom_css_path(&self, id: &str) -> String {
        format!("/css/{}", escape_segment(id))
    }

    pub fn root_path(&self) -> String {
        "/".to_owned()
    }

    pub fn manifest_path(&self) -> String {
        "/manifest.json".to_owned()
    }

    pub fn destroy_user_session_path(&self) -> String {
        "/auth/sign_out".to_owned()
    }

    pub fn settings_profile_path(&self) -> String {
        "/settings/profile".to_owned()
    }

    pub fn settings_privacy_path(&self) -> String {
        "/settings/privacy".to_owned()
    }

    pub fn settings_preferences_path(&self) -> String {
        "/settings/preferences".to_owned()
    }

    pub fn settings_preferences_appearance_path(&self) -> String {
        "/settings/preferences/appearance".to_owned()
    }

    pub fn settings_preferences_posting_defaults_path(&self) -> String {
        "/settings/preferences/posting_defaults".to_owned()
    }

    pub fn settings_preferences_notifications_path(&self) -> String {
        "/settings/preferences/notifications".to_owned()
    }

    pub fn settings_preferences_other_path(&self) -> String {
        "/settings/preferences/other".to_owned()
    }

    pub fn settings_imports_path(&self) -> String {
        "/settings/imports".to_owned()
    }

    pub fn settings_export_path(&self) -> String {
        "/settings/export".to_owned()
    }

    pub fn settings_applications_path(&self) -> String {
        "/settings/applications".to_owned()
    }

    pub fn oauth_authorized_applications_path(&self) -> String {
        "/oauth/authorized_applications".to_owned()
    }

    pub fn relationships_path(&self) -> String {
        "/relationships".to_owned()
    }

    pub fn severed_relationships_path(&self) -> String {
        "/severed_relationships".to_owned()
    }

    pub fn filters_path(&self) -> String {
        "/filters".to_owned()
    }

    pub fn statuses_cleanup_path(&self) -> String {
        "/statuses_cleanup".to_owned()
    }

    pub fn invites_path(&self) -> String {
        "/invites".to_owned()
    }

    pub fn admin_jobs_path(&self) -> String {
        "/admin/jobs".to_owned()
    }

    pub fn admin_settings_path(&self) -> String {
        "/admin/settings".to_owned()
    }

    pub fn admin_action_logs_path(&self) -> String {
        "/admin/action_logs".to_owned()
    }

    pub fn admin_announcements_path(&self) -> String {
        "/admin/announcements".to_owned()
    }

    pub fn admin_custom_emojis_path(&self) -> String {
        "/admin/custom_emojis".to_owned()
    }

    pub fn admin_disputes_appeals_path(&self) -> String {
        "/admin/disputes/appeals".to_owned()
    }

    pub fn admin_email_domain_blocks_path(&self) -> String {
        "/admin/email_domain_blocks".to_owned()
    }

    pub fn admin_email_subscriptions_path(&self) -> String {
        "/admin/email_subscriptions".to_owned()
    }

    pub fn admin_fasp_providers_path(&self) -> String {
        "/admin/fasp/providers".to_owned()
    }

    pub fn admin_follow_recommendations_path(&self) -> String {
        "/admin/follow_recommendations".to_owned()
    }

    pub fn admin_instances_path(&self, limited: Option<&str>) -> String {
        with_query(
            "/admin/instances",
            &[("limited", limited.map(str::to_owned))],
        )
    }

    pub fn admin_invites_path(&self) -> String {
        "/admin/invites".to_owned()
    }

    pub fn admin_ip_blocks_path(&self) -> String {
        "/admin/ip_blocks".to_owned()
    }

    pub fn admin_roles_path(&self) -> String {
        "/admin/roles".to_owned()
    }

    pub fn admin_tags_path(&self) -> String {
        "/admin/tags".to_owned()
    }

    pub fn admin_terms_of_service_index_path(&self) -> String {
        "/admin/terms_of_service".to_owned()
    }

    pub fn admin_trends_links_path(&self) -> String {
        "/admin/trends/links".to_owned()
    }

    pub fn admin_trends_statuses_path(&self) -> String {
        "/admin/trends/statuses".to_owned()
    }

    pub fn admin_moderation_suggestions_path(&self) -> String {
        "/admin/moderation_suggestions".to_owned()
    }

    pub fn admin_server_checks_path(&self) -> String {
        "/admin/server_checks".to_owned()
    }

    pub fn admin_ignored_server_check_path(&self, key: &str) -> String {
        format!("/admin/ignored_server_checks/{}", escape_segment(key))
    }

    pub fn admin_trends_tags_path(&self) -> String {
        "/admin/trends/tags".to_owned()
    }

    pub fn admin_username_blocks_path(&self) -> String {
        "/admin/username_blocks".to_owned()
    }

    pub fn admin_warning_presets_path(&self) -> String {
        "/admin/warning_presets".to_owned()
    }

    pub fn admin_webhooks_path(&self) -> String {
        "/admin/webhooks".to_owned()
    }

    pub fn settings_featured_tags_path(&self, name: Option<&str>) -> String {
        match name {
            Some(name) => format!(
                "/settings/featured_tags?featured_tag%5Bname%5D={}",
                escape_query_value(name)
            ),
            None => "/settings/featured_tags".to_owned(),
        }
    }

    pub fn ap_account_inbox_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/inbox"))
    }

    pub fn ap_account_outbox_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/outbox"))
    }

    pub fn ap_account_followers_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/followers"))
    }

    pub fn ap_account_following_index_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/following"))
    }

    pub fn ap_account_featured_collections_url(&self, account_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/featured_collections"))
    }

    pub fn ap_account_actor_collection_url(&self, account_id: i64, id: &str) -> Option<String> {
        if !SUPPORTED_COLLECTIONS.contains(&id) {
            return None;
        }
        Some(self.url(&format!(
            "/ap/users/{account_id}/collections/{}",
            escape_segment(id)
        )))
    }

    pub fn ap_account_collection_url(&self, account_id: i64, collection_id: i64) -> String {
        self.url(&format!(
            "/ap/users/{account_id}/collections/{collection_id}"
        ))
    }

    pub fn ap_account_collection_item_url(&self, account_id: i64, item_id: i64) -> String {
        self.url(&format!(
            "/ap/users/{account_id}/collection_items/{item_id}"
        ))
    }

    pub fn ap_account_feature_authorization_url(&self, account_id: i64, id: i64) -> String {
        self.url(&format!(
            "/ap/users/{account_id}/feature_authorizations/{id}"
        ))
    }

    pub fn ap_account_quote_authorization_url(&self, account_id: i64, quote_id: i64) -> String {
        self.url(&format!(
            "/ap/users/{account_id}/quote_authorizations/{quote_id}"
        ))
    }

    pub fn ap_account_status_url(&self, account_id: i64, status_id: i64) -> String {
        self.url(&format!("/ap/users/{account_id}/statuses/{status_id}"))
    }

    pub fn activity_ap_account_status_url(&self, account_id: i64, status_id: i64) -> String {
        format!(
            "{}/activity",
            self.ap_account_status_url(account_id, status_id)
        )
    }

    pub fn ap_account_status_replies_url(&self, account_id: i64, status_id: i64) -> String {
        format!(
            "{}/replies",
            self.ap_account_status_url(account_id, status_id)
        )
    }

    pub fn ap_account_status_likes_url(&self, account_id: i64, status_id: i64) -> String {
        format!(
            "{}/likes",
            self.ap_account_status_url(account_id, status_id)
        )
    }

    pub fn ap_account_status_shares_url(&self, account_id: i64, status_id: i64) -> String {
        format!(
            "{}/shares",
            self.ap_account_status_url(account_id, status_id)
        )
    }

    pub fn short_account_url(&self, username: &str) -> Option<String> {
        Some(self.url(&self.short_account_path(username)?))
    }

    pub fn short_account_path(&self, username: &str) -> Option<String> {
        Some(format!("/@{}", escape_username_segment(username)?))
    }

    pub fn account_with_domain_url(&self, username_with_domain: &str) -> Option<String> {
        if username_with_domain.is_empty() || username_with_domain.contains('/') {
            return None;
        }
        Some(self.url(&format!("/@{}", escape_segment(username_with_domain))))
    }

    pub fn account_with_domain_path_url(
        &self,
        username_with_domain: &str,
        suffix: &str,
    ) -> Option<String> {
        let base = self.account_with_domain_url(username_with_domain)?;
        let escaped: Vec<String> = suffix.split('/').map(escape_segment).collect();
        Some(format!("{base}/{}", escaped.join("/")))
    }

    pub fn short_account_tag_url(&self, username: &str, tag: &str) -> Option<String> {
        Some(format!(
            "{}/tagged/{}",
            self.short_account_url(username)?,
            escape_segment(tag)
        ))
    }

    pub fn short_account_status_url(&self, username: &str, status_id: i64) -> Option<String> {
        Some(format!("{}/{status_id}", self.short_account_url(username)?))
    }

    pub fn web_account_status_url(&self, acct: &str, status_id: i64) -> String {
        self.url(&format!("/web/@{}/{status_id}", escape_segment(acct)))
    }

    pub fn web_account_url(&self, acct: &str) -> String {
        self.url(&format!("/web/@{}", escape_segment(acct)))
    }

    pub fn web_follow_requests_url(&self) -> String {
        self.url("/web/follow_requests")
    }

    pub fn embed_short_account_status_url(&self, username: &str, status_id: i64) -> Option<String> {
        Some(format!(
            "{}/embed",
            self.short_account_status_url(username, status_id)?
        ))
    }

    pub fn public_wrapstodon_url(
        &self,
        username: &str,
        year: i32,
        share_key: &str,
    ) -> Option<String> {
        Some(format!(
            "{}/wrapstodon/{year}/{}",
            self.short_account_url(username)?,
            escape_segment(share_key)
        ))
    }

    pub fn tag_url(&self, name: &str) -> String {
        self.url(&format!("/tags/{}", escape_segment(name)))
    }

    pub fn emoji_url(&self, id: i64) -> String {
        self.url(&format!("/emojis/{id}"))
    }

    pub fn collection_url(&self, id: i64) -> String {
        self.url(&format!("/collections/{id}"))
    }

    pub fn context_url(&self, id: &str) -> Option<String> {
        if !is_context_id(id) {
            return None;
        }
        Some(self.url(&format!("/contexts/{id}")))
    }

    pub fn items_context_url(&self, id: &str) -> Option<String> {
        Some(format!("{}/items", self.context_url(id)?))
    }

    pub fn media_proxy_url(&self, id: i64) -> String {
        self.url(&format!("/media_proxy/{id}"))
    }

    pub fn media_proxy_variant_url(&self, id: i64, variant: &str) -> String {
        format!("{}/{}", self.media_proxy_url(id), escape_segment(variant))
    }

    pub fn medium_url(&self, to_param: &str) -> String {
        self.url(&format!("/media/{}", escape_segment(to_param)))
    }

    pub fn player_medium_url(&self, to_param: &str) -> String {
        self.url(&format!("/media/{}/player", escape_segment(to_param)))
    }

    pub fn root_url(&self) -> String {
        self.url("/")
    }

    pub fn root_url_with_confirmation_token(&self, token: &str) -> String {
        format!(
            "{}?confirmation_token={}",
            self.root_url(),
            escape_query_value(token)
        )
    }

    pub fn user_confirmation_url(&self, token: &str) -> String {
        self.url(&format!(
            "/auth/confirmation?confirmation_token={}",
            escape_query_value(token)
        ))
    }

    pub fn edit_user_password_url(&self, token: &str) -> String {
        self.url(&format!(
            "/auth/password/edit?reset_password_token={}",
            escape_query_value(token)
        ))
    }

    pub fn edit_user_registration_url(&self) -> String {
        self.url("/auth/edit")
    }

    pub fn email_subscriptions_confirmation_url(&self, token: &str) -> String {
        self.url(&format!(
            "/email_subscriptions/confirmation?confirmation_token={}",
            escape_query_value(token)
        ))
    }

    pub fn unsubscribe_url(&self, token: &str, notification_type: Option<&str>) -> String {
        let mut url = self.url(&format!("/unsubscribe?token={}", escape_query_value(token)));
        if let Some(notification_type) = notification_type {
            url.push_str("&type=");
            url.push_str(&escape_query_value(notification_type));
        }
        url
    }

    pub fn unsubscribe_path(&self) -> String {
        "/unsubscribe".to_owned()
    }

    pub fn new_user_registration_url(&self) -> String {
        self.url("/auth/sign_up")
    }

    pub fn new_user_registration_path(&self) -> String {
        "/auth/sign_up".to_owned()
    }

    pub fn privacy_policy_path(&self) -> &'static str {
        "/privacy-policy"
    }

    pub fn oauth_authorization_url(&self) -> String {
        self.url("/oauth/authorize")
    }

    pub fn oauth_token_url(&self) -> String {
        self.url("/oauth/token")
    }

    pub fn oauth_revoke_url(&self) -> String {
        self.url("/oauth/revoke")
    }

    pub fn oauth_userinfo_url(&self) -> String {
        self.url("/oauth/userinfo")
    }

    pub fn api_v1_apps_url(&self) -> String {
        self.url("/api/v1/apps")
    }

    pub fn api_v1_blocks_url(&self) -> String {
        self.url("/api/v1/blocks")
    }

    pub fn api_v1_mutes_url(&self) -> String {
        self.url("/api/v1/mutes")
    }

    pub fn api_v1_bookmarks_url(&self) -> String {
        self.url("/api/v1/bookmarks")
    }

    pub fn api_v1_favourites_url(&self) -> String {
        self.url("/api/v1/favourites")
    }

    pub fn api_v1_endorsements_url(&self) -> String {
        self.url("/api/v1/endorsements")
    }

    pub fn api_v1_conversations_url(&self) -> String {
        self.url("/api/v1/conversations")
    }

    pub fn api_v1_follow_requests_url(&self) -> String {
        self.url("/api/v1/follow_requests")
    }

    pub fn api_v1_followed_tags_url(&self) -> String {
        self.url("/api/v1/followed_tags")
    }

    pub fn api_v2_instance_url(&self) -> String {
        self.url("/api/v2/instance")
    }

    pub fn new_admin_fasp_provider_registration_url(&self, provider_id: i64) -> String {
        self.url(&format!(
            "/admin/fasp/providers/{provider_id}/registration/new"
        ))
    }

    pub fn api_v1_admin_domain_allows_url(&self) -> String {
        self.url("/api/v1/admin/domain_allows")
    }

    pub fn api_v1_admin_domain_blocks_url(&self) -> String {
        self.url("/api/v1/admin/domain_blocks")
    }

    pub fn api_v1_admin_trends_links_preview_card_providers_url(&self) -> String {
        self.url("/api/v1/admin/trends/links/publishers")
    }

    pub fn api_v1_admin_canonical_email_blocks_url(&self) -> String {
        self.url("/api/v1/admin/canonical_email_blocks")
    }

    pub fn api_v1_admin_email_domain_blocks_url(&self) -> String {
        self.url("/api/v1/admin/email_domain_blocks")
    }

    pub fn api_v1_admin_ip_blocks_url(&self) -> String {
        self.url("/api/v1/admin/ip_blocks")
    }

    pub fn api_v1_admin_tags_url(&self) -> String {
        self.url("/api/v1/admin/tags")
    }

    pub fn api_v1_admin_reports_url(&self) -> String {
        self.url("/api/v1/admin/reports")
    }

    pub fn api_v2_notifications_url(&self) -> String {
        self.url("/api/v2/notifications")
    }

    pub fn api_v2_notification_accounts_url(&self, group_key: &str) -> String {
        self.url(&format!(
            "/api/v2/notifications/{}/accounts",
            escape_segment(group_key)
        ))
    }

    pub fn api_v1_admin_accounts_url(&self) -> String {
        self.url("/api/v1/admin/accounts")
    }

    pub fn api_v2_admin_accounts_url(&self) -> String {
        self.url("/api/v2/admin/accounts")
    }

    pub fn api_v1_domain_blocks_url(&self) -> String {
        self.url("/api/v1/domain_blocks")
    }

    pub fn api_v1_list_accounts_url(&self, list_id: i64) -> String {
        self.url(&format!("/api/v1/lists/{list_id}/accounts"))
    }

    pub fn api_v1_status_favourited_by_index_url(&self, status_id: i64) -> String {
        self.url(&format!("/api/v1/statuses/{status_id}/favourited_by"))
    }

    pub fn api_v1_status_reblogged_by_index_url(&self, status_id: i64) -> String {
        self.url(&format!("/api/v1/statuses/{status_id}/reblogged_by"))
    }

    pub fn api_v1_status_quotes_url(&self, status_id: i64) -> String {
        self.url(&format!("/api/v1/statuses/{status_id}/quotes"))
    }

    pub fn api_v1_notifications_url(&self) -> String {
        self.url("/api/v1/notifications")
    }

    pub fn api_v1_notifications_requests_url(&self) -> String {
        self.url("/api/v1/notifications/requests")
    }

    pub fn api_v1_trends_tags_url(&self) -> String {
        self.url("/api/v1/trends/tags")
    }

    pub fn api_v1_trends_statuses_url(&self) -> String {
        self.url("/api/v1/trends/statuses")
    }

    pub fn api_v1_trends_links_url(&self) -> String {
        self.url("/api/v1/trends/links")
    }

    pub fn api_v1_timelines_tag_url(&self, id: &str) -> String {
        self.url(&format!("/api/v1/timelines/tag/{}", escape_segment(id)))
    }

    pub fn api_v1_timelines_link_url(&self) -> String {
        self.url("/api/v1/timelines/link")
    }

    pub fn api_v1_timelines_public_url(&self) -> String {
        self.url("/api/v1/timelines/public")
    }

    pub fn api_v1_timelines_home_url(&self) -> String {
        self.url("/api/v1/timelines/home")
    }

    pub fn api_v1_timelines_list_url(&self, list_id: i64) -> String {
        self.url(&format!("/api/v1/timelines/list/{list_id}"))
    }

    pub fn api_v1_scheduled_statuses_url(&self) -> String {
        self.url("/api/v1/scheduled_statuses")
    }

    pub fn api_v1_account_statuses_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/statuses"))
    }

    pub fn api_v1_account_endorsements_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/endorsements"))
    }

    pub fn api_v1_account_followers_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/followers"))
    }

    pub fn api_v1_account_following_index_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/following"))
    }

    pub fn api_v1_account_collections_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/collections"))
    }

    pub fn api_v1_account_in_collections_url(&self, account_id: i64) -> String {
        self.url(&format!("/api/v1/accounts/{account_id}/in_collections"))
    }

    pub fn about_url(&self) -> String {
        self.url("/about")
    }

    pub fn about_more_url_instance_actor(&self) -> String {
        self.url("/about/more?instance_actor=true")
    }

    pub fn instance_actor_url(&self) -> String {
        self.url("/actor")
    }

    pub fn instance_actor_inbox_url(&self) -> String {
        self.url("/actor/inbox")
    }

    pub fn instance_actor_outbox_url(&self) -> String {
        self.url("/actor/outbox")
    }

    pub fn inbox_url(&self) -> String {
        self.url("/inbox")
    }

    pub fn privacy_policy_url(&self) -> String {
        self.url("/privacy-policy")
    }

    pub fn terms_of_service_url(&self) -> String {
        self.url("/terms-of-service")
    }

    pub fn terms_of_service_version_url(&self, date: chrono::NaiveDate) -> String {
        self.url(&format!("/terms-of-service/{date}"))
    }

    pub fn download_backup_url(&self, id: i64) -> String {
        self.url(&format!("/backups/{id}/download"))
    }

    pub fn webfinger_url(&self) -> String {
        self.url("/.well-known/webfinger")
    }

    pub fn host_meta_url(&self) -> String {
        self.url("/.well-known/host-meta")
    }

    pub fn nodeinfo_url(&self) -> String {
        self.url("/.well-known/nodeinfo")
    }

    pub fn nodeinfo_schema_url(&self) -> String {
        self.url("/nodeinfo/2.0")
    }

    pub fn share_url(&self) -> String {
        self.url("/share")
    }

    pub fn authorize_interaction_url(&self) -> String {
        self.url("/authorize_interaction")
    }

    pub fn severed_relationships_url(&self) -> String {
        self.url("/severed_relationships")
    }

    pub fn disputes_strike_url(&self, id: i64) -> String {
        self.url(&format!("/disputes/strikes/{id}"))
    }

    pub fn admin_settings_registrations_url(&self) -> String {
        self.url("/admin/settings/registrations")
    }

    pub fn admin_software_updates_url(&self) -> String {
        self.url("/admin/software_updates")
    }

    pub fn admin_rules_url(&self) -> String {
        self.url("/admin/rules")
    }

    pub fn admin_moderation_suggestions_url(&self) -> String {
        self.url("/admin/moderation_suggestions")
    }

    pub fn admin_report_url(&self, id: i64) -> String {
        self.url(&format!("/admin/reports/{id}"))
    }

    pub fn admin_account_url(&self, id: i64) -> String {
        self.url(&crate::config::Routes::admin_account_path(id))
    }

    pub fn admin_trends_links_url(&self) -> String {
        self.url("/admin/trends/links")
    }

    pub fn admin_trends_tags_pending_review_url(&self) -> String {
        self.url("/admin/trends/tags?status=pending_review")
    }

    pub fn admin_trends_statuses_url(&self) -> String {
        self.url("/admin/trends/statuses")
    }

    pub fn settings_preferences_url(&self) -> String {
        self.url("/settings/preferences")
    }

    pub fn settings_notifications_url(&self) -> String {
        self.url("/settings/preferences/notifications")
    }

    pub fn redirect_account_path(&self, id: i64) -> String {
        format!("/redirect/accounts/{id}")
    }

    pub fn redirect_status_path(&self, id: i64) -> String {
        format!("/redirect/statuses/{id}")
    }

    pub fn redirect_collection_path(&self, id: i64) -> String {
        format!("/redirect/collections/{id}")
    }
}

pub fn escape_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if is_unreserved_segment_byte(byte) {
            out.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

fn is_unreserved_segment_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!$&'()*+,-.:;=@_~".contains(&byte)
}

pub fn to_query(params: &[(&str, Option<String>)]) -> String {
    let mut pairs: Vec<String> = params
        .iter()
        .filter_map(|(key, value)| {
            value
                .as_ref()
                .map(|value| format!("{}={}", escape_query_value(key), escape_query_value(value)))
        })
        .collect();
    pairs.sort();
    pairs.join("&")
}

pub fn with_query(url: &str, params: &[(&str, Option<String>)]) -> String {
    let query = to_query(params);
    if query.is_empty() {
        url.to_owned()
    } else {
        format!("{url}?{query}")
    }
}

fn escape_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            crate::vendor::hex::push_percent_upper(&mut out, byte);
        }
    }
    out
}

fn escape_username_segment(username: &str) -> Option<String> {
    if username.is_empty() || username.contains(['@', '/', '.']) {
        return None;
    }
    Some(escape_segment(username))
}

fn is_context_id(id: &str) -> bool {
    let Some((left, right)) = id.split_once('-') else {
        return false;
    };
    !left.is_empty()
        && !right.is_empty()
        && left.bytes().all(|b| b.is_ascii_digit())
        && right.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routes() -> Routes {
        Routes::new("host.example", true)
    }

    #[test]
    fn the_two_account_spellings_are_both_live() {
        assert_eq!(
            routes().account_url("alice"),
            "https://host.example/users/alice"
        );
        assert_eq!(
            routes().ap_account_url(7),
            "https://host.example/ap/users/7"
        );
    }

    #[test]
    fn an_unconstrained_segment_escapes_what_a_constrained_one_rejects() {
        assert_eq!(
            routes().account_url("slash/name"),
            "https://host.example/users/slash%2Fname"
        );
        assert_eq!(routes().short_account_url("slash/name"), None);
    }

    #[test]
    fn plus_survives_but_space_does_not() {
        assert_eq!(escape_segment("plus+name"), "plus+name");
        assert_eq!(escape_segment("has space"), "has%20space");
        assert_eq!(escape_segment("ünï"), "%C3%BCn%C3%AF");
    }

    #[test]
    fn only_supported_actor_collections_generate() {
        assert!(routes()
            .account_actor_collection_url("alice", "featured")
            .is_some());
        assert!(routes()
            .account_actor_collection_url("alice", "tagged")
            .is_none());
    }

    #[test]
    fn context_ids_are_two_digit_runs() {
        assert!(routes().context_url("1-2").is_some());
        assert!(routes().context_url("1").is_none());
        assert!(routes().context_url("1-2-3").is_none());
        assert!(routes().context_url("a-2").is_none());
    }

    #[test]
    fn root_is_the_only_helper_with_a_trailing_slash() {
        assert_eq!(routes().root_url(), "https://host.example/");
        assert_eq!(routes().about_url(), "https://host.example/about");
    }
}
