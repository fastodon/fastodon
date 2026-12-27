pub mod base_controller;
pub mod fasp;
pub mod oembed_controller;
pub mod v1;
pub mod v1_alpha;
pub mod v2;
pub mod web;

use axum::Router;

use crate::AppState;

pub fn routes(state: AppState, limited_federation_mode: bool) -> Router<AppState> {
    Router::new()
        .merge(v1::accounts_controller::routes())
        .merge(v1::accounts::credentials_controller::routes())
        .merge(v1::accounts::email_subscriptions_controller::routes())
        .merge(v1::accounts::endorsements_controller::routes())
        .merge(
            Router::new()
                .merge(v1::admin::canonical_email_blocks_controller::routes())
                .merge(v1::admin::domain_allows_controller::routes())
                .merge(v1::admin::domain_blocks_controller::routes())
                .merge(v1::admin::email_domain_blocks_controller::routes())
                .merge(v1::admin::ip_blocks_controller::routes())
                .merge(v1::admin::tags_controller::routes())
                .merge(v1::admin::measures_controller::routes())
                .merge(v1::admin::dimensions_controller::routes())
                .merge(v1::admin::retention_controller::routes())
                .merge(v1::admin::trends::tags_controller::routes())
                .merge(v1::admin::trends::links_controller::routes())
                .merge(v1::admin::trends::links::preview_card_providers_controller::routes())
                .merge(v1::admin::trends::statuses_controller::routes())
                .merge(v1::admin::account_actions_controller::routes())
                .merge(v1::admin::reports_controller::routes())
                .merge(v1::admin::accounts_controller::routes())
                .merge(v2::admin::accounts_controller::routes())
                .merge(v2::admin::server_checks_controller::routes())
                .route_layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    base_controller::require_admin_permissions_layer,
                )),
        )
        .merge(v1::accounts::familiar_followers_controller::routes())
        .merge(v1::accounts::featured_tags_controller::routes())
        .merge(v1::accounts::statuses_controller::routes())
        .merge(v1::accounts::follower_accounts_controller::routes())
        .merge(v1::accounts::identity_proofs_controller::routes())
        .merge(v1::accounts::lists_controller::routes())
        .merge(v1::accounts::lookup_controller::routes())
        .merge(v1::accounts::notes_controller::routes())
        .merge(v1::accounts::relationships_controller::routes())
        .merge(v1::accounts::search_controller::routes())
        .merge(v1::announcements_controller::routes())
        .merge(v1::announcements::reactions_controller::routes())
        .merge(v1::annual_reports_controller::routes())
        .merge(v1::blocks_controller::routes())
        .merge(v1::bookmarks_controller::routes())
        .merge(v1::collection_items_controller::routes())
        .merge(v1::collections_controller::routes())
        .merge(v1::in_collections_controller::routes())
        .merge(v1::conversations_controller::routes())
        .merge(v1::custom_emojis_controller::routes())
        .merge(v1::donation_campaigns_controller::routes())
        .merge(v1::endorsements_controller::routes())
        .merge(v1::follow_requests_controller::routes())
        .merge(v1::followed_tags_controller::routes())
        .merge(v1::directories_controller::routes())
        .merge(v1::domain_blocks::previews_controller::routes())
        .merge(v1::featured_tags::suggestions_controller::routes())
        .merge(v1::lists_controller::routes())
        .merge(v1::lists::accounts_controller::routes())
        .merge(v1::domain_blocks_controller::routes())
        .merge(v1::featured_tags_controller::routes())
        .merge(v1::filters_controller::routes())
        .merge(v1::emails::confirmations_controller::routes())
        .merge(v1_alpha::async_refreshes_controller::routes())
        .merge(v1::reports_controller::routes())
        .merge(v1::streaming_controller::routes())
        .merge(v1::push::subscriptions_controller::routes())
        .merge(v1::apps::credentials_controller::routes())
        .merge(v1::markers_controller::routes())
        .merge(v1::media_controller::routes())
        .merge(v1::notifications_controller::routes())
        .merge(v1::notifications::policies_controller::routes())
        .merge(v1::notifications::requests_controller::routes())
        .merge(v1::polls_controller::routes())
        .merge(v1::polls::votes_controller::routes())
        .merge(v1::preferences_controller::routes())
        .merge(v1::profiles_controller::routes())
        .merge(v1::scheduled_statuses_controller::routes())
        .merge(v1::tags_controller::routes())
        .merge(v1::timelines::home_controller::routes())
        .merge(v1::timelines::link_controller::routes())
        .merge(v1::timelines::list_controller::routes())
        .merge(v1::timelines::public_controller::routes())
        .merge(v1::timelines::tag_controller::routes())
        .merge(v1::statuses::bookmarks_controller::routes())
        .merge(v1::statuses::contexts_controller::routes())
        .merge(v1::statuses::histories_controller::routes())
        .merge(v1::statuses::interaction_policies_controller::routes())
        .merge(v1::statuses::favourites_controller::routes())
        .merge(v1::statuses::mutes_controller::routes())
        .merge(v1::statuses::pins_controller::routes())
        .merge(v1::statuses::quotes_controller::routes())
        .merge(v1::statuses::reblogs_controller::routes())
        .merge(v1::statuses::interactors_controller::routes())
        .merge(v1::statuses::sources_controller::routes())
        .merge(v1::statuses::translations_controller::routes())
        .merge(v1::statuses_controller::routes())
        .merge(v1::suggestions_controller::routes())
        .merge(v2::filters_controller::routes())
        .merge(v1::trends::links_controller::routes())
        .merge(v1::trends::statuses_controller::routes())
        .merge(v1::trends::tags_controller::routes())
        .merge(v2::filters::keywords_controller::routes())
        .merge(v2::filters::statuses_controller::routes())
        .merge(v2::notifications::policies_controller::routes())
        .merge(v2::notifications_controller::routes())
        .merge(v2::notifications::accounts_controller::routes())
        .merge(
            Router::new()
                .merge(web::embeds_controller::routes())
                .merge(web::settings_controller::routes())
                .merge(web::push_subscriptions_controller::routes())
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::app::controllers::concerns::request_forgery_protection::verify,
                )),
        )
        .merge(web::push_subscriptions_controller::destroy_route())
        .merge(v2::search_controller::routes())
        .merge(v2::suggestions_controller::routes())
        .merge(crate::app::controllers::oauth::userinfo_controller::routes())
        .merge(instance_details(limited_federation_mode))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            base_controller::require_authenticated_user_layer,
        ))
        // `skip_before_action :require_authenticated_user!`
        .merge(v1::accounts_controller::create_route())
        .merge(v1::apps_controller::routes())
        .merge(v1::instances_controller::routes())
        .merge(v2::instances_controller::routes())
        .merge(v1::invites_controller::routes())
        .merge(oembed_controller::routes())
        .merge(instance_details(!limited_federation_mode))
        .layer(axum::middleware::from_fn_with_state(
            state,
            base_controller::check_self_destruct_layer,
        ))
        .layer(axum::middleware::from_fn(
            crate::app::controllers::concerns::api::content_security_policy::layer,
        ))
        .layer(axum::middleware::from_fn(move |request, next| async move {
            crate::app::controllers::concerns::api::caching_concern::layer(
                limited_federation_mode,
                request,
                next,
            )
            .await
        }))
}

/// `Instances::BaseController` and peers search, which skip `require_authenticated_user!` unless
/// in limited federation mode; empty unless `included`.
fn instance_details(included: bool) -> Router<AppState> {
    if !included {
        return Router::new();
    }
    Router::new()
        .merge(v1::instances::activity_controller::routes())
        .merge(v1::instances::domain_blocks_controller::routes())
        .merge(v1::instances::extended_descriptions_controller::routes())
        .merge(v1::instances::languages_controller::routes())
        .merge(v1::instances::privacy_policies_controller::routes())
        .merge(v1::instances::terms_of_service_controller::routes())
        .merge(v1::instances::peers_controller::routes())
        .merge(v1::instances::rules_controller::routes())
        .merge(v1::instances::translation_languages_controller::routes())
        .merge(v1::peers::search_controller::routes())
}
