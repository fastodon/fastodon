use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::config::routes::Routes;
use crate::models::user_role::Privilege;
use crate::vendor::action_view::{safe_join, Content};
use crate::vendor::simple_navigation::Item;

pub struct Context<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    pub assets: &'a Assets,
    pub self_destruct: bool,
    pub limited_federation_mode: bool,
    pub fasp_enabled: bool,
    /// `Mastodon::Feature.moderation_subscriptions_enabled?`
    pub moderation_subscriptions_enabled: bool,
    pub software_update_url_present: bool,
    pub software_update_pending: bool,
    pub software_update_urgent_pending: bool,
    pub software_deprecation_unsupported: bool,
    pub user_functional: bool,
    pub user_functional_or_moved: bool,
    pub privileges: &'a dyn Fn(Privilege) -> bool,
}

impl Context<'_> {
    fn can(&self, privileges: &[Privilege]) -> bool {
        privileges
            .iter()
            .any(|privilege| (self.privileges)(*privilege))
    }

    fn label(&self, icon: &str, key: &str) -> String {
        safe_join(
            &[
                Content::safe(material_symbol(self.assets, icon)),
                Content::text(t(self.locale, key)),
            ],
            "",
        )
    }

    fn literal(&self, icon: &str, text: &str) -> String {
        safe_join(
            &[
                Content::safe(material_symbol(self.assets, icon)),
                Content::text(text),
            ],
            "",
        )
    }
}

pub fn items(context: &Context<'_>) -> Vec<Item> {
    let routes = context.routes;
    let usable = context.user_functional && !context.self_destruct;
    let mut items = Vec::new();

    items.push(Item::new(
        "web",
        context.label("chevron_left", "settings.back"),
        Some(routes.root_path()),
    ));

    if context.software_update_url_present
        && context.can(&[Privilege::ViewDevops])
        && context.software_update_pending
    {
        let urgent = context.software_update_urgent_pending;
        let name = if urgent {
            context.label("report", "admin.critical_update_pending")
        } else {
            context.label("system_update_alt", "admin.update_available")
        };
        items.push(
            Item::new(
                "software_updates",
                name,
                Some(routes.admin_software_updates_path()),
            )
            .html_class(
                (urgent || context.software_deprecation_unsupported).then(|| "warning".to_owned()),
            ),
        );
    }

    if usable {
        items.push(
            Item::new(
                "profile",
                context.label("person", "settings.profile"),
                Some(routes.settings_profile_path()),
            )
            .highlights_on("/settings/profile|/settings/featured_tags|/settings/verification"),
        );
        items.push(
            Item::new(
                "privacy",
                context.label("globe", "privacy.title"),
                Some(routes.settings_privacy_path()),
            )
            .highlights_on("/settings/privacy|/settings/relay_preferences"),
        );
        items.push(
            Item::new(
                "preferences",
                context.label("settings", "settings.preferences"),
                Some(routes.settings_preferences_path()),
            )
            .sub_navigation(vec![
                Item::new(
                    "appearance",
                    context.label("computer", "settings.appearance"),
                    Some(routes.settings_preferences_appearance_path()),
                ),
                Item::new(
                    "posting_defaults",
                    context.label("edit_square", "preferences.posting_defaults"),
                    Some(routes.settings_preferences_posting_defaults_path()),
                ),
                Item::new(
                    "notifications",
                    context.label("mail", "settings.notifications"),
                    Some(routes.settings_preferences_notifications_path()),
                ),
                Item::new(
                    "other",
                    context.label("tune", "preferences.other"),
                    Some(routes.settings_preferences_other_path()),
                ),
            ]),
        );
        items.push(
            Item::new(
                "relationships",
                context.label("groups", "settings.relationships"),
                Some(routes.relationships_path()),
            )
            .sub_navigation(vec![
                Item::new(
                    "current",
                    context.label("groups", "settings.relationships"),
                    Some(routes.relationships_path()),
                ),
                Item::new(
                    "severed_relationships",
                    context.label("link_off", "settings.severed_relationships"),
                    Some(routes.severed_relationships_path()),
                ),
            ]),
        );
        items.push(
            Item::new(
                "filters",
                context.label("filter_alt", "filters.index.title"),
                Some(routes.filters_path()),
            )
            .highlights_on("/filters"),
        );
    }

    if context.user_functional_or_moved && !context.self_destruct {
        items.push(Item::new(
            "statuses_cleanup",
            context.label("history", "settings.statuses_cleanup"),
            Some(routes.statuses_cleanup_path()),
        ));
    }

    let mut security = vec![
        Item::new(
            "password",
            context.label("lock", "settings.account_settings"),
            Some(routes.edit_user_registration_path()),
        )
        .highlights_on("^/auth|/settings/delete|/settings/migration|/settings/aliases|/settings/login_activities|^/disputes"),
        Item::new(
            "two_factor_authentication",
            context.label("safety_check", "settings.two_factor_authentication"),
            Some(routes.settings_two_factor_authentication_methods_path()),
        )
        .highlights_on("/settings/two_factor_authentication|/settings/otp_authentication|/settings/security_keys"),
    ];
    if !context.self_destruct {
        security.push(Item::new(
            "authorized_apps",
            context.label("list_alt", "settings.authorized_apps"),
            Some(routes.oauth_authorized_applications_path()),
        ));
    }
    items.push(
        Item::new(
            "security",
            context.label("account_circle", "settings.account"),
            Some(routes.edit_user_registration_path()),
        )
        .sub_navigation(security),
    );

    let mut data = Vec::new();
    if usable {
        data.push(
            Item::new(
                "import",
                context.label("cloud_upload", "settings.import"),
                Some(routes.settings_imports_path()),
            )
            .highlights_on("/settings/imports"),
        );
    }
    data.push(Item::new(
        "export",
        context.label("cloud_download", "settings.export"),
        Some(routes.settings_export_path()),
    ));
    items.push(
        Item::new(
            "data",
            context.label("cloud_sync", "settings.import_and_export"),
            Some(routes.settings_export_path()),
        )
        .sub_navigation(data),
    );

    if context.can(&[Privilege::InviteUsers]) && usable {
        items.push(Item::new(
            "user_invites",
            context.label("person_add", "invites.title"),
            Some(routes.invites_path()),
        ));
    }

    if usable {
        items.push(
            Item::new(
                "development",
                context.label("code", "settings.development"),
                Some(routes.settings_applications_path()),
            )
            .highlights_on("/settings/applications"),
        );
    }

    if context.can(&[Privilege::ManageTaxonomies]) && !context.self_destruct {
        items.push(
            Item::new(
                "trends",
                context.label("trending_up", "admin.trends.title"),
                Some(routes.admin_trends_statuses_path()),
            )
            .sub_navigation(vec![
                Item::new(
                    "statuses",
                    context.label("chat_bubble", "admin.trends.statuses.title"),
                    Some(routes.admin_trends_statuses_path()),
                )
                .highlights_on("/admin/trends/statuses"),
                Item::new(
                    "tags",
                    context.label("tag", "admin.trends.tags.title"),
                    Some(routes.admin_trends_tags_path()),
                )
                .highlights_on("/admin/trends/tags"),
                Item::new(
                    "links",
                    context.label("breaking_news", "admin.trends.links.title"),
                    Some(routes.admin_trends_links_path()),
                )
                .highlights_on("/admin/trends/links"),
                Item::new(
                    "follow_recommendations",
                    context.label("person_add", "admin.follow_recommendations.title"),
                    Some(routes.admin_follow_recommendations_path()),
                )
                .highlights_on("/admin/follow_recommendations"),
            ]),
        );
    }

    if context.can(&[
        Privilege::ManageReports,
        Privilege::ViewAuditLog,
        Privilege::ManageUsers,
        Privilege::ManageInvites,
        Privilege::ManageTaxonomies,
        Privilege::ManageFederation,
        Privilege::ManageBlocks,
    ]) && !context.self_destruct
    {
        let mut moderation = Vec::new();
        if context.can(&[Privilege::ManageReports]) {
            moderation.push(
                Item::new(
                    "reports",
                    context.label("flag", "admin.reports.title"),
                    Some(routes.admin_reports_path()),
                )
                .highlights_on("/admin/reports|admin/report_notes"),
            );
        }
        if context.can(&[Privilege::ManageAppeals]) {
            moderation.push(
                Item::new(
                    "appeals",
                    context.label("feedback", "admin.disputes.appeals.title"),
                    Some(routes.admin_disputes_appeals_path()),
                )
                .highlights_on("/admin/disputes/"),
            );
        }
        if context.can(&[Privilege::ManageUsers]) {
            moderation.push(
                Item::new(
                    "accounts",
                    context.label("groups", "admin.accounts.title"),
                    Some(routes.admin_accounts_filtered_path("origin", "local")),
                )
                .highlights_on(
                    "/admin/accounts|admin/account_moderation_notes|/admin/pending_accounts|/admin/users",
                ),
            );
        }
        if context.can(&[Privilege::ManageTaxonomies]) {
            moderation.push(
                Item::new(
                    "tags",
                    context.label("tag", "admin.tags.title"),
                    Some(routes.admin_tags_path()),
                )
                .highlights_on("/admin/tags"),
            );
        }
        if context.can(&[Privilege::ManageInvites]) {
            moderation.push(Item::new(
                "invites",
                context.label("person_add", "admin.invites.title"),
                Some(routes.admin_invites_path()),
            ));
        }
        if context.can(&[Privilege::ManageFederation]) {
            moderation.push(
                Item::new(
                    "instances",
                    context.label("cloud", "admin.instances.title"),
                    Some(routes.admin_instances_path(
                        (!context.limited_federation_mode).then_some("1"),
                    )),
                )
                .highlights_on(
                    "/admin/instances|/admin/domain_blocks|/admin/domain_allows|/admin/export_domain_blocks",
                ),
            );
        }
        if context.moderation_subscriptions_enabled && context.can(&[Privilege::ManageFederation]) {
            moderation.push(
                Item::new(
                    "moderation_subscriptions",
                    context.label("cloud_download", "admin.moderation_subscriptions.title"),
                    Some(routes.admin_moderation_suggestions_path()),
                )
                .highlights_on("/admin/moderation_subscriptions|/admin/moderation_suggestions"),
            );
        }
        if context.can(&[Privilege::ManageBlocks]) {
            moderation.push(
                Item::new(
                    "email_domain_blocks",
                    context.label("mail", "admin.email_domain_blocks.title"),
                    Some(routes.admin_email_domain_blocks_path()),
                )
                .highlights_on("/admin/email_domain_blocks"),
            );
            moderation.push(
                Item::new(
                    "username_blocks",
                    context.label("supervised_user_circle_off", "admin.username_blocks.title"),
                    Some(routes.admin_username_blocks_path()),
                )
                .highlights_on("/admin/username_blocks"),
            );
            moderation.push(
                Item::new(
                    "ip_blocks",
                    context.label("hide_source", "admin.ip_blocks.title"),
                    Some(routes.admin_ip_blocks_path()),
                )
                .highlights_on("/admin/ip_blocks"),
            );
        }
        if context.can(&[Privilege::ManageSettings]) {
            moderation.push(
                Item::new(
                    "warning_presets",
                    context.label("quick_phrases", "admin.warning_presets.navigation_title"),
                    Some(routes.admin_warning_presets_path()),
                )
                .highlights_on("/admin/warning_presets"),
            );
        }
        if context.can(&[Privilege::ViewAuditLog]) {
            moderation.push(Item::new(
                "action_logs",
                context.label("list", "admin.action_logs.title"),
                Some(routes.admin_action_logs_path()),
            ));
        }
        items.push(
            Item::new(
                "moderation",
                context.label("gavel", "moderation.title"),
                None,
            )
            .sub_navigation(moderation),
        );
    }

    if context.can(&[
        Privilege::ViewDashboard,
        Privilege::ManageSettings,
        Privilege::ManageRules,
        Privilege::ManageAnnouncements,
        Privilege::ManageCustomEmojis,
        Privilege::ManageWebhooks,
        Privilege::ManageFederation,
    ]) && !context.self_destruct
    {
        let mut admin = Vec::new();
        if context.can(&[Privilege::ViewDashboard]) {
            admin.push(Item::new(
                "dashboard",
                context.label("speed", "admin.dashboard.title"),
                Some(routes.admin_dashboard_path()),
            ));
            admin.push(Item::new(
                "server_checks",
                context.label("ecg_heart", "admin.server_checks.title"),
                Some(routes.admin_server_checks_path()),
            ));
        }
        if context.can(&[Privilege::ManageSettings]) {
            admin.push(
                Item::new(
                    "settings",
                    context.label("tune", "admin.settings.title"),
                    Some(routes.admin_settings_path()),
                )
                .highlights_on("/admin/settings"),
            );
        }
        if context.can(&[Privilege::ManageRules]) {
            admin.push(
                Item::new(
                    "terms_of_service",
                    context.label("description", "admin.terms_of_service.title"),
                    Some(routes.admin_terms_of_service_index_path()),
                )
                .highlights_on("/admin/terms_of_service"),
            );
            admin.push(
                Item::new(
                    "rules",
                    context.label("gavel", "admin.rules.title"),
                    Some(routes.admin_rules_path()),
                )
                .highlights_on("/admin/rules"),
            );
        }
        if context.can(&[Privilege::ManageRoles]) {
            admin.push(
                Item::new(
                    "roles",
                    context.label("contact_mail", "admin.roles.title"),
                    Some(routes.admin_roles_path()),
                )
                .highlights_on("/admin/roles"),
            );
        }
        if context.can(&[Privilege::ManageAnnouncements]) {
            admin.push(
                Item::new(
                    "announcements",
                    context.label("campaign", "admin.announcements.title"),
                    Some(routes.admin_announcements_path()),
                )
                .highlights_on("/admin/announcements"),
            );
        }
        if context.can(&[Privilege::ManageSettings]) {
            admin.push(
                Item::new(
                    "email_subscriptions",
                    context.label("mail", "admin.email_subscriptions.index.title"),
                    Some(routes.admin_email_subscriptions_path()),
                )
                .highlights_on("/admin/email_subscriptions"),
            );
        }
        if context.can(&[Privilege::ManageCustomEmojis]) {
            admin.push(
                Item::new(
                    "custom_emojis",
                    context.label("mood", "admin.custom_emojis.title"),
                    Some(routes.admin_custom_emojis_path()),
                )
                .highlights_on("/admin/custom_emojis"),
            );
        }
        if context.can(&[Privilege::ManageWebhooks]) {
            admin.push(
                Item::new(
                    "webhooks",
                    context.label("inbox", "admin.webhooks.title"),
                    Some(routes.admin_webhooks_path()),
                )
                .highlights_on("/admin/webhooks"),
            );
        }
        if context.fasp_enabled && context.can(&[Privilege::ManageFederation]) {
            admin.push(
                Item::new(
                    "fasp",
                    context.label("extension", "admin.fasp.title"),
                    Some(routes.admin_fasp_providers_path()),
                )
                .highlights_on("/admin/fasp"),
            );
        }
        if !context.limited_federation_mode && context.can(&[Privilege::ManageFederation]) {
            admin.push(
                Item::new(
                    "relays",
                    context.label("captive_portal", "admin.relays.title"),
                    Some(routes.admin_relays_path()),
                )
                .highlights_on("/admin/relays"),
            );
        }
        items.push(
            Item::new("admin", context.label("manufacturing", "admin.title"), None)
                .sub_navigation(admin),
        );
    }

    if context.can(&[Privilege::ViewDevops]) {
        // Deviation: upstream links Sidekiq's web UI and PgHero here, each in its own window.
        // The port's worker page is the admin Jobs page, and it has no PgHero page.
        items.push(
            Item::new(
                "jobs",
                context.literal("smart_toy", "Jobs"),
                Some(routes.admin_jobs_path()),
            )
            .highlights_on("/admin/jobs"),
        );
    }

    items.push(
        Item::new(
            "logout",
            context.label("logout", "auth.logout"),
            Some(routes.destroy_user_session_path()),
        )
        .link_html(vec![("data-method", "delete".to_owned())]),
    );

    items
}
