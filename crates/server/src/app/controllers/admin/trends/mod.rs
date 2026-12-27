pub mod approvals_controller;
pub mod links;
pub mod links_controller;
pub mod statuses_controller;
pub mod tags_controller;

use crate::app::controllers::application_controller::Web;
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::AppState;

/// The parts of the links and statuses trend pages that only differ by path.
pub struct IndexParts {
    pub locales: Vec<(String, String)>,
    pub trending_links: Vec<String>,
    pub nothing_here: String,
    pub pagination: String,
    pub token: String,
    pub search_url: String,
    pub selected_locale: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn index_parts(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    path: &str,
    params: &[(String, String)],
    filters: &[(String, String)],
    locale_rows: Vec<Option<String>>,
    number: i64,
    total_pages: i64,
) -> IndexParts {
    let locales: Vec<(String, String)> = locale_rows
        .into_iter()
        .flatten()
        .map(|code| {
            (
                crate::app::helpers::languages_helper::standard_locale_name(
                    Some(&code),
                    t(locale, "generic.none"),
                ),
                code,
            )
        })
        .collect();

    let trending_links = {
        use crate::app::helpers::admin_helpers::filter_helper::{
            filter_link_to, ParamValue, Params,
        };

        let current: Params = params
            .iter()
            .map(|(key, value)| (key.clone(), Some(ParamValue::One(value.clone()))))
            .collect();
        let with_trending = |value: Option<&str>| -> Params {
            [(
                "trending".to_owned(),
                value.map(|value| ParamValue::One(value.to_owned())),
            )]
            .into_iter()
            .collect()
        };
        vec![
            filter_link_to(
                t(locale, "generic.all"),
                path,
                &current,
                &with_trending(None),
                None,
            ),
            filter_link_to(
                t(locale, "admin.trends.only_allowed"),
                path,
                &current,
                &with_trending(Some("allowed")),
                None,
            ),
        ]
    };

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(locale, "accounts.nothing_here"),
    );
    let filters_for_page = filters.to_vec();
    let pagination = page::paginate(state, locale, number, total_pages, &|page| {
        crate::app::views::page::page_url(
            path,
            crate::app::views::page::carry(&filters_for_page),
            page,
        )
    });

    let token = web.csrf_token();
    let search_url = format!("{}{path}", web.routes.base());
    let selected_locale =
        crate::app::controllers::concerns::api::pagination::param(params, "locale")
            .map(str::to_owned);

    IndexParts {
        locales,
        trending_links,
        nothing_here,
        pagination,
        token,
        search_url,
        selected_locale,
    }
}
