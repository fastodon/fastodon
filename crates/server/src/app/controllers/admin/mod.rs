pub mod account_moderation_notes_controller;
pub mod account_row;
pub mod accounts;
pub mod accounts_controller;
pub mod action_logs_controller;
pub mod announcements_controller;
pub mod base_controller;
pub mod change_emails_controller;
pub mod collections_controller;
pub mod confirmations_controller;
pub mod custom_emojis_controller;
pub mod dashboard_controller;
pub mod dashboard_view;
pub mod disputes;
pub mod domain_allows_controller;
pub mod domain_blocks_controller;
pub mod email_domain_blocks_controller;
pub mod email_subscriptions;
pub mod email_subscriptions_controller;
pub mod export_domain_allows_controller;
pub mod export_domain_blocks_controller;
pub mod fasp;
pub mod follow_recommendations;
pub mod follow_recommendations_controller;
pub mod ignored_server_checks_controller;
pub mod instances;
pub mod instances_controller;
pub mod invites_controller;
pub mod ip_blocks_controller;
pub mod jobs_controller;
pub mod moderation_subscriptions_controller;
pub mod moderation_suggestions_controller;
pub mod relationships_controller;
pub mod relays_controller;
pub mod report_notes_controller;
pub mod reports;
pub mod reports_controller;
pub mod resets_controller;
pub mod roles_controller;
pub mod rules_controller;
pub mod server_checks_controller;
pub mod settings_controller;
pub mod site_uploads_controller;
pub mod software_updates_controller;
pub mod status_card;
pub mod statuses_controller;
pub mod tags_controller;
pub mod terms_of_service;
pub mod terms_of_service_controller;
pub mod trends;
pub mod username_blocks_controller;
pub mod users;
pub mod warning_presets_controller;
pub mod webhooks_controller;

/// Every admin route, with `Admin::BaseController`'s response headers.
pub fn routes() -> axum::Router<crate::AppState> {
    axum::Router::new()
        .merge(accounts::moderation_actions_controller::routes())
        .merge(account_moderation_notes_controller::routes())
        .merge(accounts_controller::routes())
        .merge(action_logs_controller::routes())
        .merge(announcements_controller::routes())
        .merge(change_emails_controller::routes())
        .merge(confirmations_controller::routes())
        .merge(custom_emojis_controller::routes())
        .merge(dashboard_controller::routes())
        .merge(disputes::appeals_controller::routes())
        .merge(domain_allows_controller::routes())
        .merge(domain_blocks_controller::routes())
        .merge(email_domain_blocks_controller::routes())
        .merge(email_subscriptions_controller::routes())
        .merge(email_subscriptions::accounts_controller::routes())
        .merge(email_subscriptions::additional_footer_texts_controller::routes())
        .merge(email_subscriptions::setups_controller::routes())
        .merge(export_domain_allows_controller::routes())
        .merge(export_domain_blocks_controller::routes())
        .merge(fasp::capability_activations_controller::routes())
        .merge(fasp::providers_controller::routes())
        .merge(fasp::registrations_controller::routes())
        .merge(fasp::debug_calls_controller::routes())
        .merge(fasp::debug::callbacks_controller::routes())
        .merge(follow_recommendations_controller::routes())
        .merge(follow_recommendations::suppressions_controller::routes())
        .merge(ignored_server_checks_controller::routes())
        .merge(trends::approvals_controller::routes())
        .merge(instances_controller::routes())
        .merge(instances::moderation_notes_controller::routes())
        .merge(invites_controller::routes())
        .merge(ip_blocks_controller::routes())
        .merge(jobs_controller::routes())
        .merge(moderation_subscriptions_controller::routes())
        .merge(moderation_suggestions_controller::routes())
        .merge(relationships_controller::routes())
        .merge(statuses_controller::routes())
        .merge(collections_controller::routes())
        .merge(relays_controller::routes())
        .merge(report_notes_controller::routes())
        .merge(reports_controller::routes())
        .merge(reports::actions_controller::routes())
        .merge(resets_controller::routes())
        .merge(roles_controller::routes())
        .merge(rules_controller::routes())
        .merge(server_checks_controller::routes())
        .merge(settings_controller::routes())
        .merge(site_uploads_controller::routes())
        .merge(software_updates_controller::routes())
        .merge(tags_controller::routes())
        .merge(terms_of_service_controller::routes())
        .merge(terms_of_service::distributions_controller::routes())
        .merge(terms_of_service::drafts_controller::routes())
        .merge(terms_of_service::generates_controller::routes())
        .merge(terms_of_service::histories_controller::routes())
        .merge(terms_of_service::previews_controller::routes())
        .merge(terms_of_service::tests_controller::routes())
        .merge(trends::links_controller::routes())
        .merge(trends::statuses_controller::routes())
        .merge(trends::tags_controller::routes())
        .merge(trends::links::preview_card_providers_controller::routes())
        .merge(username_blocks_controller::routes())
        .merge(users::roles_controller::routes())
        .merge(users::sign_in_token_authentications_controller::routes())
        .merge(users::two_factor_authentications_controller::routes())
        .merge(warning_presets_controller::routes())
        .merge(webhooks_controller::routes())
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                base_controller::apply_response_headers(response.headers_mut());
                response
            },
        ))
}
